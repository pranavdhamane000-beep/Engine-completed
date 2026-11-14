//! Camera error types (spec §27).
//!
//! Hard load errors abort project load with exact IDs.
//! Recoverable runtime errors return diagnostics for structured handling.

use anim_core::FramePos;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Result type for camera operations.
pub type CameraResult<T> = Result<T, CameraError>;

/// Camera error categories (spec §27 Error handling).
#[derive(Debug, Error, Clone, PartialEq, Serialize, Deserialize)]
pub enum CameraError {
    /// Camera ID not found in shot board or component registry.
    #[error("camera not found: {0}")]
    CameraNotFound(CameraId),

    /// Shot ID not found in shot board.
    #[error("shot not found: {0}")]
    ShotNotFound(ShotId),

    /// Shot conflict (overlapping segments with different cameras).
    #[error("shot conflict: {0}")]
    ShotConflict(String),

    /// Inverted near/far plane.
    #[error("invalid near/far: near {near} >= far {far}")]
    InvalidNearFar { near: f64, far: f64 },

    /// Invalid projection mode.
    #[error("invalid projection mode: {0}")]
    InvalidProjectionMode(String),

    /// Non-finite authored matrix or parameter.
    #[error("non-finite camera parameter in {context}: {value}")]
    NonFiniteParameter { context: String, value: f64 },

    /// Invalid FOV vertical (must be in (1°, 140°)).
    #[error("invalid FOV vertical: {0} deg (must be in (1, 140))")]
    InvalidFov(f64),

    /// Invalid orthographic size (must be > 0).
    #[error("invalid orthographic size: {0} (must be > 0)")]
    InvalidOrthoSize(f64),

    /// Shot transition camera missing.
    #[error("transition camera missing for shot {shot}: {reason}")]
    TransitionCameraMissing { shot: ShotId, reason: String },

    /// Subject unresolved during follow/framing evaluation.
    #[error("unresolved subject for camera {camera}: {reason}")]
    UnresolvedSubject { camera: CameraId, reason: String },

    /// Framing solver could not find a feasible pose.
    #[error("unsolved framing for camera {camera}: {residual}")]
    UnsolvedFraming { camera: CameraId, residual: f64 },

    /// Degenerate spline segment.
    #[error("degenerate spline segment in rail {rail}: {reason}")]
    DegenerateSpline { rail: PathId, reason: String },

    /// Invalid track (empty, out of order, duplicate key).
    #[error("invalid camera track: {0}")]
    InvalidTrack(String),

    /// Schema migration failure.
    #[error("schema migration failed: {0}")]
    MigrationFailed(String),

    /// Non-finite evaluated camera — aborts export.
    #[error("non-finite evaluated camera {camera} at frame {frame:?}")]
    NonFiniteEvaluatedCamera { camera: CameraId, frame: FramePos },

    /// Look-at degenerate (camera position equals target).
    #[error("degenerate look-at for camera {camera}")]
    DegenerateLookAt { camera: CameraId },

    /// Feature documented in the API surface but not implemented in this
    /// build (ADR-0022): the honest alternative to `todo!()`, which would
    /// abort the CALLER'S process from inside a library.
    #[error("unsupported: {0}")]
    Unsupported(String),
}

/// Camera identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
)]
pub struct CameraId(pub u64);

impl CameraId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }

    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for CameraId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Shot identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct ShotId(pub u64);

impl ShotId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }

    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for ShotId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Path identifier (for rail/spline paths).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct PathId(pub u64);

impl PathId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }

    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for PathId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_id_default() {
        let id = CameraId::default();
        assert_eq!(id, CameraId::from_u64(0));
    }

    #[test]
    fn shot_id_default() {
        let id = ShotId::default();
        assert_eq!(id, ShotId::from_u64(0));
    }

    #[test]
    fn path_id_default() {
        let id = PathId::default();
        assert_eq!(id, PathId::from_u64(0));
    }

    #[test]
    fn error_messages_are_descriptive() {
        let e = CameraError::InvalidNearFar { near: 10.0, far: 1.0 };
        assert!(e.to_string().contains("10"));
        assert!(e.to_string().contains("1"));

        let e = CameraError::InvalidFov(200.0);
        assert!(e.to_string().contains("200"));

        let e =
            CameraError::UnsolvedFraming { camera: CameraId::from_u64(1), residual: 0.5 };
        assert!(e.to_string().contains("1"));
        assert!(e.to_string().contains("0.5"));
    }
}
