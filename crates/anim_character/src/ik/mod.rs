//! Inverse Kinematics solvers (spec §27 Algorithms).
//!
//! Implements analytic two-bone IK, FABRIK, CCD, and Jacobian DLS.
//! All solvers enforce limits inside iteration, never after.

pub mod ccd;
pub mod fabrik;
pub mod jacobian;
pub mod switch;
pub mod two_bone;

pub use ccd::solve_ccd;
pub use fabrik::solve_fabrik;
pub use jacobian::solve_jacobian_dls;
pub use switch::{blend_ik_fk, lerp_angle};
pub use two_bone::solve_two_bone;
// Types are re-exported from crate root (defined in types.rs)

use crate::error::{CharError, CharResult};
use crate::pose::Pose;
use crate::skeleton::Skeleton;
use crate::{IkChain, IkTarget, SolveOutcome, SolverKind};
use glam::DVec2;

/// Dispatch solver based on chain configuration.
pub fn solve_ik(
    skeleton: &Skeleton,
    pose: &mut Pose,
    chain: &IkChain,
    target: &IkTarget,
    diagnostics: &mut Vec<crate::IkDiagnostic>,
) -> CharResult<SolveOutcome> {
    match chain.solver {
        SolverKind::TwoBone { pole } => {
            solve_two_bone(skeleton, pose, chain, target, diagnostics, pole)
        }
        SolverKind::Fabrik { tolerance } => {
            solve_fabrik(skeleton, pose, chain, target, diagnostics, tolerance)
        }
        SolverKind::Ccd { gain } => {
            solve_ccd(skeleton, pose, chain, target, diagnostics, gain)
        }
        SolverKind::JacobianDls { lambda } => {
            solve_jacobian_dls(skeleton, pose, chain, target, diagnostics, lambda)
        }
    }
}

/// Inverse the owner root transform on a WORLD point, producing a rig-local point.
fn root_inverse_point(root: &crate::motion::RootTransform, p: glam::DVec2) -> glam::DVec2 {
    let d = p - root.position;
    let (c, s) = (root.rotation.cos(), root.rotation.sin());
    // R(-θ) = [[cos, sin], [-sin, cos]]
    glam::DVec2::new(c * d.x + s * d.y, -s * d.x + c * d.y)
}

/// Compose owner root with a rig-local world transform, adding the owner
/// depth exactly once (spec §27: final world = owner_root × rig_world).
fn apply_owner_root(
    root: &crate::motion::RootTransform,
    rig: &crate::pose::WorldTransform,
) -> crate::pose::WorldTransform {
    use crate::pose::{decompose_trs, mat_mul, trs_matrix, world_to_matrix};
    let owner = trs_matrix(root.position, root.rotation, glam::DVec2::ONE);
    let combined = mat_mul(&owner, &world_to_matrix(rig));
    let (rotation, sx, sy, tx, ty) = decompose_trs(&combined);
    crate::pose::WorldTransform {
        translation: glam::DVec2::new(tx, ty),
        rotation,
        scale: glam::DVec2::new(sx, sy),
        depth: rig.depth + root.depth,
    }
}

/// Aggregate simultaneous positive target weights into a weighted centroid
/// position and a shortest-arc weighted orientation about the first target.
/// Returns (position, orientation, total_weight). Zero-weight targets are
/// skipped; negative or non-finite weights are a typed refusal.
fn aggregate_targets(targets: &[IkTarget]) -> CharResult<(glam::DVec2, f64, f64)> {
    let mut total = 0.0;
    let mut pos = glam::DVec2::ZERO;
    let mut first_orientation = 0.0;
    let mut seen_first = false;
    for t in targets {
        if !t.weight.is_finite() || t.weight < 0.0 {
            return Err(CharError::NonFinite {
                context: format!("IK target weight for chain {}", t.chain),
                value: t.weight,
            });
        }
        if !t.position.x.is_finite()
            || !t.position.y.is_finite()
            || !t.orientation.is_finite()
        {
            return Err(CharError::NonFinite {
                context: format!("IK target pose for chain {}", t.chain),
                value: t.position.x + t.position.y + t.orientation,
            });
        }
        if t.weight == 0.0 {
            continue;
        }
        if !seen_first {
            first_orientation = t.orientation;
            seen_first = true;
        }
        pos += t.position * t.weight;
        total += t.weight;
    }
    if total == 0.0 || !total.is_finite() {
        return Ok((glam::DVec2::ZERO, 0.0, 0.0));
    }
    pos /= total;

    // Shortest-arc weighted orientation about the first target.
    let mut orientation_delta = 0.0;
    for t in targets.iter().filter(|t| t.weight > 0.0) {
        let d = crate::normalize_angle(t.orientation - first_orientation);
        orientation_delta += d * t.weight;
    }
    let orientation = crate::normalize_angle(first_orientation + orientation_delta / total);
    Ok((pos, orientation, total))
}

