//! Whip pan motion layer (spec §27).
//!
//! Whip pan uses a versioned eased yaw trajectory, settle overshoot, and
//! derive shutter-angle increase from final angular velocity. A whip is
//! associated with a stable cut/segment boundary.

use serde::{Deserialize, Serialize};

/// Whip pan specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WhipPanSpec {
    pub arc: crate::Rational,
    pub duration: crate::Rational,
    pub shutter_angle_boost: f64,
}

impl Default for WhipPanSpec {
    fn default() -> Self {
        Self {
            arc: crate::Rational::new(90, 1).unwrap(),
            duration: crate::Rational::new(6, 1).unwrap(), // 6 frames at 24fps = 0.25s
            shutter_angle_boost: 0.5,
        }
    }
}

/// Evaluate whip pan at time `at` within the span.
/// Returns (yaw_angle, shutter_angle_multiplier).
pub fn whip_pan(
    spec: &WhipPanSpec,
    span_start: crate::FramePos,
    span_end: crate::FramePos,
    at: crate::FramePos,
) -> Option<(f64, f64)> {
    if at.to_f64() < span_start.to_f64() || at.to_f64() > span_end.to_f64() {
        return None;
    }
    let dt = span_end.to_f64() - span_start.to_f64();
    if dt == 0.0 {
        return Some((spec.arc.to_f64(), 1.0 + spec.shutter_angle_boost));
    }
    let u = (at.to_f64() - span_start.to_f64()) / dt;
    let u_f64 = u.clamp(0.0, 1.0);

    // Eased yaw trajectory: ease-in-out
    let eased = if u_f64 < 0.5 {
        2.0 * u_f64 * u_f64
    } else {
        1.0 - (-2.0 * u_f64 + 2.0).powi(2i32) / 2.0
    };
    let yaw = spec.arc.to_f64() * eased;

    // Shutter angle multiplier: increases with angular velocity
    let velocity = if u_f64 < 0.5 { 4.0 * u_f64 } else { 4.0 * (1.0 - u_f64) };
    let shutter_multiplier = 1.0 + spec.shutter_angle_boost * velocity.clamp(0.0, 1.0);
    Some((yaw, shutter_multiplier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{FramePos, Rational};

    #[test]
    fn whip_pan_in_span() {
        let spec = WhipPanSpec::default();
        let span_start = FramePos::new(0, Rational::zero()).unwrap();
        let span_end = FramePos::new(100, Rational::zero()).unwrap();
        let at = FramePos::new(50, Rational::zero()).unwrap();
        let result = whip_pan(&spec, span_start, span_end, at).unwrap();

        // At midpoint, eased should be 0.5
        assert!((result.0 - 45.0).abs() < 1e-5, "got {}", result.0);
        assert!(result.1 >= 1.0);
    }

    #[test]
    fn whip_pan_out_of_span() {
        let spec = WhipPanSpec::default();
        let span_start = FramePos::new(0, Rational::zero()).unwrap();
        let span_end = FramePos::new(100, Rational::zero()).unwrap();
        let at = FramePos::new(200, Rational::zero()).unwrap();
        assert!(whip_pan(&spec, span_start, span_end, at).is_none());
    }

    #[test]
    fn whip_pan_start_and_end() {
        let spec = WhipPanSpec::default();
        let span_start = FramePos::new(0, Rational::zero()).unwrap();
        let span_end = FramePos::new(100, Rational::zero()).unwrap();
        let start = whip_pan(&spec, span_start, span_end, span_start).unwrap();
        let end = whip_pan(&spec, span_start, span_end, span_end).unwrap();
        assert!((start.0 - 0.0).abs() < 1e-5);
        assert!((end.0 - 90.0).abs() < 1e-5);
    }
}

/// Whip pan state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WhipPanState {
    pub progress: f64,
    pub arc: crate::Rational,
    pub duration: crate::Rational,
    pub shutter_angle_boost: f64,
    pub weight: f64,
}

impl Default for WhipPanState {
    fn default() -> Self {
        Self {
            progress: 0.0,
            arc: crate::Rational::new(90, 1).unwrap(),
            duration: crate::Rational::new(6, 1).unwrap(),
            shutter_angle_boost: 0.5,
            weight: 1.0,
        }
    }
}
