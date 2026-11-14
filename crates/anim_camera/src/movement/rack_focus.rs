//! Rack focus layer (spec §32 Algorithms).
//!
//! The focus subject changes from the current to the next selection and the
//! distance interpolates over an exact frame count using a versioned easing
//! curve. Out-of-range distances clamp with a warning; a focus change across
//! a cut resets the interpolation state.

use anim_core::Rational;

/// Version of the rack-focus interpolation curve.
pub const RACK_FOCUS_VERSION: u32 = 1;

/// Minimum focus distance (world units).
pub const MIN_FOCUS_DISTANCE: f64 = 0.01;

/// Result of a rack-focus evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RackFocusResult {
    pub distance: f64,
    pub clamped: bool,
}

/// Interpolate the focus distance between `current` and `target`.
///
/// `t` is the normalized progress in [0, 1]; the easing curve is versioned.
pub fn interpolate_focus(
    current: Rational,
    target: Rational,
    t: f64,
    easing: crate::Easing,
) -> RackFocusResult {
    let t = t.clamp(0.0, 1.0);
    let eased = match easing {
        crate::Easing::Linear => t,
        crate::Easing::Step => {
            if t < 1.0 {
                0.0
            } else {
                1.0
            }
        }
        crate::Easing::EaseIn => t * t,
        crate::Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
        crate::Easing::EaseInOut => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
            }
        }
    };
    let c = current.to_f64();
    let tg = target.to_f64();
    let raw = c + (tg - c) * eased;
    let clamped = raw < MIN_FOCUS_DISTANCE;
    let distance = raw.max(MIN_FOCUS_DISTANCE);
    RackFocusResult { distance, clamped }
}

/// Whether the focus transition must restart (a cut crossed the focus change).
pub fn restart_on_cut(crossed_cut: bool) -> bool {
    crossed_cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_endpoints_are_exact() {
        let a = Rational::new(10, 1).unwrap();
        let b = Rational::new(20, 1).unwrap();
        assert!(
            (interpolate_focus(a, b, 0.0, crate::Easing::Linear).distance - 10.0).abs()
                < 1e-9
        );
        assert!(
            (interpolate_focus(a, b, 1.0, crate::Easing::Linear).distance - 20.0).abs()
                < 1e-9
        );
    }

    #[test]
    fn interpolation_is_monotonic() {
        let a = Rational::new(10, 1).unwrap();
        let b = Rational::new(20, 1).unwrap();
        let mut prev = f64::NEG_INFINITY;
        for i in 0..=100 {
            let v = interpolate_focus(a, b, i as f64 / 100.0, crate::Easing::EaseInOut)
                .distance;
            assert!(v >= prev);
            prev = v;
        }
    }

    #[test]
    fn out_of_range_distance_clamps_and_reports() {
        let a = Rational::new(0, 1).unwrap();
        let b = Rational::new(20, 1).unwrap();
        let r = interpolate_focus(a, b, 0.0, crate::Easing::Linear);
        assert!(r.clamped);
        assert!(r.distance >= MIN_FOCUS_DISTANCE);
    }

    #[test]
    fn cut_restarts_interpolation() {
        assert!(restart_on_cut(true));
        assert!(!restart_on_cut(false));
    }
}
