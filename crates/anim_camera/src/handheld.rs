//! Handheld camera motion (spec §27).
//!
//! Handheld adds a low-pass drift and breathing oscillator on top of shake.
//! The oscillator phases take EXPLICIT elapsed seconds: the pre-fix
//! version multiplied raw ticks by 0.0166667 with an "assume 60 Hz"
//! comment, so it ran at the authored speed only if the project frame
//! rate happened to be 60 (ADR-0022 T2.d item 16, plumbing decision).
//! The jitter is the real Philox address (anim_core), not a `% 1000`
//! hash of a mixed key.

use anim_core::philox::{key_words, philox_f32};
use serde::{Deserialize, Serialize};

/// Handheld specification.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HandheldSpec {
    pub intensity: f64,
    pub frequency: f64,
    pub breathing: f64,
    pub drift: f64,
}

impl Default for HandheldSpec {
    fn default() -> Self {
        Self { intensity: 0.0, frequency: 10.0, breathing: 0.0, drift: 0.0 }
    }
}

/// Compute handheld offset at a canonical (tick, elapsed-seconds) pair.
///
/// `t_seconds` drives the oscillators (true seconds, not an assumed
/// frame rate); `tick` addresses the Philox jitter stream.
pub fn handheld_offset(
    spec: &HandheldSpec,
    camera_id: u64,
    tick: u64,
    t_seconds: f64,
) -> glam::Vec3 {
    if spec.intensity <= 0.0 {
        return glam::Vec3::ZERO;
    }

    // Low-pass drift.
    let drift =
        (t_seconds * spec.drift * 2.0 * std::f64::consts::PI).sin() * spec.drift * 0.05;

    // Breathing oscillator.
    let breathing = (t_seconds * spec.frequency * 2.0 * std::f64::consts::PI).sin()
        * spec.breathing
        * 0.02;

    // Philox jitter: counter (tick_low, tick_high, draw, 0), key from
    // the camera id — the documented address-based draw, replacing the
    // pre-fix `((camera*31 + tick*17) % 1000)` hash.
    let key = key_words(camera_id.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let counter = [tick as u32, (tick >> 32) as u32, 0, 0];
    let noise = (philox_f32(counter, key, 0) as f64) * 2.0 - 1.0;

    glam::Vec3::new(
        (noise * spec.intensity * 0.02 + drift) as f32,
        (breathing * spec.intensity * 0.02) as f32,
        (noise * spec.intensity * 0.01) as f32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handheld_zero_intensity() {
        let spec = HandheldSpec { intensity: 0.0, ..Default::default() };
        let result = handheld_offset(&spec, 1, 100, 100.0 / 24.0);
        assert_eq!(result, glam::Vec3::ZERO);
    }

    #[test]
    fn handheld_deterministic() {
        let spec = HandheldSpec::default();
        let r1 = handheld_offset(&spec, 1, 100, 4.166_7);
        let r2 = handheld_offset(&spec, 1, 100, 4.166_7);
        assert_eq!(r1, r2);
    }

    #[test]
    fn handheld_oscillators_run_in_true_seconds() {
        // At 24 fps, 48 frames is 2 seconds; a 0.5 Hz breathing cycle
        // completes one full period in 2s and must return to (near) the
        // zero crossing it started from. Under the pre-fix 60 Hz
        // assumption 48 ticks were read as 0.8 s and the phase would be
        // wrong by 0.6 cycles.
        let spec =
            HandheldSpec { intensity: 1.0, frequency: 0.5, breathing: 1.0, drift: 0.0 };
        let start = handheld_offset(&spec, 1, 0, 0.0);
        let end = handheld_offset(&spec, 1, 48, 2.0);
        assert!(
            (start.y as f64 - end.y as f64).abs() < 1e-6,
            "a full authored period in TRUE seconds must land where it started: \
             {} vs {}",
            start.y,
            end.y
        );
    }
}
