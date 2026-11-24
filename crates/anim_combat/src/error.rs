//! Combat and weapon error types (spec §27).
//!
//! Hard structural failures abort project load with exact IDs.
//! Recoverable combat failures return diagnostics for structured handling.

use crate::types::{
    ActionId, BoneId, ContactMarkerId, GripId, ParticipantId, SocketId, WeaponId,
};
use anim_core::FramePos;
use thiserror::Error;

/// Result type for combat operations.
pub type CombatResult<T> = Result<T, CombatError>;

/// Combat error categories (spec §27 Error handling).
#[derive(Debug, Error)]
pub enum CombatError {
    /// Socket ID referenced by a grip anchor does not exist.
    #[error("socket not found for grip {grip}: {socket}")]
    SocketNotFound { grip: GripId, socket: SocketId },

    /// Bone ID referenced by a reaction target does not exist.
    #[error("bone not found for reaction {reaction}: {bone}")]
    BoneNotFound { reaction: ActionId, bone: BoneId },

    /// Weapon ID not found in combat sequence.
    #[error("weapon not found: {0}")]
    WeaponNotFound(WeaponId),

    /// Grip ID not found in combat sequence.
    #[error("grip not found: {0}")]
    GripNotFound(GripId),

    /// Contact marker ID not found.
    #[error("contact marker not found: {0}")]
    ContactMarkerNotFound(ContactMarkerId),

    /// Action ID not found.
    #[error("action not found: {0}")]
    ActionNotFound(ActionId),

    /// Participant ID not found.
    #[error("participant not found: {0}")]
    ParticipantNotFound(ParticipantId),

    /// Throw action without a trajectory is invalid.
    #[error("throw action {action} has no trajectory: weapon would vanish")]
    ThrowWithoutTrajectory { action: ActionId },

    /// Timing link cycle detected.
    #[error("timing link cycle involving action {0}")]
    TimingLinkCycle(ActionId),

    /// Multiple timing links point to the same action with conflicting offsets.
    #[error("conflicting effective start for action {action}: existing {existing:?}, incoming {incoming:?}")]
    ConflictingEffectiveStart { action: ActionId, existing: FramePos, incoming: FramePos },

    /// Missing contact participants produce no VFX/audio event.
    #[error("contact marker {contact} has missing participant: {participant}")]
    ContactParticipantMissing { contact: ContactMarkerId, participant: ParticipantId },

    /// Invalid weapon attachment state transition.
    #[error("invalid attachment transition for weapon {weapon}: {from} -> {to}")]
    InvalidAttachmentTransition { weapon: WeaponId, from: String, to: String },

    /// Root correction not accepted; automatic alignment disabled by default.
    #[error("root correction for contact {contact} not accepted by animator")]
    RootCorrectionNotAccepted { contact: ContactMarkerId },

    /// Invalid weapon action transition.
    #[error("invalid weapon action transition for weapon {weapon}: {from} -> {to}")]
    InvalidWeaponActionTransition { weapon: WeaponId, from: String, to: String },

    /// Non-finite value detected in weapon transform.
    #[error("non-finite value in {context}: {value}")]
    NonFinite { context: String, value: f64 },

    /// Invalid combat sequence structure.
    #[error("invalid combat sequence: {0}")]
    InvalidCombatSequence(String),

    /// Schema migration failure.
    #[error("schema migration failed: {0}")]
    MigrationFailed(String),

    /// Anti-penetration violation beyond tolerance.
    #[error(
        "anti-penetration violation between {attacker} and {target}: depth {depth:.6}"
    )]
    AntiPenetrationViolation { attacker: WeaponId, target: BoneId, depth: f64 },

    /// Blend weight out of range [0, 1].
    #[error("blend weight out of range [0, 1]: {0}")]
    BlendWeightOutOfRange(f64),

    /// Invalid grip configuration.
    #[error("invalid grip {grip}: {reason}")]
    InvalidGrip { grip: GripId, reason: String },

    /// A documented entry point whose real inputs are not available in
    /// this build. The honest alternative to returning a fabricated
    /// `Ok` value that ignores its arguments (ADR-0022 T2.e). The
    /// message names exactly what the operation would need.
    #[error("unsupported: {0}")]
    Unsupported(String),
}
