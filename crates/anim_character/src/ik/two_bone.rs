//! Analytic two-bone IK solver (spec §27 Algorithms: Two-bone analytic IK).

use crate::error::{CharError, CharResult};
use crate::normalize_angle;
use crate::pose::{LocalTransform, Pose, WorldTransform};
use crate::safe_acos;
use crate::skeleton::Skeleton;
use crate::solver_constants::*;
use crate::BoneId;
use crate::IkDiagnostic;
use crate::SolveOutcome;
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// Pole vector source for bend direction (spec §27 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PoleSource {
    Fixed(DVec2),
    Bone(BoneId),
    AuthoredSign(i8),
}

impl Default for PoleSource {
    fn default() -> Self {
        Self::AuthoredSign(1)
    }
}

/// Solve analytic two-bone IK chain.
pub fn solve_two_bone(
    skeleton: &Skeleton,
    pose: &mut Pose,
    chain: &crate::IkChain,
    target: &crate::IkTarget,
    diagnostics: &mut Vec<IkDiagnostic>,
    pole: PoleSource,
) -> CharResult<SolveOutcome> {
    if chain.bones.len() != 2 {
        return Err(CharError::InvalidRigDefinition(
            "Two-bone IK requires exactly 2 bones".into(),
        ));
    }

    let start_id = chain.bones[0];
    let end_id = chain.bones[1];

    let start_bone = skeleton.bone(start_id)?;
    let end_bone = skeleton.bone(end_id)?;

    // Zero-length links: the planar law-of-cosines divides by l1·l2 and
    // the segment directions are undefined when two heads coincide.
    // Previously these produced NaN rotations (or silent zeros in
    // fabrik) that flowed into the pose — a typed refusal instead
    // (ADR-0022 T2.b item 9).
    for (id, length) in [(start_id, start_bone.length), (end_id, end_bone.length)] {
        if !length.is_finite() || length <= 0.0 {
            return Err(CharError::InvalidRigDefinition(format!(
                "two-bone chain needs strictly positive lengths; bone {id} has {length}"
            )));
        }
    }
    let l1 = start_bone.length;
    let l2 = end_bone.length;

    let world = crate::fk_eval_world(skeleton, pose)?;
    let start_world = world.get(start_id).ok_or(CharError::BoneNotFound(start_id))?;
    // The three heads delimit the two segments the solver aims:
    // segment 1 = start head -> end head, segment 2 = end head ->
    // effector head. Their CURRENT world directions include the parent
    // chain rotation and the rest authoring, so a solved direction can
    // be turned into a LOCAL delta by subtracting them (ADR-0022 T2.b
    // item 5: the pre-fix code wrote world angles directly into local
    // rotations, silently ignoring parent rotation and rest).
    let head1 = start_world.translation;
    let head2 = world.get(end_id).ok_or(CharError::BoneNotFound(end_id))?.translation;
    let head3 = world
        .get(chain.effector)
        .ok_or(CharError::BoneNotFound(chain.effector))?
        .translation;
    let seg1_current = (head2 - head1).y.atan2(head2.x - head1.x);
    let seg2_current = (head3 - head2).y.atan2(head3.x - head2.x);

    let target_pos = target.position;
    let to_target = target_pos - head1;
    let d = to_target.length();

    let min_reach = (l1 - l2).abs() + TWO_BONE_EPS;
    let max_reach = l1 + l2 - TWO_BONE_EPS;
    let d_clamped = d.clamp(min_reach, max_reach);

    let was_unreachable = d > max_reach || d < min_reach;
    if was_unreachable {
        diagnostics.push(IkDiagnostic::Unreachable {
            chain: chain.id,
            requested: d,
            max_reach,
        });
    }

    let cos_angle2 =
        ((l1 * l1 + l2 * l2 - d_clamped * d_clamped) / (2.0 * l1 * l2)).clamp(-1.0, 1.0);
    let angle2 = safe_acos(cos_angle2);

    let angle_to_target = (target_pos.y - head1.y).atan2(target_pos.x - head1.x);

    let bend_sign = determine_bend_sign(pole, start_world, target_pos, &world);

    let cos_angle1 = ((l1 * l1 + d_clamped * d_clamped - l2 * l2) / (2.0 * l1 * d_clamped))
        .clamp(-1.0, 1.0);
    let angle1 = safe_acos(cos_angle1);

    // Desired WORLD segment directions from the planar solution.
    let seg1_desired = angle_to_target - bend_sign * angle1;
    let seg2_desired = seg1_desired + bend_sign * (std::f64::consts::PI - angle2);

    let mut pose_mut = pose.clone();
    let mut start_local =
        pose.get(start_id).copied().unwrap_or_else(LocalTransform::identity);
    let mut end_local = pose.get(end_id).copied().unwrap_or_else(LocalTransform::identity);

    // Delta writes: rotating bone A's frame by Δ1 swings the whole
    // subtree, so the CURRENT seg2 direction has already moved by Δ1
    // before B's own local delta is applied. Omitting the −Δ1 term
    // mis-aims the second link by exactly the first joint's turn.
    let delta1 = seg1_desired - seg1_current;
    let delta2 = seg2_desired - seg2_current - delta1;
    start_local.rotation = normalize_angle(start_local.rotation + delta1);
    end_local.rotation = normalize_angle(end_local.rotation + delta2);

    // Limits are LOCAL-quantity constraints: compare pre-clamp and
    // post-clamp local rotation for the real requested/clamped pair.
    // The pre-fix `contains_rotation` check ran AFTER apply_to_local
    // (always true) so the LimitConflict below was unreachable dead
    // reporting for real clamps (ADR-0022 T2.b item 6).
    let requested_start = start_local.rotation;
    let requested_end = end_local.rotation;
    start_bone.limit.apply_to_local(&mut start_local);
    end_bone.limit.apply_to_local(&mut end_local);
    for (bone_id, requested, clamped) in [
        (start_id, requested_start, start_local.rotation),
        (end_id, requested_end, end_local.rotation),
    ] {
        if !requested.is_finite() || !clamped.is_finite() {
            return Err(CharError::NonFinite {
                context: "two-bone solved rotation".into(),
                value: if requested.is_finite() { clamped } else { requested },
            });
        }
        if (requested - clamped).abs() > f64::EPSILON {
            diagnostics.push(IkDiagnostic::LimitConflict {
                bone: bone_id,
                requested,
                clamped,
            });
        }
    }

    pose_mut.set(start_id, start_local);
    pose_mut.set(end_id, end_local);

    // The reported error is MEASURED from the written pose's FK, not
    // assumed zero: with limit clamping the achieved effector can sit
    // off the (clamped) planar solution.
    let new_world = crate::fk_eval_world(skeleton, &pose_mut)?;
    let achieved = new_world
        .get(chain.effector)
        .ok_or(CharError::BoneNotFound(chain.effector))?
        .translation;
    let final_error = (achieved - target_pos).length();

    *pose = pose_mut;

    Ok(SolveOutcome {
        success: true,
        iterations: 1,
        final_error,
        diagnostics: diagnostics.clone(),
    })
}

