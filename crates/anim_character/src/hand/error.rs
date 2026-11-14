//! Hand solver error types (spec §40 Error handling).
//!
//! Hard structural failures abort load with exact IDs. Recoverable
//! per-digit failures fall back to the authored curl with diagnostics — one
//! digit must not corrupt the entire hand.

use crate::BoneId;
use thiserror::Error;

/// Result type for hand operations.
pub type HandResult<T> = Result<T, HandError>;

/// Hand error categories (spec §40 Error handling).
#[derive(Debug, Error, Clone, PartialEq)]
pub enum HandError {
    /// The hand chain references a bone that does not exist in the rig.
    #[error("hand chain references missing bone {bone}")]
    MissingBone { bone: BoneId },

    /// The hand chain has too few bones to describe a full digit set.
    #[error("hand chain for {hand} has {count} bones, expected at least 19")]
    IncompleteChain { hand: u8, count: usize },

    /// A link length is degenerate (zero or negative).
    #[error("degenerate link length {length} on digit {digit} joint {joint}")]
    DegenerateLink { digit: u8, joint: u8, length: f64 },

    /// The finger target is outside the reachable workspace.
    #[error("target for digit {digit} is unreachable at distance {distance}")]
    UnreachableTarget { digit: u8, distance: f64 },

    /// The joint limit data is invalid (min >= max).
    #[error("invalid joint limit for digit {digit} joint {joint}")]
    InvalidLimit { digit: u8, joint: u8 },

    /// A hand pose id could not be resolved in the library.
    #[error("hand pose not found: {0}")]
    PoseNotFound(u64),

    /// A grip preset id could not be resolved.
    #[error("grip preset not found: {0}")]
    GripNotFound(u64),

    /// The object envelope does not match the requested fit shape.
    #[error("object envelope shape mismatch: expected {expected}, got {actual}")]
    EnvelopeShapeMismatch { expected: u8, actual: u8 },

    /// The grip requires a reach the hand cannot achieve.
    #[error("grip {grip} requires a reach of {distance}, beyond the hand's limit")]
    GripOutOfReach { grip: u64, distance: f64 },

    /// The secondary hand cannot occupy a free interval on the handle.
    #[error("secondary hand conflict on grip {grip}: no free interval remains")]
    SecondaryConflict { grip: u64 },

    /// A cel override is required by strict export but is missing.
    #[error("missing cel override for range {start}..{end}")]
    MissingCelOverride { start: i64, end: i64 },

    /// A hand pose was authored with an unsupported version.
    #[error("unsupported hand pose version: {0}")]
    UnsupportedPoseVersion(u32),

    /// Hand state contains a non-finite value.
    #[error("non-finite hand state in {context}: {value}")]
    NonFiniteState { context: String, value: f64 },
}
