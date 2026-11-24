//! Root motion, contact locks and stabilization (spec §27 Data structures, Algorithms).

use crate::error::{CharError, CharResult};
use crate::skeleton::Skeleton;
use crate::BoneId;
use anim_core::Rational;
use glam::DVec2;
use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

/// Root transform.

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RootTransform {
    pub position: DVec2,
    pub rotation: f64,
    pub depth: f64,
}

impl RootTransform {
    pub fn identity() -> Self {
        Self { position: DVec2::ZERO, rotation: 0.0, depth: 0.0 }
    }
}

/// Root motion delta between two poses.

#[derive(Debug, Clone)]
pub struct RootDelta {
    pub translation: DVec2,
    pub rotation: f64,
    pub duration: Rational,
}

impl RootDelta {
    pub fn zero(duration: Rational) -> Self {
        Self { translation: DVec2::ZERO, rotation: 0.0, duration }
    }
}

/// Contact lock release condition.

#[derive(Debug, Clone)]
pub enum LockRelease {
    /// Release at specific frame.
    Frame(anim_core::FramePos),
    /// Release when condition met (custom).
    Condition(String),
    /// Never release (manual only).
    Manual,
}

/// A validated ground plane: unit normal + signed distance from the origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundPlane {
    pub normal: DVec2,
    pub distance: f64,
}

impl GroundPlane {
    /// Normalize the authored normal at validation; refuse zero/non-finite.
    pub fn new(normal: DVec2, distance: f64) -> CharResult<Self> {
        let len = normal.length();
        if !len.is_finite() || len <= f64::EPSILON || !distance.is_finite() {
            return Err(CharError::InvalidRigDefinition(
                "ground plane needs a finite non-zero normal and finite distance".into(),
            ));
        }
        Ok(Self { normal: normal / len, distance })
    }

    /// Project a world point onto the plane: p - n·(dot(n,p) - distance).
    pub fn project(&self, p: DVec2) -> DVec2 {
        p - self.normal * (self.normal.dot(p) - self.distance)
    }
}

/// An active ground constraint for one effector (sole/heel/toe).
///
/// The pin is acquired once and persists until release; swing/jump spans are
/// represented by `active = false` and never project. Manual pins override
/// the projection.
#[derive(Debug, Clone)]
pub struct GroundContact {
    pub bone: BoneId,
    /// Local anchor from the effector (ankle) head to the sole contact point.
    pub sole_offset: DVec2,
    /// Orientation of the effector at contact acquisition.
    pub orientation: f64,
    pub plane: GroundPlane,
    /// Acquired world pin for the sole (persists until release).
    pub pin: DVec2,
    pub release: LockRelease,
    pub active: bool,
}

impl GroundContact {
    /// Acquire a contact from the current world effector head and its local
    /// sole anchor. `sole = ankle_world + rotate(orientation, sole_offset)`;
    /// `pin = sole - n·(dot(n,sole) - distance)`.
    pub fn acquire(
        bone: BoneId,
        ankle_world: DVec2,
        orientation: f64,
        sole_offset: DVec2,
        plane: GroundPlane,
        release: LockRelease,
    ) -> CharResult<Self> {
        if !ankle_world.x.is_finite()
            || !ankle_world.y.is_finite()
            || !orientation.is_finite()
            || !sole_offset.x.is_finite()
            || !sole_offset.y.is_finite()
        {
            return Err(CharError::NonFinite {
                context: format!("ground contact acquisition for bone {bone}"),
                value: ankle_world.x
                    + ankle_world.y
                    + orientation
                    + sole_offset.x
                    + sole_offset.y,
            });
        }
        if !matches!(release, LockRelease::Frame(_) | LockRelease::Manual) {
            return Err(CharError::InvalidRigDefinition(format!(
                "ground contact for bone {bone}: unsupported release condition (no authored event mapping)"
            )));
        }
        let (c, s) = (orientation.cos(), orientation.sin());
        let rotated = DVec2::new(
            c * sole_offset.x - s * sole_offset.y,
            s * sole_offset.x + c * sole_offset.y,
        );
        let sole = ankle_world + rotated;
        let pin = plane.project(sole);
        Ok(Self { bone, sole_offset, orientation, plane, pin, release, active: true })
    }

