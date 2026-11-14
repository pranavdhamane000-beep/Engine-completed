//! Smear frames (spec §29 Stylized smear).
//!
//! A smear is a motion-blurred afterimage for fast motion. The stretch comes
//! from the driver velocity magnitude, clamped to a maximum aspect, and the
//! orientation blends toward the current velocity with a fixed easing.

use anim_core::FramePos;
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

/// The maximum smear aspect ratio (the stretch is clamped).
pub const MAX_SMEAR_ASPECT: f64 = 6.0;

/// The fixed blend easing toward the velocity direction.
pub const SMEAR_ORIENTATION_BLEND: f64 = 0.5;

/// A smear frame — a motion-blurred afterimage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Smear {
    pub position: DVec2,
    pub direction: DVec2,
    pub length: f64,
    pub opacity: f64,
    pub frame: FramePos,
}

impl Smear {
    pub fn new(
        position: DVec2,
        direction: DVec2,
        length: f64,
        opacity: f64,
        frame: FramePos,
    ) -> Self {
        Self { position, direction, length, opacity, frame }
    }

    /// Build the smear of a moving subject.
    ///
    /// The stretch is the velocity magnitude scaled by `stretch_per_unit`
    /// and clamped to the maximum aspect; the orientation blends toward the
    /// velocity direction with the fixed easing.
    pub fn from_velocity(
        position: DVec2,
        velocity: DVec2,
        base_size: f64,
        stretch_per_unit: f64,
        opacity: f64,
        frame: FramePos,
    ) -> Self {
        let speed = velocity.length();
        let stretch = (speed * stretch_per_unit).clamp(0.0, MAX_SMEAR_ASPECT);
        let length = base_size * (1.0 + stretch);

        // Blend the authored direction toward the velocity direction.
        let target = if speed > f64::EPSILON { velocity / speed } else { DVec2::X };
        let authored = if velocity.length_squared() > f64::EPSILON {
            velocity.normalize()
        } else {
            DVec2::X
        };
        let direction = authored.lerp(target, SMEAR_ORIENTATION_BLEND).normalize_or_zero();

        Self { position, direction, length, opacity: opacity.clamp(0.0, 1.0), frame }
    }
}

/// The 3D variant of the smear, used by the renderer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Smear3 {
    pub position: DVec3,
    pub direction: DVec3,
    pub length: f64,
    pub opacity: f64,
}

impl Smear3 {
    /// Build the 3D smear from a world velocity.
    pub fn from_velocity(
        position: DVec3,
        velocity: DVec3,
        base_size: f64,
        stretch_per_unit: f64,
        opacity: f64,
    ) -> Self {
        let speed = velocity.length();
        let stretch = (speed * stretch_per_unit).clamp(0.0, MAX_SMEAR_ASPECT);
        let direction = if speed > f64::EPSILON { velocity / speed } else { DVec3::X };
        Self {
            position,
            direction,
            length: base_size * (1.0 + stretch),
            opacity: opacity.clamp(0.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stretch_is_clamped_to_the_maximum_aspect() {
        let smear = Smear::from_velocity(
            DVec2::ZERO,
            DVec2::new(1000.0, 0.0),
            1.0,
            1.0,
            1.0,
            FramePos::from_f64(0.0),
        );
        assert!((smear.length - (1.0 + MAX_SMEAR_ASPECT)).abs() < 1e-9);
    }

    #[test]
    fn a_stationary_subject_has_no_stretch() {
        let smear = Smear::from_velocity(
            DVec2::ZERO,
            DVec2::ZERO,
            2.0,
            1.0,
            1.0,
            FramePos::from_f64(0.0),
        );
        assert!((smear.length - 2.0).abs() < 1e-9);
    }

    #[test]
    fn the_opacity_is_clamped() {
        let smear = Smear::from_velocity(
            DVec2::ZERO,
            DVec2::X,
            1.0,
            1.0,
            5.0,
            FramePos::from_f64(0.0),
        );
        assert!((smear.opacity - 1.0).abs() < 1e-9);
    }
}