/// Full-body solve entry point (spec §27 Internal logic).
///
/// Resolves a bounded local/world pose with sockets from the authored chains
/// and targets. The solve is transactional: the caller's `CharacterState` is
/// never mutated. A malformed chain or non-finite value returns a typed
/// `CharError`; unreachable/short segments keep the best finite iterate and
/// report diagnostics.
pub fn solve_full_body(
    state: &crate::CharacterState,
    at: anim_core::FramePos,
) -> CharResult<crate::ResolvedCharacter> {
    use crate::pose::{fk_eval_world, LocalTransform};

    let skeleton = &state.skeleton;
    let input_pose = state.current_pose.clone();
    let root = &state.root_transform;
    let mut diagnostics: Vec<crate::IkDiagnostic> = Vec::new();

    let mut working_pose = input_pose.clone();
    stabilize_contact_locks(
        skeleton,
        &mut working_pose,
        root,
        &state.contact_locks,
        &state.active_chains,
        state.pelvis_correction_limit_world,
        at,
    )?;
    // Chains in BTreeMap order (stable). For each: aggregate targets, convert
    // the world target into rig-local coordinates, solve on scratch, blend,
    // project limits and record the FK residual.
    for (chain_id, chain) in &state.active_chains {
        // An active contact lock pins the sole. The chain solves to the
        // corresponding ankle target, then the effector orientation is set so
        // the rotated sole offset lands on the persisted pin.
        let lock = state
            .contact_locks
            .values()
            .find(|lock| lock.active && lock.bone == chain.effector)
            .cloned();
        let lock = match lock {
            Some(lock) if lock.released_at(at)? => None,
            other => other,
        };

        let (target_world, target_orientation, total_weight) = if let Some(lock) = &lock {
            let (sin, cos) = lock.orientation.sin_cos();
            let rotated = DVec2::new(
                cos * lock.sole_offset.x - sin * lock.sole_offset.y,
                sin * lock.sole_offset.x + cos * lock.sole_offset.y,
            );
            (lock.world_pin - rotated, 0.0, 1.0)
        } else {
            let targets = state.targets.get(chain_id).map(Vec::as_slice).unwrap_or(&[]);
            aggregate_targets(targets)?
        };
        if total_weight == 0.0 {
            continue;
        }

        // Effective alpha = chain.blend × min(1, sum(weights)); an active pin
        // overrides at full blend.
        let alpha =
            if lock.is_some() { chain.blend } else { chain.blend * total_weight.min(1.0) };
        if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) {
            return Err(CharError::BlendWeightOutOfRange(alpha));
        }
        if alpha <= 0.0 {
            continue;
        }

        // World target -> rig-local (solver FK world is rig-local).
        let local_target = root_inverse_point(root, target_world);
        let target = IkTarget {
            chain: *chain_id,
            position: local_target,
            orientation: target_orientation,
            weight: 1.0,
        };

        // Before the law-of-cosines clamp, ensure epsilon-adjusted reach is valid.
        if matches!(chain.solver, SolverKind::TwoBone { .. }) && chain.bones.len() == 2 {
            let l1 = skeleton.bone(chain.bones[0])?.length;
            let l2 = skeleton.bone(chain.bones[1])?.length;
            let eps = 1e-9;
            let max_reach = l1 + l2 - eps;
            let min_reach = (l1 - l2).abs() + eps;
            if !max_reach.is_finite() || !min_reach.is_finite() || min_reach > max_reach {
                return Err(CharError::InvalidRigDefinition(format!(
                    "chain {chain_id}: invalid two-bone reach band ({min_reach}, {max_reach})"
                )));
            }
        }

        // Solve on a scratch clone, keeping the input pose as the FK baseline.
        let mut scratch = working_pose.clone();
        let mut chain_diags: Vec<crate::IkDiagnostic> = Vec::new();
        // Missing locals default to identity control (NOT rest) so rest is not doubled.
        for &bone in &chain.bones {
            if scratch.get(bone).is_none() {
                scratch.set(bone, LocalTransform::identity());
            }
        }
        if scratch.get(chain.effector).is_none() {
            scratch.set(chain.effector, LocalTransform::identity());
        }

        let outcome = solve_ik(skeleton, &mut scratch, chain, &target, &mut chain_diags)?;
        let mut blended = blend_ik_fk(skeleton, &working_pose, &scratch, chain, alpha)?;

        // Terminal orientation on the effector is a separate local rotation
        // applied after the parent solution.
        if let Some(lock) = &lock {
            if let Some(parent) = skeleton.bone(chain.effector)?.parent {
                let blended_world = fk_eval_world(skeleton, &blended)?;
                let parent_world =
                    blended_world.get(parent).ok_or(CharError::BoneNotFound(parent))?;
                if let Some(eff_local) = blended.get(chain.effector).copied() {
                    let mut eff = eff_local;
                    eff.rotation = crate::normalize_angle(
                        lock.orientation
                            - root.rotation
                            - parent_world.rotation
                            - skeleton.bone(chain.effector)?.rest.rotation,
                    );
                    blended.set(chain.effector, eff);
                }
            }
        } else if target.orientation != 0.0 {
            if let Some(eff_local) = blended.get(chain.effector).copied() {
                let mut eff = eff_local;
                eff.rotation = crate::normalize_angle(eff.rotation + target.orientation);
                blended.set(chain.effector, eff);
            }
        }

        // Measure the actual FK residual from the written pose.
        let achieved_world = fk_eval_world(skeleton, &blended)?;
        let achieved = achieved_world
            .get(chain.effector)
            .ok_or(CharError::BoneNotFound(chain.effector))?
            .translation;
        let _residual = (achieved - target.position).length();

        // Keep the best finite iterate: if the solver produced a diverging
        // result, retain the previous working pose and record a diagnostic.
        if outcome
            .diagnostics
            .iter()
            .any(|d| matches!(d, crate::IkDiagnostic::Diverging { .. }))
        {
            diagnostics.extend(chain_diags);
            continue;
        }
        diagnostics.extend(outcome.diagnostics);
        working_pose = blended;
    }

    // Final world = owner_root × rig_world, depth includes owner once.
    let rig_world = fk_eval_world(skeleton, &working_pose)?;
    let mut final_world = crate::pose::WorldPose::new();
    for (&bone, wt) in &rig_world.world {
        final_world.set(bone, apply_owner_root(root, wt));
    }

    // Resolve sockets on the final world.
    let sockets =
        crate::socket::resolve_all_sockets(&final_world, skeleton, &state.sockets)?;
    Ok(crate::ResolvedCharacter {
        skeleton_id: skeleton.rig_id(),
        pose: working_pose,
        world_pose: final_world,
        root_transform: root.clone(),
        contacts: state.contact_locks.clone(),
        sockets,
        frame: at,
        diagnostics,
    })
}

