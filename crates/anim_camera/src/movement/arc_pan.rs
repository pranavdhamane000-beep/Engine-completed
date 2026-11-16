//! Arc pan layer (spec §32).
//!
//! The camera rotates along an arc from a start angle to an end angle over
//! a fixed duration using a versioned easing curve.

use crate::movement::orbital::normalize_angle;

// HISTORY: the arc-pan easing curve changed in ADR-0022 T2.c - `EaseInOut` now
// evaluates the canonical Smooth (u*u*(3-2*u)) instead of the piecewise
// quadratic, so authored EaseInOut arc pans move. An `ARC_PAN_VERSION = 2`
// constant recorded that bump but was written into no baked record and read by
// no comparison, so a document authored before T2.c is NOT detectable from the
// file itself (ADR-0022 named debt 6). The field is removed rather than kept as
// theatre; restoring detectability means writing a real record field, which
// moves digests and is therefore a versioned feature, not a repair
// (WP22 Tier 3, ADR-0023 - `tests/version_discipline.rs`).

/// Evaluate the arc-pan angle at normalized progress `t`.
pub fn arc_pan_angle(
    start_angle: f64,
    end_angle: f64,
    t: f64,
    easing: crate::Easing,
) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let eased = crate::apply_easing(easing, t);
    // Interpolate along the shortest signed arc.
    let mut delta = end_angle - start_angle;
    let two_pi = 2.0 * std::f64::consts::PI;
    while delta > std::f64::consts::PI {
        delta -= two_pi;
    }
    while delta < -std::f64::consts::PI {
        delta += two_pi;
    }
    normalize_angle(start_angle + delta * eased)
}

/// Angular speed (radians per second) of the arc pan at progress `t`.
pub fn arc_pan_speed(
    start_angle: f64,
    end_angle: f64,
    t: f64,
    easing: crate::Easing,
    duration_seconds: f64,
) -> f64 {
    if duration_seconds <= 0.0 {
        return 0.0;
    }
    let dt = 1.0 / 600.0;
    let a = arc_pan_angle(start_angle, end_angle, t, easing);
    let b = arc_pan_angle(start_angle, end_angle, (t + dt).min(1.0), easing);
    ((b - a) / dt).abs() / duration_seconds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_are_exact() {
        let a = arc_pan_angle(0.0, 1.0, 0.0, crate::Easing::Linear);
        assert!(a.abs() < 1e-9);
        let b = arc_pan_angle(0.0, 1.0, 1.0, crate::Easing::Linear);
        assert!((b - 1.0).abs() < 1e-9);
    }

    #[test]
    fn angle_takes_the_shortest_arc() {
        // From 3π/2 to π/2 is a half turn either way; the result must be
        // within the normalized [0, 2π) range and finite.
        let a = arc_pan_angle(
            3.0 * std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
            1.0,
            crate::Easing::Linear,
        );
        assert!(a.is_finite());
        assert!((0.0..=2.0 * std::f64::consts::PI).contains(&a));
    }

    #[test]
    fn speed_is_zero_for_zero_duration() {
        assert!(arc_pan_speed(0.0, 1.0, 0.5, crate::Easing::Linear, 0.0).abs() < 1e-12);
    }

    #[test]
    fn speed_is_non_negative() {
        assert!(arc_pan_speed(0.0, 1.0, 0.5, crate::Easing::EaseInOut, 1.0) >= 0.0);
    }
}
