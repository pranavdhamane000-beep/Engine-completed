//! Weapon attachment resolution (spec §27 Data structures).
//!
//! Resolves weapon world transforms from hand socket world pose and grip
//! offset. Supports blend-in/out for attachment transitions.

use crate::error::CombatResult;
use crate::types::{AttachState, GripId, WeaponTrack};
use anim_character::{
    pose::{decompose_trs, mat_mul, world_to_matrix},
    Socket, SocketId, WorldPose,
};

/// Resolve weapon world transform from hand socket and grip offset.
///
/// weapon_world = hand_socket_world * grip_local_offset
pub fn resolve_attachment(
    world: &WorldPose,
    socket: &Socket,
    grip: &crate::types::GripDefinition,
) -> CombatResult<anim_character::WorldTransform> {
    let bone_world = world.get(socket.bone).ok_or({
        crate::error::CombatError::SocketNotFound { grip: grip.id, socket: grip.hand }
    })?;

    let m_bone = world_to_matrix(bone_world);
    let m_local = socket.local.to_matrix();
    let m_grip = grip.offset.to_matrix();
    // ADR-0022: bone ∘ socket ∘ grip in plain-array column-vector math
    // (glam Mat3*Mat3 returns the transposed product — composition was
    // silently reversed).
    let m = mat_mul(&mat_mul(&m_bone, &m_local), &m_grip);
    let (rotation, scale_x, scale_y, tx, ty) = decompose_trs(&m);

    Ok(anim_character::WorldTransform {
        translation: glam::DVec2::new(tx, ty),
        rotation,
        scale: glam::DVec2::new(scale_x, scale_y),
        depth: bone_world.depth + socket.local.depth + grip.offset.depth,
    })
}

/// Resolve weapon attachment for a weapon track.
pub fn resolve_weapon_attachment(
    world: &WorldPose,
    _skeleton: &anim_character::Skeleton,
    track: &WeaponTrack,
    grip_definitions: &std::collections::BTreeMap<GripId, crate::types::GripDefinition>,
    sockets: &std::collections::BTreeMap<SocketId, Socket>,
) -> CombatResult<Option<anim_character::WorldTransform>> {
    match &track.state {
        AttachState::Attached(grip_id) => {
            let grip = grip_definitions
                .get(grip_id)
                .ok_or(crate::error::CombatError::GripNotFound(*grip_id))?;
            let socket = sockets.get(&grip.hand).ok_or({
                crate::error::CombatError::SocketNotFound {
                    grip: *grip_id,
                    socket: grip.hand,
                }
            })?;
            let transform = resolve_attachment(world, socket, grip)?;
            Ok(Some(transform))
        }
        AttachState::Blending { .. } => Err(crate::error::CombatError::Unsupported(
            "blended attachment requires an authored free pose".into(),
        )),
        AttachState::Detached { .. } => Ok(None),
    }
}

/// Blend from a captured free pose to an attached pose using the shortest arc.
pub fn blend_attachment(
    free: &anim_character::WorldTransform,
    attached: &anim_character::WorldTransform,
    progress: f64,
) -> CombatResult<anim_character::WorldTransform> {
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return Err(crate::error::CombatError::BlendWeightOutOfRange(progress));
    }
    for value in [
        free.translation.x,
        free.translation.y,
        free.rotation,
        free.scale.x,
        free.scale.y,
        free.depth,
        attached.translation.x,
        attached.translation.y,
        attached.rotation,
        attached.scale.x,
        attached.scale.y,
        attached.depth,
    ] {
        if !value.is_finite() {
            return Err(crate::error::CombatError::NonFinite {
                context: "attachment pose".into(),
                value,
            });
        }
    }
    if progress == 0.0 {
        return Ok(*free);
    }
    if progress == 1.0 {
        return Ok(*attached);
    }
    let start = free.rotation.rem_euclid(std::f64::consts::TAU);
    let end = attached.rotation.rem_euclid(std::f64::consts::TAU);
    let delta = (end - start + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    Ok(anim_character::WorldTransform {
        translation: free.translation * (1.0 - progress) + attached.translation * progress,
        rotation: free.rotation + delta * progress,
        scale: free.scale * (1.0 - progress) + attached.scale * progress,
        depth: free.depth * (1.0 - progress) + attached.depth * progress,
    })
}