    /// The ankle IK target that places this contact's sole on its pin:
    /// `ankle = pin - rotate(foot_orientation, sole_offset)`.
    pub fn ankle_target(&self, foot_orientation: f64) -> DVec2 {
        let (c, s) = (foot_orientation.cos(), foot_orientation.sin());
        let rotated = DVec2::new(
            c * self.sole_offset.x - s * self.sole_offset.y,
            s * self.sole_offset.x + c * self.sole_offset.y,
        );
        self.pin - rotated
    }

    /// Whether this constraint is released at `at`. `Frame` is exact
    /// (release at the authored frame), `Manual` never auto-releases.
    pub fn released_at(&self, at: anim_core::FramePos) -> CharResult<bool> {
        match self.release {
            LockRelease::Frame(f) => Ok(at >= f),
            LockRelease::Manual => Ok(false),
            LockRelease::Condition(_) => Err(CharError::InvalidRigDefinition(
                "named contact release condition has no authored event mapping".into(),
            )),
        }
    }
}

/// Contact lock for hand/foot pinning.

#[derive(Debug, Clone)]
pub struct ContactLock {
    pub active: bool,
    /// World-space sole/contact pin, not the ankle target.
    pub world_pin: DVec2,
    /// Effector-local offset from ankle to the pinned contact point.
    pub sole_offset: DVec2,
    /// Desired world-space effector orientation while planted.
    pub orientation: f64,
    pub release: LockRelease,
    pub bone: BoneId,
}

impl ContactLock {
    pub fn new(bone: BoneId, world_pin: DVec2) -> Self {
        Self {
            active: true,
            world_pin,
            sole_offset: DVec2::ZERO,
            orientation: 0.0,
            release: LockRelease::Manual,
            bone,
        }
    }

    pub fn released_at(&self, at: anim_core::FramePos) -> CharResult<bool> {
        match self.release {
            LockRelease::Frame(frame) => Ok(at >= frame),
            LockRelease::Manual => Ok(false),
            LockRelease::Condition(_) => Err(CharError::InvalidRigDefinition(
                "named contact release condition has no authored event mapping".into(),
            )),
        }
    }
}

/// Extract root motion between two poses.
pub fn extract_root_motion(
    skeleton: &Skeleton,
    from: &crate::pose::Pose,
    to: &crate::pose::Pose,
    duration: Rational,
) -> CharResult<RootDelta> {
    let from_world = crate::fk_eval_world(skeleton, from)?;
    let to_world = crate::fk_eval_world(skeleton, to)?;

    let root_id = skeleton
        .topological_order()
        .first()
        .copied()
        .ok_or(CharError::InvalidRigDefinition("skeleton has no root".into()))?;

    let from_root = from_world.get(root_id).ok_or(CharError::BoneNotFound(root_id))?;
    let to_root = to_world.get(root_id).ok_or(CharError::BoneNotFound(root_id))?;

    let translation = to_root.translation - from_root.translation;
    let rotation = crate::normalize_angle(to_root.rotation - from_root.rotation);

    Ok(RootDelta { translation, rotation, duration })
}

/// Apply root motion to a pose.
pub fn apply_root_motion(
    pose: &mut crate::pose::Pose,
    delta: &RootDelta,
    skeleton: &Skeleton,
) -> CharResult<()> {
    let root_id = skeleton
        .topological_order()
        .first()
        .copied()
        .ok_or(CharError::InvalidRigDefinition("skeleton has no root".into()))?;

    if let Some(local) = pose.get(root_id) {
        let mut new_local = *local;
        new_local.translation.x += delta.translation.x;
        new_local.translation.y += delta.translation.y;
        new_local.rotation = crate::normalize_angle(new_local.rotation + delta.rotation);
        pose.set(root_id, new_local);
    }
    Ok(())
}

