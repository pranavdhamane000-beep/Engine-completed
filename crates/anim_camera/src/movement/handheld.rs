//! Handheld layer (spec §32).
//!
//! Handheld adds a low-pass drift and a breathing oscillator on top of the
//! trauma shake. Both are evaluated from canonical tick time so the result
//! never depends on wall-clock or frame pacing.

use glam::DVec3;

// `HANDHELD_VERSION` was declared and read by nothing (no record carries it),
// so it could not make any compatibility promise true. Removed in WP22 Tier 3
// (ADR-0023); see the note in `arc_pan.rs` for the same class.

/// Handheld offset at a given canonical tick.
///
/// `t` is the elapsed time in seconds.
pub fn handheld_offset_at(
    intensity: f64,
    frequency: f64,
    breathing: f64,
    drift: f64,
    t: f64,
) -> DVec3 {
    if intensity <= 0.0 {
        return DVec3::ZERO;
    }
    // Low-pass drift.
    let drift_offset = (t * drift * 2.0 * std::f64::consts::PI).sin() * drift * 0.05;
    // Breathing oscillator.
    let breath = (t * frequency * 2.0 * std::f64::consts::PI).sin() * breathing * 0.02;
    DVec3::new(drift_offset * intensity, breath * intensity, 0.0)
}

/// Advance the handheld phase for a canonical tick.
///
/// `dt` is the tick duration in seconds. The phases are pure functions of
/// the accumulated tick count, so they are reproducible under seeking.
pub fn advance_phase(phase: f64, frequency: f64, dt: f64) -> f64 {
    phase + frequency * 2.0 * std::f64::consts::PI * dt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_intensity_is_zero_offset() {
        let o = handheld_offset_at(0.0, 10.0, 0.5, 0.1, 1.0);
        assert_eq!(o, DVec3::ZERO);
    }

    #[test]
    fn offset_is_deterministic() {
        let a = handheld_offset_at(1.0, 60.0, 0.3, 0.2, 1.25);
        let b = handheld_offset_at(1.0, 60.0, 0.3, 0.2, 1.25);
        assert_eq!(a, b);
    }

    #[test]
    fn offset_is_bounded() {
        let o = handheld_offset_at(1.0, 60.0, 0.5, 0.5, 3.7);
        assert!(o.x.abs() < 1.0);
        assert!(o.y.abs() < 1.0);
    }

    #[test]
    fn phase_advances_by_frequency() {
        let p = advance_phase(0.0, 1.0, 0.5);
        assert!(p > 0.0);
        assert!((advance_phase(0.0, 1.0, 0.5) - p).abs() < 1e-12);
    }
}