/// Resolve a blend with the free pose captured by the caller at blend start.
/// Other attachment states retain the existing resolver's behavior.
pub fn resolve_weapon_attachment_with_free_pose(
    world: &WorldPose,
    skeleton: &anim_character::Skeleton,
    track: &WeaponTrack,
    grip_definitions: &std::collections::BTreeMap<GripId, crate::types::GripDefinition>,
    sockets: &std::collections::BTreeMap<SocketId, Socket>,
    free: &anim_character::WorldTransform,
) -> CombatResult<Option<anim_character::WorldTransform>> {
    if let AttachState::Blending { grip, progress } = &track.state {
        let definition = grip_definitions
            .get(grip)
            .ok_or(crate::error::CombatError::GripNotFound(*grip))?;
        let socket = sockets.get(&definition.hand).ok_or(
            crate::error::CombatError::SocketNotFound {
                grip: *grip,
                socket: definition.hand,
            },
        )?;
        let attached = resolve_attachment(world, socket, definition)?;
        let weight = progress.num() as f64 / progress.den() as f64;
        return blend_attachment(free, &attached, weight).map(Some);
    }
    resolve_weapon_attachment(world, skeleton, track, grip_definitions, sockets)
}

/// Transition a weapon track to a new attachment state.
pub fn transition_attachment(
    track: &mut WeaponTrack,
    new_state: AttachState,
) -> CombatResult<()> {
    track.state = new_state;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{GripId, SocketId, WeaponAction, WeaponId};
    use anim_character::{pose::LocalTransform, SocketKind};
    use anim_core::Rational;

    #[test]
    fn blend_uses_free_pose_and_shortest_rotation() {
        let mut free = anim_character::WorldTransform::identity();
        free.translation = glam::DVec2::new(10.0, 4.0);
        free.rotation = 179_f64.to_radians();
        let mut attached = anim_character::WorldTransform::identity();
        attached.translation = glam::DVec2::new(14.0, 8.0);
        attached.rotation = (-179_f64).to_radians();
        let middle = blend_attachment(&free, &attached, 0.5).unwrap();
        assert_eq!(middle.translation, glam::DVec2::new(12.0, 6.0));
        assert!((middle.rotation - std::f64::consts::PI).abs() < 1e-10);
        assert!(blend_attachment(&free, &attached, 1.1).is_err());
    }

    #[test]
    fn resolve_attachment_returns_transform() {
        let socket_id = SocketId::from_u128(42);
        let grip = crate::types::GripDefinition::new(
            GripId::from_u128(1),
            WeaponId::from_u128(1),
            socket_id,
            socket_id,
            LocalTransform::identity(),
            Rational::zero(),
        );

        let mut world_pose = WorldPose::new();
        world_pose
            .set(crate::BoneId::from_u128(1), anim_character::WorldTransform::identity());
        let sock = Socket {
            id: socket_id,
            bone: crate::BoneId::from_u128(1),
            local: LocalTransform::identity(),
            kind: SocketKind::Hand { is_left: true },
        };

        let result = resolve_attachment(&world_pose, &sock, &grip);
        assert!(result.is_ok());
        let transform = result.unwrap();
        assert!(transform.translation.x.is_finite());
        assert!(transform.translation.y.is_finite());
    }

    #[test]
    fn resolve_attachment_rejects_missing_socket() {
        let world_pose = WorldPose::new();
        let grip = crate::types::GripDefinition::new(
            GripId::from_u128(1),
            WeaponId::from_u128(1),
            SocketId::from_u128(42),
            SocketId::from_u128(99),
            LocalTransform::identity(),
            Rational::zero(),
        );
        let sock = Socket {
            id: SocketId::from_u128(42),
            bone: crate::BoneId::from_u128(1),
            local: LocalTransform::identity(),
            kind: SocketKind::Hand { is_left: true },
        };

        let result = resolve_attachment(&world_pose, &sock, &grip);
        assert!(result.is_err());
    }

    #[test]
    fn transition_attachment_works() {
        let mut track = WeaponTrack::new(WeaponId::from_u128(1), WeaponAction::Idle);
        let new_state = AttachState::Attached(GripId::from_u128(1));
        assert!(transition_attachment(&mut track, new_state).is_ok());
        assert!(matches!(track.state, AttachState::Attached(_)));
    }
}