/// Full-body stabilization: keep planted soles fixed while the owner
/// translates, by moving the pelvis by a bounded amount and re-solving the
/// locked chains. Ancestor stretching (adding translation up the chain,
/// including the bones themselves) is deliberately NOT used — it changes
/// link lengths and slides the sole (Task 06 plant).
pub fn stabilize_contacts(
    skeleton: &Skeleton,
    pose: &mut crate::pose::Pose,
    contacts: &BTreeMap<BoneId, GroundContact>,
    pelvis_limit: f64,
) -> CharResult<()> {
    if contacts.is_empty() {
        return Ok(());
    }
    if !pelvis_limit.is_finite() || pelvis_limit < 0.0 {
        return Err(CharError::InvalidRigDefinition(
            "pelvis stabilization limit must be finite and non-negative".into(),
        ));
    }
    if pelvis_limit == 0.0 {
        return Ok(());
    }

    let mut remaining = pelvis_limit;
    let mut stabilized = pose.clone();
    let mut best = stabilized.clone();
    let mut best_residual = f64::INFINITY;

    for _iter in 0..crate::solver_constants::STABILIZATION_MAX_ITERATIONS {
        let world = crate::fk_eval_world(skeleton, &stabilized)?;
        let mut sum = DVec2::ZERO;
        let mut count = 0usize;
        let mut max_residual: f64 = 0.0;

        // Stable id order from BTreeMap.
        for (bone_id, contact) in contacts.iter().filter(|(_, c)| c.active) {
            let bone_world =
                world.get(*bone_id).ok_or(CharError::BoneNotFound(*bone_id))?;
            let sole =
                bone_world.translation + rotate(bone_world.rotation, contact.sole_offset);
            let residual = (sole - contact.pin).length();
            max_residual = max_residual.max(residual);

            // Propose a pelvis displacement toward the pin by the residual.
            let proposal = contact.pin - sole;
            if proposal.x.is_finite() && proposal.y.is_finite() {
                sum += proposal;
                count += 1;
            }
        }

        let residual = max_residual;
        if residual < best_residual {
            best_residual = residual;
            best = stabilized.clone();
        }
        if residual < crate::solver_constants::STABILIZATION_TOLERANCE {
            break;
        }
        if count == 0 {
            break;
        }

        // Average, cap by the REMAINING authored pelvis budget, apply to the
        // pelvis root, then re-solve any inferable two-bone contact chain.
        let mut displacement = sum / (count as f64);
        let dlen = displacement.length();
        if dlen > remaining && dlen > 0.0 {
            displacement *= remaining / dlen;
        }
        if !apply_pelvis_translation(skeleton, &mut stabilized, displacement)? {
            break;
        }
        remaining -= displacement.length();
        for (bone, contact) in contacts.iter().filter(|(_, c)| c.active) {
            solve_contact_chain(skeleton, &mut stabilized, *bone, contact)?;
        }
        if remaining <= crate::solver_constants::STABILIZATION_TOLERANCE {
            break;
        }
    }

    let final_residual = contact_residual(skeleton, &stabilized, contacts)?;
    if final_residual < best_residual {
        best = stabilized;
    }
    *pose = best;
    Ok(())
}

fn contact_residual(
    skeleton: &Skeleton,
    pose: &crate::pose::Pose,
    contacts: &BTreeMap<BoneId, GroundContact>,
) -> CharResult<f64> {
    let world = crate::fk_eval_world(skeleton, pose)?;
    let mut max_residual = 0.0f64;
    for (bone, contact) in contacts.iter().filter(|(_, contact)| contact.active) {
        let effector = world.get(*bone).ok_or(CharError::BoneNotFound(*bone))?;
        let sole = effector.translation + rotate(effector.rotation, contact.sole_offset);
        max_residual = max_residual.max((sole - contact.pin).length());
    }
    Ok(max_residual)
}

