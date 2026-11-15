//! Action mechanics errors (spec §42).
//!
//! Every failure that can be detected BEFORE a document mutation has its
//! own variant: the baker never leaves a half-written document behind.

use thiserror::Error;

/// The result type of action-mechanics operations.
pub type ActionResult<T> = Result<T, ActionError>;

/// The action mechanics error set.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ActionError {
    /// The template id is unknown to the library.
    #[error("unknown mechanic template: {0}")]
    UnknownTemplate(String),

    /// The template revision is unknown to the library.
    #[error("unknown mechanic template revision: {template} revision {revision}")]
    UnknownRevision {
        /// The template id.
        template: String,
        /// The requested revision.
        revision: u32,
    },

    /// The template content hash does not match the pinned hash.
    #[error("mechanic template hash mismatch: expected {expected}, found {found}")]
    HashMismatch {
        /// The pinned hash.
        expected: String,
        /// The computed hash.
        found: String,
    },

    /// The template schema version is not supported.
    #[error("unsupported mechanic schema version: {found} (supported {supported})")]
    UnsupportedSchema {
        /// The version found.
        found: u32,
        /// The version supported.
        supported: u32,
    },

    /// The template itself is malformed.
    #[error("invalid mechanic template: {0}")]
    InvalidTemplate(String),

    /// A required bone is missing from the character.
    #[error("missing bone requirement: {0}")]
    MissingBone(String),

    /// A required clip is missing from the project.
    #[error("missing clip requirement: {0}")]
    MissingClip(String),

    /// The clip is shorter than the requested phase — never extrapolate.
    #[error(
        "clip '{clip}' is too short: {available} frames available, {requested} requested"
    )]
    InsufficientClipFrames {
        /// The clip name.
        clip: String,
        /// The frames the clip can supply.
        available: i64,
        /// The frames the phase needs.
        requested: i64,
    },

    /// Provenance serialization failed (ADR-0022 T2.a). Previously
    /// `to_vec(..).unwrap_or_default()` hashed EMPTY bytes instead —
    /// distinct broken bakes then shared one digest and stale-bake
    /// invalidation silently died. A digest over unserializable data is
    /// not a digest; the bake/record path fails loudly.
    #[error("provenance serialization failed: {0}")]
    SerializationFailed(String),

    /// A parameter value is invalid for its spec.
    #[error("invalid parameter '{param}': {reason}")]
    InvalidParam {
        /// The parameter name.
        param: String,
        /// The reason.
        reason: String,
    },

    /// The phase ratios do not sum exactly to the total.
    #[error("phase ratios sum to {sum}, expected exactly 1")]
    PhaseRatioMismatch {
        /// The summed ratio.
        sum: String,
    },

    /// A correction request exceeds the configured cap and was clamped.
    #[error("correction cap exceeded: requested {requested}, cap {cap}")]
    CorrectionCapExceeded {
        /// The requested magnitude.
        requested: f64,
        /// The effective cap.
        cap: f64,
    },

    /// A merge conflict needs an explicit resolution command.
    #[error("merge conflict on {property} at {time}")]
    MergeConflict {
        /// The property.
        property: String,
        /// The time.
        time: String,
    },

    /// The instance does not exist in the document.
    #[error("mechanic instance not found: {0}")]
    InstanceNotFound(String),

    /// The instance has no recorded base bake.
    #[error("mechanic instance {0} has no recorded bake to merge against")]
    NoBaseBake(String),

    /// The action has no animator-reviewed keys.
    #[error("action {0} has no animator-reviewed keys (under_authored)")]
    UnderAuthored(String),
}
