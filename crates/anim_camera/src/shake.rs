//! Shake/handheld camera motion (spec §27).
//!
//! Shake samples a Philox4x32-10 octave ladder — the engine's ONE Philox
//! from anim_core — addressed by (camera_id ^ stream_label, tick, draw),
//! with the fixed 4-octave table the module doc has always promised.
//! The pre-fix implementation was ONE `% 1000` hash (1000 levels,
//! y/z = the same key times 7/13: three correlated views of one number,
//! no octaves, ShakeSpec entirely unused) — ADR-0022 T2.d item 16.
//!
//! Temporal structure: octave `o` re-rolls every
//! `SHAKE_BASE_PERIOD_TICKS << o` ticks (scaled by the spec frequency)
//! and LINEARLY INTERPOLATES between re-rolls, so shake is continuous
//! noise, not per-tick white noise. Same address => same value in every
//! process, as always.

use anim_core::philox::{key_words, philox_f32};
use serde::{Deserialize, Serialize};

/// The fixed octave table (spec §27): four octaves, amplitude halving
/// and period doubling per step. Changing this table is a version bump.
pub const SHAKE_OCTAVES: usize = 4;
const OCTAVE_AMPLITUDES: [f64; SHAKE_OCTAVES] = [0.5, 0.25, 0.125, 0.0625];
const OCTAVE_AMPLITUDE_SUM: f64 = 0.9375;
/// Octave 0 re-rolls every 4 ticks at the reference frequency; higher
/// octaves double the period.
pub const SHAKE_BASE_PERIOD_TICKS: u64 = 4;
/// The reference `ShakeSpec::frequency`; the legacy unit-amplitude
/// behavior of `shake_offset` samples at exactly this density.
pub const SHAKE_REFERENCE_FREQUENCY: f64 = 4.0;

/// Shake specification (now LIVE: drives the octave sampler).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShakeSpec {
    pub trauma: f64,
    pub decay_radius: f64,
    pub intensity: f64,
    /// Octave re-roll density, in reference units (4.0 = the legacy
    /// default ladder; higher = faster re-roll, period 2^o/frequency
    /// scaled from the base).
    pub frequency: f64,
}

impl Default for ShakeSpec {
    fn default() -> Self {
        Self { trauma: 0.0, decay_radius: 5.0, intensity: 1.0, frequency: 60.0 }
    }
}

impl ShakeSpec {
    /// The shake offset at (camera, tick, draw), per the documented
    /// trauma^2 * intensity * octave-noise * 0.1 envelope.
    pub fn offset_at(&self, camera_id: u64, tick: u64, draw_index: u64) -> glam::Vec3 {
        self.offset_at_labelled(camera_id, 0, tick, draw_index)
    }

    /// As `offset_at`, with the stream label folded into the Philox key
    /// so independent streams decorrelate.
    pub fn offset_at_labelled(
        &self,
        camera_id: u64,
        stream_label: u64,
        tick: u64,
        draw_index: u64,
    ) -> glam::Vec3 {
        if self.trauma <= 0.0 || self.intensity <= 0.0 {
            return glam::Vec3::ZERO;
        }
        let amplitude = self.trauma * self.trauma * self.intensity * SHAKE_AMPLITUDE;
        glam::Vec3::new(
            (amplitude * self.axis_noise(camera_id, stream_label, tick, draw_index, 0))
                as f32,
            (amplitude * self.axis_noise(camera_id, stream_label, tick, draw_index, 1))
                as f32,
            (amplitude * self.axis_noise(camera_id, stream_label, tick, draw_index, 2))
                as f32,
        )
    }