fn stabilize_contact_locks(
    skeleton: &Skeleton,
    pose: &mut Pose,
    root: &crate::motion::RootTransform,
    locks: &std::collections::BTreeMap<crate::BoneId, crate::motion::ContactLock>,
    chains: &std::collections::BTreeMap<crate::types::IkChainId, crate::IkChain>,
    limit: f64,
    at: anim_core::FramePos,
) -> CharResult<()> {
    if !limit.is_finite() || limit < 0.0 {
        return Err(CharError::InvalidRigDefinition(
            "pelvis correction limit must be finite and non-negative".into(),
        ));
    }
    let mut active = Vec::new();
    for lock in locks.values() {
        if lock.active && !lock.released_at(at)? {
            active.push(lock);
        }
    }
    if active.is_empty() || limit == 0.0 {
        return Ok(());
    }
    let mut remaining = limit;
    for _ in 0..crate::solver_constants::STABILIZATION_MAX_ITERATIONS {
        let world = crate::pose::fk_eval_world(skeleton, pose)?;
        let mut fallback = DVec2::ZERO;
        let mut blocked = DVec2::ZERO;
        let mut count = 0usize;
        let mut blocked_count = 0usize;
        for lock in &active {
            let Some(chain) = chains.values().find(|chain| chain.effector == lock.bone)
            else {
                continue;
            };
            let Some(proximal) = chain.bones.first() else {
                continue;
            };
            let Some(pelvis) = skeleton.bone(*proximal)?.parent else {
                continue;
            };
            let effector =
                world.get(lock.bone).ok_or(CharError::BoneNotFound(lock.bone))?;
            let orientation = lock.orientation - root.rotation;
            let rotated_offset = DVec2::new(
                orientation.cos() * lock.sole_offset.x
                    - orientation.sin() * lock.sole_offset.y,
                orientation.sin() * lock.sole_offset.x
                    + orientation.cos() * lock.sole_offset.y,
            );
            let target = root_inverse_point(root, lock.world_pin);
            let ankle_target = target - rotated_offset;
            let hip = world.get(*proximal).ok_or(CharError::BoneNotFound(*proximal))?;
            let reach: f64 = chain
                .bones
                .iter()
                .map(|bone| skeleton.bone(*bone).map(|bone| bone.length))
                .collect::<CharResult<Vec<_>>>()?
                .into_iter()
                .sum();
            let to_target = ankle_target - hip.translation;
            let distance = to_target.length();
            let delta = if distance > reach && distance > 0.0 {
                to_target * ((distance - reach) / distance)
            } else {
                ankle_target - effector.translation
            };
            if delta.is_finite() {
                let pelvis_parent = skeleton.bone(pelvis)?.parent.ok_or_else(|| {
                    CharError::InvalidRigDefinition("pelvis has no parent".into())
                })?;
                let parent_world = world
                    .get(pelvis_parent)
                    .ok_or(CharError::BoneNotFound(pelvis_parent))?;
                let local_delta = DVec2::new(
                    parent_world.rotation.cos() * delta.x
                        + parent_world.rotation.sin() * delta.y,
                    -parent_world.rotation.sin() * delta.x
                        + parent_world.rotation.cos() * delta.y,
                );
                let shortfall = (distance - reach).max(0.0);
                if shortfall > crate::solver_constants::STABILIZATION_TOLERANCE {
                    blocked += local_delta;
                    blocked_count += 1;
                }
                fallback += local_delta;
                count += 1;
            }
        }
        if count == 0 {
            break;
        }
        let mut correction = if blocked_count > 0 {
            blocked / blocked_count as f64
        } else if active.len() == 1 {
            fallback / count as f64
        } else {
            break;
        };
        let length = correction.length();
        if !length.is_finite() || length <= crate::solver_constants::STABILIZATION_TOLERANCE
        {
            break;
        }
        let step = length.min(remaining);
        correction *= step / length;
        let pelvis = chains
            .values()
            .find(|chain| active.iter().any(|lock| lock.bone == chain.effector))
            .and_then(|chain| chain.bones.first())
            .and_then(|bone| skeleton.bone(*bone).ok())
            .and_then(|bone| bone.parent)
            .ok_or_else(|| {
                CharError::InvalidRigDefinition("contact chain has no pelvis".into())
            })?;
        if let Some(local) = pose.get(pelvis).copied() {
            let mut updated = local;
            updated.translation += correction;
            pose.set(pelvis, updated);
        }
        remaining -= step;
        if remaining <= crate::solver_constants::STABILIZATION_TOLERANCE {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn module_compiles() {
        // Just verify the module structure compiles
    }
}
