//! Speed ramp layer (spec §32 Algorithms).
//!
//! A cubic or table-based ramp maps normalized segment time to a scale
//! factor. The scale is clamped to `>= MIN_TIME_SCALE` and never reverses
//! canonical time. For export, frame numbering is unchanged; the ramp only
//! changes the effective simulation phase.

pub use crate::movement::config::SpeedRampCurve;

/// Smallest permitted time scale (spec §32 Algorithms).
pub const MIN_TIME_SCALE: f64 = 0.01;

/// Cubic ease used when the curve is `Cubic`.
///
/// Maps `t` in [0,1] to [0,1] with zero first and second derivatives at
/// both ends.
pub fn cubic_ramp(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Evaluate the ramp curve at normalized segment time `t`.
///
/// The three shared arms delegate to [`crate::apply_easing`] - the
/// single camera easing implementation (ADR-0022 T2.c: this file's
/// EaseInOut arm was the piecewise quadratic fork, now the canonical
/// Smooth like every other camera site).
pub fn ramp_scale(curve: SpeedRampCurve, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match curve {
        SpeedRampCurve::Linear => t,
        SpeedRampCurve::EaseIn => crate::apply_easing(crate::Easing::EaseIn, t),
        SpeedRampCurve::EaseOut => crate::apply_easing(crate::Easing::EaseOut, t),
        SpeedRampCurve::EaseInOut => crate::apply_easing(crate::Easing::EaseInOut, t),
        SpeedRampCurve::Cubic => cubic_ramp(t),
        SpeedRampCurve::Table => t,
    }
}

/// Clamp a scale so it never reverses canonical time and never drops below
/// `MIN_TIME_SCALE`.
pub fn clamp_scale(scale: f64, min_scale: f64, max_scale: f64) -> f64 {
    let floor = MIN_TIME_SCALE.max(min_scale);
    scale.clamp(floor, max_scale.max(floor))
}

/// Effective simulation tick for a canonical tick under a ramp scale.
///
/// The ramp advances the camera phase; it never changes canonical time.
pub fn effective_tick(canonical_tick: i64, scale: f64) -> i64 {
    let s = scale.max(MIN_TIME_SCALE);
    ((canonical_tick as f64) * s).floor() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_ramp_is_monotonic_and_bounded() {
        let mut prev = 0.0_f64;
        for i in 0..=100 {
            let v = cubic_ramp(i as f64 / 100.0);
            assert!(v >= prev);
            assert!((0.0..=1.0).contains(&v));
            prev = v;
        }
        assert!(cubic_ramp(0.0).abs() < 1e-12);
        assert!((cubic_ramp(1.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn scale_never_reverses_time() {
        let s = clamp_scale(-5.0, 0.1, 10.0);
        assert!(s >= MIN_TIME_SCALE);
        let s2 = clamp_scale(0.0, 0.0, 10.0);
        assert!(s2 >= MIN_TIME_SCALE);
    }

    #[test]
    fn scale_respects_configured_bounds() {
        assert!((clamp_scale(5.0, 0.1, 2.0) - 2.0).abs() < 1e-12);
        assert!((clamp_scale(0.5, 0.1, 2.0) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn effective_tick_is_monotonic() {
        let mut prev = effective_tick(0, 1.0);
        for t in 1..1000 {
            let cur = effective_tick(t, 1.5);
            assert!(cur >= prev);
            prev = cur;
        }
    }

    #[test]
    fn frame_numbering_is_unchanged() {
        // The ramp only changes the effective camera phase; the canonical
        // tick (which numbers frames) is untouched.
        for t in 0..100 {
            let canonical = t as i64;
            let effective = effective_tick(canonical, 0.5);
            // The canonical tick is never modified, and the effective tick
            // stays within the canonical span.
            assert!(effective <= canonical);
            assert!(effective >= 0);
        }
    }
}