fn inferred_contact_chain(
    skeleton: &Skeleton,
    effector: BoneId,
) -> CharResult<Option<crate::IkChain>> {
    let Some(middle) = skeleton.parent(effector)? else {
        return Ok(None);
    };
    let Some(proximal) = skeleton.parent(middle)? else {
        return Ok(None);
    };
    if skeleton.bone(proximal)?.length <= 0.0 || skeleton.bone(middle)?.length <= 0.0 {
        return Ok(None);
    }
    Ok(Some(crate::IkChain {
        id: crate::IkChainId::from_u128(effector.0 .0.as_u128()),
        bones: vec![proximal, middle],
        effector,
        solver: crate::SolverKind::TwoBone {
            pole: crate::ik::two_bone::PoleSource::AuthoredSign(1),
        },
        blend: 1.0,
    }))
}

fn solve_contact_chain(
    skeleton: &Skeleton,
    pose: &mut crate::pose::Pose,
    effector: BoneId,
    contact: &GroundContact,
) -> CharResult<()> {
    let Some(chain) = inferred_contact_chain(skeleton, effector)? else {
        return Ok(());
    };
    let target = crate::IkTarget {
        chain: chain.id,
        position: contact.ankle_target(contact.orientation),
        orientation: contact.orientation,
        weight: 1.0,
    };
    let mut diagnostics = Vec::new();
    crate::ik::solve_two_bone(
        skeleton,
        pose,
        &chain,
        &target,
        &mut diagnostics,
        crate::ik::two_bone::PoleSource::AuthoredSign(1),
    )?;
    if let Some(parent) = skeleton.bone(effector)?.parent {
        let world = crate::fk_eval_world(skeleton, pose)?;
        let parent_world = world.get(parent).ok_or(CharError::BoneNotFound(parent))?;
        if let Some(local) = pose.get(effector).copied() {
            let mut updated = local;
            updated.rotation = crate::normalize_angle(
                contact.orientation
                    - parent_world.rotation
                    - skeleton.bone(effector)?.rest.rotation,
            );
            pose.set(effector, updated);
        }
    }
    Ok(())
}

/// Move the pelvis/root bone by `delta` in its local space. Returns false if
/// the rig has no root bone (nothing to move).
fn apply_pelvis_translation(
    skeleton: &Skeleton,
    pose: &mut crate::pose::Pose,
    delta: DVec2,
) -> CharResult<bool> {
    let root = match skeleton.topological_order().first().copied() {
        Some(r) => r,
        None => return Ok(false),
    };
    let mut local =
        pose.get(root).copied().unwrap_or_else(crate::pose::LocalTransform::identity);
    local.translation += delta;
    pose.set(root, local);
    Ok(true)
}

fn rotate(orientation: f64, v: DVec2) -> DVec2 {
    let (c, s) = (orientation.cos(), orientation.sin());
    DVec2::new(c * v.x - s * v.y, s * v.x + c * v.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    use anim_core::Rational;
    use glam::DVec2;

    #[test]
    fn root_transform_identity() {
        let rt = RootTransform::identity();
        assert_eq!(rt.position, DVec2::ZERO);
        assert_eq!(rt.rotation, 0.0);
    }

    #[test]
    fn root_delta_zero() {
        let dur = Rational::new(1, 24).unwrap();
        let rd = RootDelta::zero(dur);
        assert_eq!(rd.translation, DVec2::ZERO);
        assert_eq!(rd.rotation, 0.0);
    }

    #[test]
    fn contact_lock_new() {
        let bone = BoneId::from_u128(1);
        let pin = DVec2::new(10.0, 0.0);
        let lock = ContactLock::new(bone, pin);
        assert!(lock.active);
        assert_eq!(lock.world_pin, pin);
        assert_eq!(lock.bone, bone);
    }
}
