//! anim_combat — Combat and Weapon Handling (spec §27, WP13).
//!
//! The runtime combat subsystem that implements deterministic weapon attachment,
//! grips, action state machines, two-character and multi-character combat
//! coordination, contact markers, root alignment, reactions, recovery, manual
//! overrides and anti-interpenetration diagnostics. Makes product Tests C and
//! D executable while keeping weapons, hands, body poses, trails, effects and
//! audio on shared event-driven contracts.
//!
//! Depends on anim_core, anim_character (WP12), anim_project, anim_commands
//! and anim_scene. Produces data consumed by VFX, audio and render.
//! Must not invoke consumer crates directly or use physical simulation.

#![deny(clippy::all)]
#![allow(clippy::multiple_crate_versions)]
#![allow(clippy::indexing_slicing)]

pub mod combat;
pub mod error;
pub mod types;
pub mod weapon;
pub mod wire;

pub use combat::manual_override::{apply_manual_override, is_auto_resolve_enabled};
pub use combat::{
    build_frame_events, propose_root_alignment, resolve_attachment_sequence, step_combat,
};
pub use error::{CombatError, CombatResult};
pub use types::{
    ActionId, ActionRecord, ArcId, AttackerPoint, CombatSequence, CombatSequenceId,
    ContactMarker, ContactMarkerId, GripId, ParticipantId, PoseId, ReactionEvent,
    ReactionKind, ReactionState, RootCorrectionProposal, TargetPoint, TimingLink,
    TrailDrawPacket as TrailDrawPacket_, TrailPoint as TrailPoint_,
    TrailSpec as TrailSpec_, TrajectoryId, Weapon as Weapon_,
    WeaponAction as WeaponAction_, WeaponAnchor as WeaponAnchor_, WeaponId as WeaponId_,
    WeaponTrack as WeaponTrack_,
};
pub use weapon::{
    resolve_attachment, step_weapon_state, step_weapon_state_recorded, AttachState,
    Capsule2, GripDefinition, TrailDrawPacket, TrailPoint, TrailSpec, Weapon, WeaponAction,
    WeaponAnchor, WeaponStepState, WeaponTrack,
};
pub use wire::{load as load_combat, LoadedCombat};

/// Re-export commonly used types from anim_character.
pub use anim_character::{
    BoneId, ContactLock, LocalTransform, Pose, RigDefinitionId, RootTransform, SocketId,
    WorldPose, WorldTransform,
};

/// Re-export commonly used types from anim_core.
pub use anim_core::{FramePos, Rational};

/// Anti-penetration tolerance in world units.
pub const ANTI_PENETRATION_TOLERANCE: f64 = 0.01;

/// Default weapon trail width.
pub const DEFAULT_TRAIL_WIDTH: f64 = 0.05;

/// Default weapon trail fade duration.
pub const DEFAULT_TRAIL_FADE: f64 = 0.3;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::WeaponId;

    #[test]
    fn weapon_id_default() {
        let id = WeaponId::default();
        assert_eq!(id, WeaponId::from_u128(0));
    }

    #[test]
    fn attach_state_default_is_detached() {
        let state = AttachState::default();
        assert!(matches!(state, AttachState::Detached { .. }));
    }

    #[test]
    fn weapon_action_default_is_idle() {
        let action = WeaponAction::default();
        assert!(matches!(action, WeaponAction::Idle));
    }

    #[test]
    fn reaction_state_default_is_none() {
        let state = ReactionState::default();
        assert!(matches!(state, ReactionState::None));
    }

    #[test]
    fn combat_sequence_new() {
        let id = CombatSequenceId::from_u128(1);
        let seq = CombatSequence::new(id);
        assert_eq!(seq.id, id);
        assert!(seq.participants.is_empty());
        assert!(seq.actions.is_empty());
        assert!(seq.contacts.is_empty());
        assert!(seq.timing_links.is_empty());
        assert!(!seq.auto_resolve);
    }

    #[test]
    fn typed_id_from_u128() {
        let wid = WeaponId::from_u128(42);
        let _gid = GripId::from_u128(7);
        let cid = ContactMarkerId::from_u128(99);
        let _aid = ActionId::from_u128(5);
        assert_ne!(wid, WeaponId::from_u128(7));
        assert_ne!(cid, ContactMarkerId::from_u128(5));
    }

    #[test]
    fn capsule_length() {
        let cap =
            Capsule2::new(glam::DVec2::new(0.0, 0.0), glam::DVec2::new(3.0, 4.0), 0.5);
        assert!((cap.length() - 5.0).abs() < 1e-10);
    }

    #[test]
    fn trail_spec_default() {
        let spec = TrailSpec::default();
        assert!(spec.enabled);
        assert!((spec.width - 0.05).abs() < 1e-10);
        assert!((spec.fade - 0.3).abs() < 1e-10);
        assert_eq!(spec.max_points, 16);
    }
}
