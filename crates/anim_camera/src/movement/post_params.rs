//! Post-processing parameter layer (spec §32).
//!
//! Motion-blur shutter angle and depth-of-field parameters are computed
//! *after* pose resolution, from the final pose, the focus subject and the
//! event context. They are consumed by WP06's post chain.

use anim_core::camera_optics::{CameraFocus, CameraOptics};
use glam::DVec3;

impl super::MovementFrame {
    /// Publish only optics owned by enabled authored movement layers.
    pub fn camera_optics(&self, layers: super::LayerMask) -> Option<CameraOptics> {
        use super::LayerMask as L;
        let shutter = layers.intersects(L::LENS | L::POST_PARAMS | L::WHIP_PAN);
        let focus = layers.intersects(L::LENS | L::POST_PARAMS | L::RACK_FOCUS);
        (shutter || focus).then(|| CameraOptics {
            shutter_degrees: shutter.then_some(self.motion_blur_shutter_deg),
            focus: focus.then(|| CameraFocus {
                distance: self.dof_focal_distance,
                // Four pixels per aperture unit at the standard 35 mm lens.
                aperture_gain: 4.0 * self.dof_aperture * (self.focal_length / 35.0),
            }),
            motion_history_valid: !self.history_invalidated,
        })
    }
}

/// Depth-of-field parameters for the post chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DofParams {
    pub aperture: f64,
    pub focal_distance: f64,
    pub focal_length: f64,
}

/// Circle of confusion radius (world units) for a subject distance.
///
/// `CoC = |subject_distance - focus_distance| * aperture / focal_length`
pub fn circle_of_confusion(
    subject_distance: f64,
    focus_distance: f64,
    aperture: f64,
    focal_length: f64,
) -> f64 {
    if focal_length <= 0.0 {
        return 0.0;
    }
    (subject_distance - focus_distance).abs() * aperture / focal_length
}

/// Shutter angle for the motion-blur pass.
///
/// The shutter angle grows with the camera's angular speed so a fast whip
/// smears more, then is clamped to the physical maximum (360°).
pub fn motion_blur_shutter(
    base_shutter_deg: f64,
    camera_speed: f64,
    boost_per_speed: f64,
) -> f64 {
    let shutter = base_shutter_deg + camera_speed.abs() * boost_per_speed;
    shutter.clamp(0.0, 360.0)
}

/// Camera speed (world units per second) from a position delta and tick delta.
pub fn camera_speed(position: DVec3, previous: DVec3, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    (position - previous).length() / seconds
}

/// Resolve the depth-of-field parameters for a tick.
pub fn resolve_dof(
    _subject_distance: f64,
    focus_distance: f64,
    aperture: f64,
    focal_length: f64,
) -> DofParams {
    DofParams { aperture, focal_distance: focus_distance, focal_length }
}

/// Whether a circle of confusion is large enough to be worth blurring.
pub fn needs_dof(coc: f64, threshold: f64) -> bool {
    coc > threshold
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coc_grows_with_distance_gap() {
        let near = circle_of_confusion(10.0, 10.0, 2.8, 35.0);
        let far = circle_of_confusion(20.0, 10.0, 2.8, 35.0);
        assert!(near.abs() < 1e-12);
        assert!(far > near);
    }

    #[test]
    fn coc_is_zero_for_invalid_focal_length() {
        assert!(circle_of_confusion(10.0, 5.0, 2.8, 0.0).abs() < 1e-12);
    }

    #[test]
    fn shutter_grows_with_speed_and_is_clamped() {
        let slow = motion_blur_shutter(180.0, 0.5, 10.0);
        let fast = motion_blur_shutter(180.0, 5.0, 10.0);
        assert!(fast > slow);
        assert!(motion_blur_shutter(180.0, 1000.0, 10.0) <= 360.0);
        assert!((motion_blur_shutter(180.0, 0.0, 10.0) - 180.0).abs() < 1e-12);
    }

    #[test]
    fn camera_speed_is_distance_over_time() {
        let speed = camera_speed(DVec3::new(0.0, 0.0, 10.0), DVec3::ZERO, 2.0);
        assert!((speed - 5.0).abs() < 1e-12);
        assert!(camera_speed(DVec3::ZERO, DVec3::ZERO, 0.0).abs() < 1e-12);
    }

    #[test]
    fn dof_threshold_gates_blur() {
        assert!(needs_dof(0.5, 0.1));
        assert!(!needs_dof(0.05, 0.1));
    }
}