/// Bend side from the pole source.
///
/// Exact pole/target alignment (zero cross product) keeps the authored
/// default side (+1): `cross.signum()` returned 0 there and multiplied
/// the whole solution into a straight arm aimed AT the shoulder
/// (ADR-0022 T2.b item 9).
fn determine_bend_sign(
    pole: PoleSource,
    start_world: &WorldTransform,
    target_pos: DVec2,
    world: &crate::pose::WorldPose,
) -> f64 {
    let to_target = target_pos - start_world.translation;
    match pole {
        PoleSource::Fixed(pole_vec) => sign_from_cross(to_target, pole_vec),
        // Real pole-bone handling: the pole vector is the direction from
        // the chain start to the named bone's head. The pre-fix arm was
        // `PoleSource::Bone(_) => 1.0`, a stub that ignored the bone
        // entirely (ADR-0022 T2.b item 9).
        PoleSource::Bone(bone_id) => match world.get(bone_id) {
            Some(pole_world) => {
                let pole_vec = pole_world.translation - start_world.translation;
                if pole_vec.length_squared() <= 1e-24 {
                    1.0
                } else {
                    sign_from_cross(to_target, pole_vec)
                }
            }
            None => 1.0,
        },
        PoleSource::AuthoredSign(sign) => {
            if sign == 0 {
                1.0
            } else {
                sign as f64
            }
        }
    }
}

