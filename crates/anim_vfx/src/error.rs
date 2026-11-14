//! VFX error types (spec §27).
//!
//! Hard structural failures abort project load with exact IDs.
//! Recoverable VFX failures return diagnostics for structured handling.

use thiserror::Error;

/// Result type for VFX operations.
pub type VfxResult<T> = Result<T, VfxError>;

/// VFX error categories (spec §27 Error handling).
#[derive(Debug, Error)]
pub enum VfxError {
    /// Preset not found in registry.
    #[error("vfx preset not found: {0}")]
    PresetNotFound(String),

    /// Invalid particle emission rate.
    #[error("invalid emission rate: {0} (must be > 0)")]
    InvalidEmissionRate(f64),

    /// Invalid spring stiffness.
    #[error("invalid spring stiffness: {0} (must be in (0, 1])")]
    InvalidStiffness(f64),

    /// Invalid damping value.
    #[error("invalid damping: {0} (must be in [0, 1])")]
    InvalidDamping(f64),

    /// Invalid post effect order.
    #[error("invalid post effect order: {0}")]
    InvalidPostEffectOrder(String),

    /// Invalid draw packet (empty or malformed).
    #[error("invalid draw packet: {0}")]
    InvalidDrawPacket(String),

    /// Schema migration failure.
    #[error("schema migration failed: {0}")]
    MigrationFailed(String),

    /// Invalid preset parameters.
    #[error("invalid preset parameters for {preset}: {reason}")]
    InvalidPresetParams { preset: String, reason: String },

    /// Unknown preset/shader registry version (spec §29: "Unknown
    /// shader/preset version aborts load/export").
    #[error("unknown preset version: found {found}, supported {supported}")]
    UnknownPresetVersion { found: u32, supported: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_messages_are_descriptive() {
        let e = VfxError::PresetNotFound("sword_trail".into());
        assert!(e.to_string().contains("sword_trail"));

        let e = VfxError::InvalidStiffness(1.5);
        assert!(e.to_string().contains("1.5"));
    }
}