    fn axis_noise(
        &self,
        camera_id: u64,
        stream_label: u64,
        tick: u64,
        draw_index: u64,
        axis: u8,
    ) -> f64 {
        let key = shake_key(camera_id, stream_label);
        let scale = if self.frequency.is_finite() && self.frequency > 0.0 {
            self.frequency / SHAKE_REFERENCE_FREQUENCY
        } else {
            1.0
        };
        let mut acc = 0.0;
        for (o, octave_amplitude) in OCTAVE_AMPLITUDES.iter().enumerate() {
            let period = (((SHAKE_BASE_PERIOD_TICKS << o) as f64) / scale).max(1.0);
            let pos = tick as f64 / period;
            let step = pos.floor();
            let frac = pos - step;
            let a = signed_draw(key, step as u64, draw_index + o as u64, axis);
            let b = signed_draw(key, step as u64 + 1, draw_index + o as u64, axis);
            acc += octave_amplitude * (a + (b - a) * frac);
        }
        acc / OCTAVE_AMPLITUDE_SUM
    }
}

/// The total shake amplitude at trauma = intensity = 1 (the pinned
/// envelope scale, unchanged from the documented trauma^2 * 0.1).
pub const SHAKE_AMPLITUDE: f64 = 0.1;

fn shake_key(camera_id: u64, stream_label: u64) -> [u32; 2] {
    key_words(camera_id ^ stream_label.wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

fn signed_draw(key: [u32; 2], tick: u64, draw: u64, axis: u8) -> f64 {
    let counter = [tick as u32, (tick >> 32) as u32, draw as u32, 0];
    let u = philox_f32(counter, key, axis.min(3)) as f64;
    u * 2.0 - 1.0
}

/// Compute shake offset from trauma and the octave Philox ladder.
///
/// The legacy entry point keeps its signature; it samples at the
/// reference density with unit intensity. Same address/tick reproduces
/// the same value.
pub fn shake_offset(
    trauma: f64,
    camera_id: u64,
    tick: u64,
    stream_label: u64,
    draw_index: u64,
) -> glam::Vec3 {
    ShakeSpec {
        trauma,
        decay_radius: 5.0,
        intensity: 1.0,
        frequency: SHAKE_REFERENCE_FREQUENCY,
    }
    .offset_at_labelled(camera_id, stream_label, tick, draw_index)
}

/// Handheld breathing oscillator.
///
/// `t` is ELAPSED SECONDS (explicit), not a tick count: the pre-fix
/// version multiplied raw ticks by 0.0166667 — "assume 60 Hz" — so the
/// oscillator ran at authored/factual speed only by accident of the
/// project frame rate (ADR-0022 T2.d item 16, plumbing decision).
pub fn handheld_breathing(t: f64, intensity: f64, frequency: f64) -> glam::Vec3 {
    let phase = t * frequency * 2.0 * std::f64::consts::PI;
    let breath = phase.sin() * 0.5 + 0.5;
    glam::Vec3::new(
        (breath * 0.01 * intensity) as f32,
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
    fn shake_channels_are_decorrelated_not_key_multiples() {
        // Pre-fix: noise_y = (key*7) % 1000 and noise_z = (key*13) % 1000
        // of the SAME key — three correlated views of one number. Now
        // each axis is its own Philox lane, so no per-axis ratio is
        // constant across ticks.
        let mut ratios = Vec::new();
        for tick in 0..8u64 {
            let v = shake_offset(1.0, 7, tick * 5 + 1, 0, 0);
            if v.x.abs() > 1e-6 {
                ratios.push(v.y as f64 / v.x as f64);
            }
        }
        let distinct = ratios.iter().filter(|r| (*r - ratios[0]).abs() > 1e-3).count();
        assert!(
            distinct >= 2,
            "y/x must vary per tick (correlated-hash ratios were constant multiples); {ratios:?}"
        );
    }

    #[test]
    fn handheld_deterministic() {
        let r1 = handheld_breathing(100.0, 1.0, 2.0);
        let r2 = handheld_breathing(100.0, 1.0, 2.0);
        assert_eq!(r1, r2);
    }

    #[test]
    fn handheld_breathing_is_the_documented_sine_not_tan() {
        // The pre-fix formula fed the SINE result through tan().abs(),
        // so the "breathing" value exploded near pi/2 multiples instead
        // of breathing. Check one exact analytic point.
        let t = 0.25 / 2.0; // quarter period at frequency 2 Hz
        let v = handheld_breathing(t, 1.0, 2.0);
        assert!((v.x as f64 - 0.01).abs() < 1e-6, "quarter-period breath peak: {v:?}");
    }
}
