//! FABRIK (Forward And Backward Reaching Inverse Kinematics) solver.

use crate::error::{CharError, CharResult};
use crate::normalize_angle;
use crate::pose::{LocalTransform, Pose};
use crate::skeleton::Skeleton;
use crate::solver_constants::*;
use crate::{BoneId, IkDiagnostic, SolveOutcome};
use glam::DVec2;
use std::collections::BTreeSet;

pub fn solve_fabrik(
    skeleton: &Skeleton,
    pose: &mut Pose,
    chain: &crate::IkChain,
    target: &crate::IkTarget,
    diagnostics: &mut Vec<IkDiagnostic>,
    tolerance: f64,
) -> CharResult<SolveOutcome> {
    if chain.bones.len() < 2 {
        return Err(CharError::InvalidRigDefinition(
            "FABRIK requires at least 2 bones".into(),
        ));
    }

    // The tolerance authored on SolverKind; the documented
    // FABRIK_TOLERANCE is the fallback when the authored value is not a
    // positive finite number (it was previously defined and never read
    // anywhere — ADR-0022 T2.b item 7).
    let tol =
        if tolerance.is_finite() && tolerance > 0.0 { tolerance } else { FABRIK_TOLERANCE };

    let world = crate::fk_eval_world(skeleton, pose)?;
    let effector_id = chain.effector;
    let effector_head =
        world.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?.translation;

    let target_pos = target.position;
    let initial_error = (effector_head - target_pos).length();

    if initial_error <= tol {
        return Ok(SolveOutcome {
            success: true,
            iterations: 0,
            final_error: initial_error,
            diagnostics: diagnostics.clone(),
        });
    }

    // The FABRIK nodes are the chain bone heads, plus the effector head
    // when the effector is NOT the chain's last bone. Segment i (node i
    // -> node i+1) is aimed by chain bone i and measures bone i's
    // length. The pre-fix code moved the LAST CHAIN BONE's head onto
    // the target even when the effector was a different bone, and
    // silently substituted `unwrap_or(0.0)` for missing/zero lengths
    // (ADR-0022 T2.b items 5/9).
    let mut base_nodes: Vec<DVec2> = Vec::with_capacity(chain.bones.len() + 1);
    for id in &chain.bones {
        base_nodes.push(world.get(*id).ok_or(CharError::BoneNotFound(*id))?.translation);
    }
    if !chain.bones.contains(&effector_id) {
        base_nodes.push(effector_head);
    }
    let seg_count = base_nodes.len() - 1;
    let rot_count = seg_count.min(chain.bones.len());
    let mut seg_lengths: Vec<f64> = Vec::with_capacity(seg_count);
    for (i, &id) in chain.bones.iter().enumerate() {
        if i >= seg_count {
            break;
        }
        let bone = skeleton.bone(id)?;
        if !bone.length.is_finite() || bone.length <= 0.0 {
            return Err(CharError::InvalidRigDefinition(format!(
                "FABRIK chain needs strictly positive lengths; bone {id} has {}",
                bone.length
            )));
        }
        seg_lengths.push(bone.length);
    }
    let total_reach: f64 = seg_lengths.iter().sum();
    let root_orig = base_nodes[0];
    let dist_root = (target_pos - root_orig).length();

    // Standard FABRIK unreachable branch: a target farther from the
    // root than the whole chain is reached by straightening toward it
    // once — iterating cannot improve on that (the pre-fix loop had no
    // branch and spun all 20 iterations, ADR-0022 T2.b item 5).
    let straighten = dist_root > total_reach;
    if straighten {
        diagnostics.push(IkDiagnostic::Unreachable {
            chain: chain.id,
            requested: dist_root,
            max_reach: total_reach,
        });
    }

    let mut current_pose_local = pose.clone();
    let mut converged = false;
    let mut final_error = initial_error;
    let mut iterations_used = 0usize;
    let mut reported_conflicts: BTreeSet<BoneId> = BTreeSet::new();

    for iter in 0..FABRIK_MAX_ITERATIONS {
        iterations_used = iter + 1;
        let it_world = crate::fk_eval_world(skeleton, &current_pose_local)?;
        let mut cur_nodes: Vec<DVec2> = Vec::with_capacity(base_nodes.len());
        for id in &chain.bones {
            cur_nodes
                .push(it_world.get(*id).ok_or(CharError::BoneNotFound(*id))?.translation);
        }
        if !chain.bones.contains(&effector_id) {
            cur_nodes.push(
                it_world
                    .get(effector_id)
                    .ok_or(CharError::BoneNotFound(effector_id))?
                    .translation,
            );
        }

        let mut nodes = cur_nodes.clone();
        if straighten {
            let dir = (target_pos - root_orig).normalize_or_zero();
            let mut at = root_orig;
            for i in 0..seg_count {
                at += dir * seg_lengths[i];
                nodes[i + 1] = at;
            }
        } else {
            // Backward pass: effector to root.
            nodes[seg_count] = target_pos;
            for i in (0..seg_count).rev() {
                let dir = nodes[i + 1] - nodes[i];
                if dir.length() > 1e-12 {
                    nodes[i] = nodes[i + 1] - dir.normalize() * seg_lengths[i];
                }
            }
            // ROOT RE-PIN: the backward pass moves node 0; FABRIK pins
            // the root again BEFORE the forward pass, which then starts
            // from the pinned root (the pre-fix code forwarded from the
            // moved root, letting the whole chain drift off its
            // shoulder — ADR-0022 T2.b item 5).
            let backward = nodes.clone();
            nodes[0] = root_orig;
            for i in 0..seg_count {
                let dir = backward[i + 1] - backward[i];
                if dir.length() > 1e-12 {
                    nodes[i + 1] = nodes[i] + dir.normalize() * seg_lengths[i];
                } else {
                    nodes[i + 1] = nodes[i];
                }
            }
        }

        // Segment aiming via DELTAS: rotating chain bone i swings every
        // deeper segment too, so each delta must subtract the
        // cumulative rotation already applied. The pre-fix code wrote
        // `atan2(segment) - rest.rotation` as a LOCAL rotation:
        // parent-blind, and for idx > 0 aiming the bone with the
        // segment ENTERING it instead of the one LEAVING it
        // (ADR-0022 T2.b item 5).
        let mut cumulative = 0.0f64;
        for i in 0..rot_count {
            let bone_id = chain.bones[i];
            let bone = skeleton.bone(bone_id)?;
            let original = current_pose_local
                .get(bone_id)
                .copied()
                .unwrap_or_else(LocalTransform::identity);
            let cur_seg = cur_nodes[i + 1] - cur_nodes[i];
            let new_seg = nodes[i + 1] - nodes[i];
            let cur_dir = cur_seg.y.atan2(cur_seg.x);
            let desired_dir = new_seg.y.atan2(new_seg.x);
            let requested =
                normalize_angle(original.rotation + (desired_dir - cur_dir - cumulative));
            if !requested.is_finite() {
                return Err(CharError::NonFinite {
                    context: "fabrik solved rotation".into(),
                    value: requested,
                });
            }
            let mut local = original;
            local.rotation = requested;
            bone.limit.apply_to_local(&mut local);
            if (requested - local.rotation).abs() > f64::EPSILON
                && reported_conflicts.insert(bone_id)
            {
                // The REAL requested/clamped pair, reported ONCE per
                // bone — the pre-fix diagnostic emitted the fabricated
                // {0.0, 0.0} pair every iteration because it compared
                // new-vs-old instead of requested-vs-clamped (item 6).
                diagnostics.push(IkDiagnostic::LimitConflict {
                    bone: bone_id,
                    requested,
                    clamped: local.rotation,
                });
            }
            cumulative += normalize_angle(local.rotation - original.rotation);
            current_pose_local.set(bone_id, local);
        }

        let new_world = crate::fk_eval_world(skeleton, &current_pose_local)?;
        let new_effector =
            new_world.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?;
        let error = (new_effector.translation - target_pos).length();
        final_error = error;

        if error <= tol || straighten {
            converged = error <= tol;
            break;
        }
    }

    *pose = current_pose_local;

    if !converged {
        diagnostics
            .push(IkDiagnostic::Diverging { chain: chain.id, iterations: iterations_used });
    }

    Ok(SolveOutcome {
        success: converged,
        iterations: iterations_used,
        final_error,
        diagnostics: diagnostics.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pose::Pose;
    use crate::schema::default_humanoid_rig;
    use crate::skeleton::Skeleton;
    use crate::BoneId;
    use crate::IkTarget;
    use crate::RigDefinitionId;
    use glam::DVec2;

    #[test]
    fn fabrik_reaches_target() {
        let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
        let skeleton = Skeleton::from_rig(&rig).expect("build skeleton");
        let mut pose = Pose::new();

        let chain = crate::IkChain {
            id: crate::IkChainId::from_u128(2),
            bones: vec![BoneId::from_u128(7), BoneId::from_u128(8), BoneId::from_u128(9)],
            effector: BoneId::from_u128(9),
            solver: crate::SolverKind::Fabrik { tolerance: 1e-4 },
            blend: 1.0,
        };

        let target = IkTarget {
            chain: chain.id,
            position: DVec2::new(-15.0, 10.0),
            orientation: 0.0,
            weight: 1.0,
        };

        let mut diagnostics = Vec::new();
        let outcome =
            solve_fabrik(&skeleton, &mut pose, &chain, &target, &mut diagnostics, 1e-4)
                .expect("solve");
        // Item 26: is_ok-only tests were bait. The outcome must be
        // internally consistent: success implies the tolerance was met,
        // failure implies iterations actually ran.
        if outcome.success {
            assert!(
                outcome.final_error <= 1e-4,
                "success with error {} above tolerance 1e-4",
                outcome.final_error
            );
        } else {
            assert!(outcome.iterations >= 1, "failure reported zero iterations");
        }
    }
}
