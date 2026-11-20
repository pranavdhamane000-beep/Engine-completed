//! Face solver error types (spec §41 Error handling).
//!
//! Hard structural failures (missing rig, invalid channel index,
//! non-canonical row order) abort the load. Recoverable failures clamp and
//! report so a single bad weight never corrupts the whole face.

use anim_project::schema::dialogue::VisemeId;
use anim_project::schema::expression_library::ExpressionPresetId;
use anim_project::schema::face_override::{FaceKey, OverrideId};
use anim_project::schema::face_rig::FaceChannelId;
use thiserror::Error;

/// Result type for face operations.
pub type FaceResult<T> = Result<T, FaceError>;

/// Face error categories (spec §41 Error handling).
#[derive(Debug, Error, Clone, PartialEq)]
pub enum FaceError {
    /// The face rig is missing.
    #[error("face rig is missing")]
    MissingRig,

    /// A channel index is outside the rig's dense channel list.
    #[error("invalid face channel index {channel:?} (rig has {count} channels)")]
    InvalidChannelIndex { channel: FaceChannelId, count: usize },

    /// The rig's rows are not in canonical order.
    #[error("face rig row {index} is not in canonical order")]
    NonCanonicalOrder { index: usize },

    /// The rig schema version is not supported.
    #[error("unsupported face rig version {found} (supported {supported})")]
    UnsupportedVersion { found: u32, supported: u32 },

    /// An expression weight was out of range and got clamped.
    #[error("expression weight {value} on channel {channel:?} was clamped")]
    ClampedWeight { channel: FaceChannelId, value: f64 },

    /// Asymmetry exceeded the preset cap.
    #[error("asymmetry {amount} on channel {channel:?} exceeds cap {cap}")]
    AsymmetryBeyondCap { channel: FaceChannelId, amount: f64, cap: f64 },

    /// A referenced expression preset does not exist.
    #[error("expression preset not found: {0:?}")]
    MissingPreset(ExpressionPresetId),

    /// A viseme id is outside the canonical viseme set.
    #[error("unknown viseme {0:?}")]
    UnknownViseme(VisemeId),

    /// A face cel key is missing from the library.
    #[error("missing face cel key {key:?}")]
    MissingCelKey { key: FaceKey },

    /// Two overrides matched with the same priority.
    #[error("ambiguous face cel override {id:?}")]
    AmbiguousOverride { id: OverrideId },

    /// A checkpointed face stream refuses to seed this stage (#29-R2,
    /// spec §41:2470). Either the signature disagrees with its own key
    /// material (re-keyed or corrupted epoch) or the snapshot belongs to
    /// ANOTHER character. Either way the caller must replay forward from a
    /// position that verifies — the sentence's mandated response — rather
    /// than resume a stream whose draws no longer describe the blink
    /// sequence about to continue from it.
    #[error("blink stream mismatch on checkpoint restore: {reason}")]
    StreamMismatch { reason: &'static str },

    /// The face state contains a non-finite value.
    #[error("non-finite face state in {context}")]
    NonFiniteState { context: String },

    /// A dialogue importer rejected its input.
    #[error("dialogue import failed: {detail}")]
    Import { detail: String },
}

impl FaceError {
    /// Build a non-finite-state error.
    pub fn non_finite(context: &str) -> Self {
        FaceError::NonFiniteState { context: context.to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_render_readable_messages() {
        assert!(FaceError::MissingRig.to_string().contains("rig"));
        assert!(FaceError::MissingCelKey { key: FaceKey::simple(0, 0, 0) }
            .to_string()
            .contains("missing"));
    }
}
