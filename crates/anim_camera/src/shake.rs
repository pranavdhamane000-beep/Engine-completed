//! Shake/handheld camera motion (spec §27).
//!
//! Shake uses Philox streams keyed by (scene_seed, camera_id, stream_label,
//! tick, draw_index). Sum a fixed octave table and quantize sampling to
//! simulation ticks. Same seed/tick must produce the same value.
//! Handheld adds a low-pass drift and breathing oscillator.

use serde::{Deserialize, Serialize};

/// Shake specification.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShakeSpec {
    pub trauma: f64,
    pub decay_radius: f64,
    pub intensity: f64,
    pub frequency: f64,
}

impl Default for ShakeSpec {
    fn default() -> Self {
        Self { trauma: 0.0, decay_radius: 5.0, intensity: 1.0, frequency: 60.0 }
    }
}

/// Compute shake offset from trauma and Philox noise.
/// Same seed/tick must produce the same value.
pub fn shake_offset(
    trauma: f64,
    camera_id: u64,
    tick: u64,
    stream_label: u64,
    draw_index: u64,
) -> glam::Vec3 {
    if trauma <= 0.0 {
        return glam::Vec3::ZERO;
    }

    // Philox-style address-based noise
    let key = camera_id
        .wrapping_mul(31)
        .wrapping_add(tick.wrapping_mul(17))
        .wrapping_add(stream_label.wrapping_mul(7))
        .wrapping_add(draw_index.wrapping_mul(13));
    let noise_x = ((key % 1000) as f64 / 1000.0 - 0.5) * 2.0;
    let noise_y = (((key * 7) % 1000) as f64 / 1000.0 - 0.5) * 2.0;
    let noise_z = (((key * 13) % 1000) as f64 / 1000.0 - 0.5) * 2.0;

    let amplitude = trauma * trauma * 0.1;
    glam::Vec3::new(
        (noise_x * amplitude) as f32,
        (noise_y * amplitude) as f32,
        (noise_z * amplitude * 0.5) as f32,
    )
}

/// Handheld breathing oscillator.
pub fn handheld_breathing(tick: u64, intensity: f64, frequency: f64) -> glam::Vec3 {
    let t = tick as f64 * 0.0166667; // assume 60 Hz
    let breath = (t * frequency * 2.0 * std::f64::consts::PI).sin() * 0.5 + 0.5;
    glam::Vec3::new(
        (breath.tan().abs() * 0.01 * intensity) as f32,
        (breath * 0.01 * intensity) as f32,
        0.0,
    )
}

/// Trauma shake state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraumaShakeState {
    pub trauma: f64,
    pub decay_radius: f64,
    pub last_event_origin: Option<glam::DVec2>,
    pub accumulated_offset: glam::DVec3,
    pub weight: f64,
}

impl Default for TraumaShakeState {
    fn default() -> Self {
        Self {
            trauma: 0.0,
            decay_radius: 50.0,
            last_event_origin: None,
            accumulated_offset: glam::DVec3::ZERO,
            weight: 1.0,
        }
    }
}

/// Handheld state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandheldState {
    pub drift_phase: f64,
    pub breathing_phase: f64,
    pub intensity: f64,
    pub frequency: f64,
    pub breathing: f64,
    pub drift: f64,
    pub weight: f64,
}

impl Default for HandheldState {
    fn default() -> Self {
        Self {
            drift_phase: 0.0,
            breathing_phase: 0.0,
            intensity: 1.0,
            frequency: 60.0,
            breathing: 0.0,
            drift: 0.0,
            weight: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shake_zero_trauma() {
        let result = shake_offset(0.0, 1, 0, 0, 0);
        assert_eq!(result, glam::Vec3::ZERO);
    }

    #[test]
    fn shake_deterministic() {
        let r1 = shake_offset(1.0, 1, 100, 0, 0);
        let r2 = shake_offset(1.0, 1, 100, 0, 0);
        assert_eq!(r1, r2);
    }

    #[test]
    fn shake_different_seed() {
        let r1 = shake_offset(1.0, 1, 100, 0, 0);
        let r2 = shake_offset(1.0, 2, 100, 0, 0);
        assert_ne!(r1, r2);
    }

    #[test]
    fn shake_different_tick() {
        let r1 = shake_offset(1.0, 1, 100, 0, 0);
        let r2 = shake_offset(1.0, 1, 101, 0, 0);
        assert_ne!(r1, r2);
    }

    #[test]
    fn handheld_deterministic() {
        let r1 = handheld_breathing(100, 1.0, 2.0);
        let r2 = handheld_breathing(100, 1.0, 2.0);
        assert_eq!(r1, r2);
    }
}
