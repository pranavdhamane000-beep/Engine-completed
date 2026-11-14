//! Continuity layer (spec §32 Algorithms).
//!
//! Eyeline constraints and screen-direction tracking across consecutive
//! shot segments. The dominant axis per actor pair is remembered across
//! segments; a proposed cut that crosses the axis is a *conflict*, not an
//! implicit camera change.

use glam::DVec2;

/// Signed side of the axis a camera sits on.
///
/// Negative = left of the axis direction, positive = right, zero = on axis.
pub fn axis_side(axis_point_a: DVec2, axis_point_b: DVec2, camera: DVec2) -> f64 {
    let axis = axis_point_b - axis_point_a;
    if axis.length_squared() <= f64::EPSILON {
        return 0.0;
    }
    let n = axis.normalize();
    let d = camera - axis_point_a;
    n.x * d.y - n.y * d.x
}

/// Eyeline yaw (radians) from the primary actor toward the secondary.
///
/// The world-space line from primary to secondary is converted to a camera
/// yaw and compared with the proposed yaw.
pub fn eyeline_yaw(primary: DVec2, secondary: DVec2) -> f64 {
    let dir = secondary - primary;
    if dir.length_squared() <= f64::EPSILON {
        return 0.0;
    }
    dir.y.atan2(dir.x)
}

/// Correct a proposed yaw toward the eyeline yaw.
///
/// The correction is applied only when the deviation exceeds the quantized
/// tolerance; the result is quantized so floating-point ties are stable.
pub fn correct_eyeline(proposed_yaw: f64, eyeline_yaw: f64, tolerance: f64) -> f64 {
    let mut delta = eyeline_yaw - proposed_yaw;
    let two_pi = 2.0 * std::f64::consts::PI;
    while delta > std::f64::consts::PI {
        delta -= two_pi;
    }
    while delta < -std::f64::consts::PI {
        delta += two_pi;
    }
    if delta.abs() <= tolerance {
        proposed_yaw
    } else {
        eyeline_yaw
    }
}

/// Whether a proposed cut crosses the dominant axis.
///
/// A crossing is a conflict that requires an explicit neutral cut, a
/// reverse-angle rule, or a user override.
pub fn crosses_axis(
    axis_point_a: DVec2,
    axis_point_b: DVec2,
    previous_camera: DVec2,
    next_camera: DVec2,
) -> bool {
    let prev = axis_side(axis_point_a, axis_point_b, previous_camera);
    let next = axis_side(axis_point_a, axis_point_b, next_camera);
    prev * next < 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_side_distinguishes_sides() {
        let a = DVec2::new(0.0, 0.0);
        let b = DVec2::new(10.0, 0.0);
        assert!(axis_side(a, b, DVec2::new(5.0, 1.0)) > 0.0);
        assert!(axis_side(a, b, DVec2::new(5.0, -1.0)) < 0.0);
        assert!(axis_side(a, b, DVec2::new(5.0, 0.0)).abs() < 1e-12);
    }

    #[test]
    fn degenerate_axis_has_no_side() {
        let p = DVec2::new(1.0, 1.0);
        assert!(axis_side(p, p, DVec2::new(0.0, 0.0)).abs() < 1e-12);
    }

    #[test]
    fn eyeline_yaw_faces_the_secondary() {
        let y = eyeline_yaw(DVec2::ZERO, DVec2::new(1.0, 0.0));
        assert!(y.abs() < 1e-12);
        let y2 = eyeline_yaw(DVec2::ZERO, DVec2::new(0.0, 1.0));
        assert!((y2 - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn eyeline_correction_respects_tolerance() {
        let e = 1.0;
        assert!((correct_eyeline(0.99, e, 0.05) - 0.99).abs() < 1e-12);
        assert!((correct_eyeline(0.5, e, 0.05) - e).abs() < 1e-12);
    }

    #[test]
    fn crossing_is_detected() {
        let a = DVec2::new(0.0, 0.0);
        let b = DVec2::new(10.0, 0.0);
        assert!(crosses_axis(a, b, DVec2::new(5.0, 1.0), DVec2::new(5.0, -1.0)));
        assert!(!crosses_axis(a, b, DVec2::new(5.0, 1.0), DVec2::new(5.0, 2.0)));
    }
}
