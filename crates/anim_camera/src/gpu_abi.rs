//! Camera pose, mix and GPU uniforms (spec §27).
//!
//! CameraPose is defined in component.rs and re-exported here.
//! CameraMix is used for transitions between cameras.
//! CameraUniforms is the POD struct uploaded to the render GPU.

use anim_core::Rational;
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

/// Camera mix for transitions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Pod, Zeroable)]
#[repr(C)]
pub struct CameraMix {
    pub blend_factor: f64,
    pub from_camera: u64,
    pub to_camera: u64,
    pub _pad0: f64,
}

impl Default for CameraMix {
    fn default() -> Self {
        Self { blend_factor: 0.0, from_camera: 0, to_camera: 0, _pad0: 0.0 }
    }
}

/// Camera uniforms uploaded to the render GPU.
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct CameraUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub previous_view_proj: [[f32; 4]; 4],
    pub camera_position: [f32; 3],
    pub camera_roll: f32,
    pub focus_distance: f32,
    pub aperture_f: f32,
    pub shutter_angle: f32,
    pub epoch: u32,
    pub cut_serial: u32,
    pub _pad0: f32,
    pub _pad1: f32,
}

impl Default for CameraUniforms {
    fn default() -> Self {
        Self {
            view_proj: glam::Mat4::IDENTITY.to_cols_array_2d(),
            previous_view_proj: glam::Mat4::IDENTITY.to_cols_array_2d(),
            camera_position: [0.0, 0.0, 0.0],
            camera_roll: 0.0,
            focus_distance: 10.0,
            aperture_f: 2.8,
            shutter_angle: std::f32::consts::PI,
            epoch: 0,
            cut_serial: 0,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }
}

impl CameraUniforms {
    pub fn from_pose_and_params(
        pose: &crate::component::CameraPose,
        params: &crate::params::CameraParams,
        aspect: Rational,
        epoch: u32,
        cut_serial: u32,
    ) -> crate::error::CameraResult<Self> {
        let view = crate::projection::view_matrix(pose);
        let proj = crate::projection::projection_matrix(params, aspect)?;
        let vp = proj * view;
        Ok(Self {
            view_proj: vp.to_cols_array_2d(),
            previous_view_proj: vp.to_cols_array_2d(),
            camera_position: [pose.position.x, pose.position.y, pose.position.z],
            camera_roll: pose.roll as f32,
            focus_distance: (params.focus_distance.num() as f64
                / params.focus_distance.den() as f64) as f32,
            aperture_f: params.aperture_f as f32,
            shutter_angle: (params.shutter_angle.num() as f64
                / params.shutter_angle.den() as f64) as f32,
            epoch,
            cut_serial,
            _pad0: 0.0,
            _pad1: 0.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_uniforms_default() {
        let u = CameraUniforms::default();
        assert!(u.view_proj[0][0].is_finite());
        assert!(u.camera_position[0].is_finite());
    }

    #[test]
    fn camera_uniforms_from_pose() {
        let pose = crate::component::CameraPose::default();
        let params = crate::params::CameraParams::default();
        let u = CameraUniforms::from_pose_and_params(
            &pose,
            &params,
            Rational::new(16, 9).unwrap(),
            0,
            0,
        )
        .unwrap();
        assert!(u.view_proj[0][0].is_finite());
        assert_eq!(u.epoch, 0);
        assert_eq!(u.cut_serial, 0);
    }
}
