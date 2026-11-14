//! Handheld camera motion (spec §27).
//!
//! Handheld adds a low-pass drift and breathing oscillator on top of shake.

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

/// Compute handheld offset at a given tick.
pub fn handheld_offset(spec: &HandheldSpec, camera_id: u64, tick: u64) -> glam::Vec3 {
    if spec.intensity <= 0.0 {
        return glam::Vec3::ZERO;
    }

    let t = tick as f64 * 0.0166667; // assume 60 Hz

    // Low-pass drift
    let drift = (t * spec.drift * 2.0 * std::f64::consts::PI).sin() * spec.drift * 0.05;

    // Breathing oscillator
    let breathing =
        (t * spec.frequency * 2.0 * std::f64::consts::PI).sin() * spec.breathing * 0.02;

    // Philox jitter
    let key = camera_id.wrapping_mul(31).wrapping_add(tick.wrapping_mul(17));
    let noise = ((key % 1000) as f64 / 1000.0 - 0.5) * 2.0;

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
        let result = handheld_offset(&spec, 1, 100);
        assert_eq!(result, glam::Vec3::ZERO);
    }

    #[test]
    fn handheld_deterministic() {
        let spec = HandheldSpec::default();
        let r1 = handheld_offset(&spec, 1, 100);
        let r2 = handheld_offset(&spec, 1, 100);
        assert_eq!(r1, r2);
    }
}
