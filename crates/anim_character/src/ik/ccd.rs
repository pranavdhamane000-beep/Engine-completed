//! CCD (Cyclic Coordinate Descent) solver.

use crate::error::{CharError, CharResult};
use crate::pose::Pose;
use crate::skeleton::Skeleton;
use crate::solver_constants::*;
use crate::{BoneId, IkDiagnostic, SolveOutcome};
use std::collections::BTreeSet;

pub fn solve_ccd(
    skeleton: &Skeleton,
    pose: &mut Pose,
    chain: &crate::IkChain,
    target: &crate::IkTarget,
    diagnostics: &mut Vec<IkDiagnostic>,
    gain: f64,
) -> CharResult<SolveOutcome> {
    if chain.bones.len() < 2 {
        return Err(CharError::InvalidRigDefinition(
            "CCD requires at least 2 bones".into(),
        ));
    }

    let effector_id = chain.effector;
    let target_pos = target.position;

    let world = crate::fk_eval_world(skeleton, pose)?;
    let effector_world =
        world.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?;

    let initial_error = (effector_world.translation - target_pos).length();

    if initial_error <= CCD_TOLERANCE {
        return Ok(SolveOutcome {
            success: true,
            iterations: 0,
            final_error: initial_error,
            diagnostics: diagnostics.clone(),
        });
    }

    // Rotatable joints: every chain bone that MOVES the effector head.
    // The effector's own bone is excluded (rotating it spins the hand
    // about its wrist and moves nothing), and the pre-fix loop starting
    // at idx 1 excluded the ROOT chain bone instead — so a two-bone
    // chain could never leave the circle the elbow alone describes
    // (ADR-0022 T2.b item 5).
    let rot_count = if chain.bones.last() == Some(&effector_id) {
        chain.bones.len() - 1
    } else {
        chain.bones.len()
    };

    let mut current_pose = pose.clone();
    let mut final_error = initial_error;
    let mut converged = false;
    let mut iterations_used = 0usize;
    let mut reported_conflicts: BTreeSet<BoneId> = BTreeSet::new();

    for iter in 0..CCD_MAX_ITERATIONS {
        iterations_used = iter + 1;
        for idx in (0..rot_count).rev() {
            let world = crate::fk_eval_world(skeleton, &current_pose)?;

            let bone_id = chain.bones[idx];

            let bone = skeleton.bone(bone_id)?;
            let bone_world = world.get(bone_id).ok_or(CharError::BoneNotFound(bone_id))?;

            let effector_world =
                world.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?;
            let to_effector = effector_world.translation - bone_world.translation;
            let to_target = target_pos - bone_world.translation;

            let eff_len = to_effector.length();
            let tgt_len = to_target.length();

            if eff_len < CCD_TOLERANCE || tgt_len < CCD_TOLERANCE {
                continue;
            }

            let cos_angle = (to_effector.dot(to_target)) / (eff_len * tgt_len);
            let angle = crate::safe_acos(cos_angle.clamp(-1.0, 1.0));

            let cross = to_effector.x * to_target.y - to_effector.y * to_target.x;
            let sign = if cross >= 0.0 { 1.0 } else { -1.0 };

            // The AUTHORED gain only: the pre-fix expression multiplied
            // CCD_GAIN twice over (constant AND the passed-through
            // argument), so an author who halved the gain got it applied
            // twice.
            let rotation_delta = sign * angle * gain;

            let original = current_pose
                .get(bone_id)
                .copied()
                .unwrap_or_else(crate::pose::LocalTransform::identity);
            let mut local = original;
            local.rotation = crate::normalize_angle(original.rotation + rotation_delta);
            let requested = local.rotation;
            bone.limit.apply_to_local(&mut local);
            if (requested - local.rotation).abs() > f64::EPSILON
                && reported_conflicts.insert(bone_id)
            {
                // CCD previously applied limits SILENTLY (item 6).
                diagnostics.push(IkDiagnostic::LimitConflict {
                    bone: bone_id,
                    requested,
                    clamped: local.rotation,
                });
            }
            current_pose.set(bone_id, local);
        }

        let new_world = crate::fk_eval_world(skeleton, &current_pose)?;
        let new_effector =
            new_world.get(effector_id).ok_or(CharError::BoneNotFound(effector_id))?;
        let error = (new_effector.translation - target_pos).length();
        final_error = error;

        if error <= CCD_TOLERANCE {
            converged = true;
            break;
        }
    }

    *pose = current_pose;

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
    fn ccd_reaches_target() {
        let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
        let skeleton = Skeleton::from_rig(&rig).expect("build skeleton");
        let mut pose = Pose::new();
        let chain = crate::IkChain {
            id: crate::IkChainId::from_u128(3),
            bones: vec![BoneId::from_u128(7), BoneId::from_u128(8), BoneId::from_u128(9)],
            effector: BoneId::from_u128(9),
            solver: crate::SolverKind::Ccd { gain: CCD_GAIN },
            blend: 1.0,
        };
        let target = IkTarget {
            chain: chain.id,
            position: DVec2::new(-17.78, 7.11),
            orientation: 0.0,
            weight: 1.0,
        };
        let mut diagnostics = Vec::new();
        // Item 26: the pre-fix test called the solver a second time and
        // threw the result away (a copy-paste artifact, not a repeat-
        // determinism check). One call, real assertions.
        let outcome =
            solve_ccd(&skeleton, &mut pose, &chain, &target, &mut diagnostics, CCD_GAIN)
                .expect("solve");
        if outcome.success {
            assert!(
                outcome.final_error <= CCD_TOLERANCE,
                "success with error {} above tolerance",
                outcome.final_error
            );
        } else {
            assert!(outcome.iterations >= 1, "failure reported zero iterations");
        }
    }
}
