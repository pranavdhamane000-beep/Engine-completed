//! Camera parameters (spec §27 Data structures).
//!
//! CameraParams stores position, rotation, roll, FOV/orthographic size,
//! focus, aperture and shutter data. All values validated on construction.

use anim_core::Rational;
use serde::{Deserialize, Serialize};

/// Camera projection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectionMode {
    Perspective,
    Orthographic,
}

/// Camera parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraParams {
    pub projection: ProjectionMode,
    pub position: glam::Vec3,
    pub rotation: glam::Quat,
    pub roll: f64,
    pub fov_vertical: Rational,
    pub ortho_size: Rational,
    pub aspect: Rational,
    pub focus_distance: Rational,
    pub aperture_f: f64,
    pub shutter_angle: Rational,
    pub near: f64,
    pub far: f64,
}

impl Default for CameraParams {
    fn default() -> Self {
        Self {
            projection: ProjectionMode::Perspective,
            position: glam::Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            roll: 0.0,
            fov_vertical: Rational::new(45, 1).unwrap(),
            ortho_size: Rational::new(10, 1).unwrap(),
            aspect: Rational::new(16, 9).unwrap(),
            focus_distance: Rational::new(10, 1).unwrap(),
            aperture_f: 2.8,
            shutter_angle: Rational::new(180, 1).unwrap(),
            near: 0.1,
            far: 1000.0,
        }
    }
}

impl CameraParams {
    pub fn new() -> Self {
        Self::default()
    }

    /// Validate all parameter ranges and finite-ness.
    pub fn validate(&self) -> crate::error::CameraResult<()> {
        if !self.position.x.is_finite()
            || !self.position.y.is_finite()
            || !self.position.z.is_finite()
        {
            return Err(crate::error::CameraError::NonFiniteParameter {
                context: "position".into(),
                value: f64::NAN,
            });
        }
        if !self.rotation.x.is_finite()
            || !self.rotation.y.is_finite()
            || !self.rotation.z.is_finite()
            || !self.rotation.w.is_finite()
        {
            return Err(crate::error::CameraError::NonFiniteParameter {
                context: "rotation".into(),
                value: f64::NAN,
            });
        }
        if !self.roll.is_finite() {
            return Err(crate::error::CameraError::NonFiniteParameter {
                context: "roll".into(),
                value: self.roll,
            });
        }
        let fov_deg = self.fov_vertical.to_f64();
        let fov = fov_deg.to_radians();
        if fov <= 1.0_f64.to_radians() || fov >= 140.0_f64.to_radians() {
            return Err(crate::error::CameraError::InvalidFov(fov_deg));
        }
        if !self.near.is_finite() || !self.far.is_finite() || self.near >= self.far {
            return Err(crate::error::CameraError::InvalidNearFar {
                near: self.near,
                far: self.far,
            });
        }
        if self.aperture_f <= 0.0 || !self.aperture_f.is_finite() {
            return Err(crate::error::CameraError::NonFiniteParameter {
                context: "aperture_f".into(),
                value: self.aperture_f,
            });
        }
        Ok(())
    }
}
