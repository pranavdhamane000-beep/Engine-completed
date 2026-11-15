//! Camera projection and view matrices (spec §27 Algorithms).
//!
//! Perspective FOV validated in (1°, 140°). Orthographic size must be
//! positive. near < far is required. Aspect comes from output
//! configuration.

use crate::error::{CameraError, CameraResult};
use crate::params::{CameraParams, ProjectionMode};
use crate::CameraPose;
use anim_core::Rational;
use glam::{Mat4, Vec3};

/// Build a view matrix from a camera pose.
/// Camera looks along +z (right-handed 2.5D convention).
pub fn view_matrix(pose: &CameraPose) -> Mat4 {
    let inv_view = Mat4::from_translation(Vec3::new(
        pose.position.x,
        pose.position.y,
        pose.position.z,
    )) * Mat4::from_quat(pose.rotation)
        * Mat4::from_rotation_z(pose.roll as f32);
    inv_view.inverse()
}

/// Build a projection matrix from camera params and aspect.
pub fn projection_matrix(params: &CameraParams, aspect: Rational) -> CameraResult<Mat4> {
    params.validate()?;
    let aspect_f = aspect.to_f64();
    if aspect_f <= 0.0 || !aspect_f.is_finite() {
        return Err(CameraError::NonFiniteParameter {
            context: "aspect".into(),
            value: aspect_f,
        });
    }
    match params.projection {
        ProjectionMode::Perspective => {
            // fov_vertical is a DEGREES-domain quantity (params.rs
            // validates it via to_radians against 1..140); the pre-fix
            // line passed the raw degrees into perspective_rh, which
            // expects RADIANS, so every authored FOV was read as a
            // ~57x larger angle (ADR-0022 T2.d item 16).
            let fov_rad = params.fov_vertical.to_f64().to_radians() as f32;
            let near = params.near as f32;
            let far = params.far as f32;
            Ok(Mat4::perspective_rh(fov_rad, aspect_f as f32, near, far))
        }
        ProjectionMode::Orthographic => {
            let half_h = params.ortho_size.to_f64() * 0.5;
            let half_w = half_h * aspect_f;
            let near = params.near as f32;
            let far = params.far as f32;
            Ok(Mat4::orthographic_rh(
                -half_w as f32,
                half_w as f32,
                -half_h as f32,
                half_h as f32,
                near,
                far,
            ))
        }
    }
}

/// Combined view-projection matrix.
pub fn view_projection_matrix(
    pose: &CameraPose,
    params: &CameraParams,
    aspect: Rational,
) -> CameraResult<Mat4> {
    let view = view_matrix(pose);
    let proj = projection_matrix(params, aspect)?;
    Ok(proj * view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::CameraParams;

    #[test]
    fn perspective_projection_valid() {
        let params = CameraParams::default();
        let aspect = Rational::new(16, 9).unwrap();
        let proj = projection_matrix(&params, aspect).unwrap();
        assert!(proj.x_axis.x.is_finite());
        assert!(proj.y_axis.y.is_finite());
    }

    #[test]
    fn orthographic_projection_valid() {
        let params =
            CameraParams { projection: ProjectionMode::Orthographic, ..Default::default() };
        let aspect = Rational::new(16, 9).unwrap();
        let proj = projection_matrix(&params, aspect).unwrap();
        assert!(proj.x_axis.x.is_finite());
    }

    #[test]
    fn invalid_near_far_rejected() {
        let params = CameraParams { near: 10.0, far: 1.0, ..Default::default() };
        let aspect = Rational::new(16, 9).unwrap();
        assert!(projection_matrix(&params, aspect).is_err());
    }

    #[test]
    fn invalid_fov_rejected() {
        let params = CameraParams {
            fov_vertical: Rational::new(200, 1).unwrap(),
            ..Default::default()
        };
        let aspect = Rational::new(16, 9).unwrap();
        assert!(projection_matrix(&params, aspect).is_err());
    }

    #[test]
    fn view_matrix_identity() {
        let pose = CameraPose::default();
        let vm = view_matrix(&pose);
        // Identity pose → inverse of identity = identity
        let diff = vm - Mat4::IDENTITY;
        let max_diff = diff
            .x_axis
            .x
            .abs()
            .max(diff.x_axis.y.abs())
            .max(diff.x_axis.z.abs())
            .max(diff.x_axis.w.abs())
            .max(diff.y_axis.x.abs())
            .max(diff.y_axis.y.abs())
            .max(diff.y_axis.z.abs())
            .max(diff.y_axis.w.abs())
            .max(diff.z_axis.x.abs())
            .max(diff.z_axis.y.abs())
            .max(diff.z_axis.z.abs())
            .max(diff.z_axis.w.abs())
            .max(diff.w_axis.x.abs())
            .max(diff.w_axis.y.abs())
            .max(diff.w_axis.z.abs())
            .max(diff.w_axis.w.abs());
        assert!(max_diff < 1e-5);
    }
}
