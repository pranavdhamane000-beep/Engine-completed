//! Saved camera tracks for camera-role scene nodes.

use crate::{Easing, ProjectError, ProjectResult};
use anim_core::{FramePos, Rational};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectionMode {
    Perspective,
    Orthographic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraKey {
    pub at: FramePos,
    pub position: [f32; 3],
    /// Unit quaternion in x, y, z, w order. Identity looks down world +Z.
    pub rotation: [f32; 4],
    pub roll: f32,
    pub fov_vertical: Rational,
    pub easing: Easing,
}

/// A hold-ended track. A single key defines a stationary camera.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoredCamera {
    pub projection: ProjectionMode,
    pub ortho_height: Rational,
    pub near: f32,
    pub far: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub close_up: bool,
    pub keys: Vec<CameraKey>,
}

impl AuthoredCamera {
    pub fn validate(&self) -> ProjectResult<()> {
        let invalid =
            |message: &str| ProjectError::Validation(format!("authored camera: {message}"));
        if !self.near.is_finite()
            || !self.far.is_finite()
            || self.near <= 0.0
            || self.far <= self.near
        {
            return Err(invalid("expected 0 < near < far"));
        }
        if self.ortho_height <= Rational::zero() {
            return Err(invalid("orthographic height must be positive"));
        }
        if self.keys.is_empty() || self.keys.windows(2).any(|keys| keys[0].at >= keys[1].at)
        {
            return Err(invalid("expected nonempty, strictly increasing camera keys"));
        }
        for key in &self.keys {
            let norm =
                key.rotation.iter().map(|component| component * component).sum::<f32>();
            if !key.position.iter().all(|value| value.is_finite())
                || !norm.is_finite()
                || (norm - 1.0).abs() > 1e-4
                || !key.roll.is_finite()
                || !(1.0 < key.fov_vertical.to_f64() && key.fov_vertical.to_f64() < 140.0)
            {
                return Err(invalid("invalid key pose or vertical field of view"));
            }
        }
        Ok(())
    }
}