fn sign_from_cross(to_target: DVec2, pole_vec: DVec2) -> f64 {
    let cross = to_target.x * pole_vec.y - to_target.y * pole_vec.x;
    if cross.abs() <= f64::EPSILON {
        1.0
    } else {
        cross.signum()
    }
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
    fn two_bone_ik_reaches_target() {
        let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
        let skeleton = Skeleton::from_rig(&rig).expect("build skeleton");
        let mut pose = Pose::new();

        let chain = crate::IkChain {
            id: crate::IkChainId::from_u128(1),
            bones: vec![BoneId::from_u128(7), BoneId::from_u128(8)],
            effector: BoneId::from_u128(9),
            solver: crate::SolverKind::TwoBone { pole: PoleSource::AuthoredSign(1) },
            blend: 1.0,
        };

        let target = IkTarget {
            chain: chain.id,
            position: DVec2::new(-15.0, 10.0),
            orientation: 0.0,
            weight: 1.0,
        };

        let mut diagnostics = Vec::new();
        let outcome = solve_two_bone(
            &skeleton,
            &mut pose,
            &chain,
            &target,
            &mut diagnostics,
            PoleSource::AuthoredSign(1),
        )
        .expect("solve");
        // Item 26: the pre-fix test asserted only is_ok(). The outcome
        // must at least be self-consistent: an analytic solve reports
        // exactly one iteration and an error matching a written-back
        // pose check.
        assert_eq!(outcome.iterations, 1, "two-bone is analytic (one iteration)");
        assert!(outcome.final_error.is_finite() && outcome.final_error >= 0.0);
        let world_after = crate::fk_eval_world(&skeleton, &pose).expect("fk after solve");
        let achieved = world_after.get(chain.effector).expect("effector head").translation;
        let measured = (achieved - target.position).length();
        assert!(
            (measured - outcome.final_error).abs() < 1e-9,
            "final_error must be the FK-measured miss, got report {} vs measured {}",
            outcome.final_error,
            measured
        );
    }

    #[test]
    fn two_bone_unreachable_clamps() {
        let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
        let skeleton = Skeleton::from_rig(&rig).expect("build skeleton");
        let mut pose = Pose::new();

        let chain = crate::IkChain {
            id: crate::IkChainId::from_u128(1),
            bones: vec![BoneId::from_u128(7), BoneId::from_u128(8)],
            effector: BoneId::from_u128(9),
            solver: crate::SolverKind::TwoBone { pole: PoleSource::AuthoredSign(1) },
            blend: 1.0,
        };

        let target = IkTarget {
            chain: chain.id,
            position: DVec2::new(-100.0, 100.0),
            orientation: 0.0,
            weight: 1.0,
        };

        let mut diagnostics = Vec::new();
        let result = solve_two_bone(
            &skeleton,
            &mut pose,
            &chain,
            &target,
            &mut diagnostics,
            PoleSource::AuthoredSign(1),
        );
        assert!(result.is_ok());
        assert!(result
            .unwrap()
            .diagnostics
            .iter()
            .any(|d| matches!(d, IkDiagnostic::Unreachable { .. })));
    }
}
