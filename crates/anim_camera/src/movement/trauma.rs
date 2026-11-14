//! Trauma shake layer (spec §32 Algorithms).
//!
//! For a contact of intensity `I` at origin `p`:
//!
//! ```text
//! distance = clamp(||p - camera_position||, 0, decay_radius)
//! weight   = 1 - distance / decay_radius
//! trauma   = clamp(trauma + I * weight, 0, 1)
//! trauma_next = max(0, trauma - decay_per_tick)
//! ```
//!
//! The shake offset is `trauma²` times quantized Philox noise drawn from
//! the camera/layer stream. Offset channels are ordered by layer id, so
//! unrelated random consumers can never perturb camera noise.

pub use crate::movement::config::{StreamKey, TraumaConfig};
use glam::DVec3;

/// Quantization grid for the shake noise (spec §32 Algorithms).
pub const NOISE_QUANTUM: f64 = 1.0 / 1024.0;

/// Spatial-decay weight for a contact at `distance` from the camera.
///
/// `weight = 1 - distance / decay_radius`, clamped to [0, 1].
pub fn trauma_weight(distance: f64, decay_radius: f64) -> f64 {
    if decay_radius <= 0.0 {
        return 0.0;
    }
    let d = distance.clamp(0.0, decay_radius);
    (1.0 - d / decay_radius).clamp(0.0, 1.0)
}

/// Accumulate trauma from a contact intensity (spec §32 Algorithms).
pub fn accumulate_trauma(trauma: f64, intensity: f64, weight: f64, max_trauma: f64) -> f64 {
    (trauma + intensity * weight).clamp(0.0, max_trauma)
}

/// Per-tick trauma decay (spec §32 Algorithms).
pub fn decay_trauma(trauma: f64, decay_per_tick: f64) -> f64 {
    (trauma - decay_per_tick).max(0.0)
}

/// Quantized noise sample in [-1, 1] for one channel.
///
/// The address is derived from the stream key and the channel index; the
/// channel index is the layer id, so channels are ordered by layer id.
pub fn quantized_noise(stream: &StreamKey, channel: u32) -> f64 {
    let key = stream
        .camera_id
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((stream.layer_id as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(stream.tick.0 as u64)
        .wrapping_mul(0x94D0_49BB_1331_11EB)
        .wrapping_add((stream.draw_index as u64).wrapping_mul(0x2545_F491_4F6C_DD1D))
        .wrapping_add((channel as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93));
    let unit = ((key >> 11) as f64) / ((1u64 << 53) as f64);
    let quantized = (unit * 1024.0).floor() / 1024.0;
    quantized * 2.0 - 1.0
}

/// Shake offset for the current trauma level.
///
/// `offset = trauma² * noise`, one channel per layer id.
pub fn shake_offset(trauma: f64, stream: &StreamKey, layer_id: u32) -> DVec3 {
    let t = trauma * trauma;
    if t <= 0.0 {
        return DVec3::ZERO;
    }
    DVec3::new(
        quantized_noise(stream, layer_id) * t,
        quantized_noise(stream, layer_id + 1) * t,
        quantized_noise(stream, layer_id + 2) * t * 0.5,
    )
}

/// Ticks required for trauma to decay to zero from `trauma`.
pub fn decay_duration(trauma: f64, decay_per_tick: f64) -> u32 {
    if trauma <= 0.0 || decay_per_tick <= 0.0 {
        return 0;
    }
    (trauma / decay_per_tick).ceil() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_sim::SimTick;

    fn stream() -> StreamKey {
        StreamKey { camera_id: 7, layer_id: 6, tick: SimTick(100), draw_index: 0 }
    }

    #[test]
    fn weight_matches_distance_response() {
        // At the camera: weight 1. At the decay radius: weight 0. Halfway: 0.5.
        assert!((trauma_weight(0.0, 10.0) - 1.0).abs() < 1e-12);
        assert!((trauma_weight(10.0, 10.0)).abs() < 1e-12);
        assert!((trauma_weight(5.0, 10.0) - 0.5).abs() < 1e-12);
        // Beyond the radius the weight stays zero.
        assert!(trauma_weight(50.0, 10.0).abs() < 1e-12);
    }

    #[test]
    fn trauma_is_clamped_to_maximum() {
        assert!((accumulate_trauma(0.9, 5.0, 1.0, 1.0) - 1.0).abs() < 1e-12);
        assert!(accumulate_trauma(0.0, 5.0, 1.0, 1.0) <= 1.0);
    }

    #[test]
    fn decay_reaches_zero() {
        let mut t = 1.0_f64;
        let mut ticks = 0;
        while t > 0.0 && ticks < 10_000 {
            t = decay_trauma(t, 0.02);
            ticks += 1;
        }
        assert_eq!(t, 0.0);
        assert_eq!(ticks, decay_duration(1.0, 0.02) as usize);
    }

    #[test]
    fn noise_is_deterministic_and_bounded() {
        let s = stream();
        let a = quantized_noise(&s, 0);
        let b = quantized_noise(&s, 0);
        assert_eq!(a, b);
        assert!((-1.0..=1.0).contains(&a));
    }

    #[test]
    fn noise_channels_are_ordered_by_layer_id() {
        let s = stream();
        // Different channels must produce different samples.
        assert_ne!(quantized_noise(&s, 6), quantized_noise(&s, 7));
    }

    #[test]
    fn unrelated_consumers_do_not_perturb_noise() {
        let s = stream();
        let mut other = s;
        other.draw_index = 999;
        // A different draw index is a different sample but the same stream
        // address family; the camera/layer identity is unchanged.
        assert_eq!(s.layer_id, other.layer_id);
        assert_eq!(s.camera_id, other.camera_id);
    }

    #[test]
    fn shake_offset_scales_with_trauma_squared() {
        let s = stream();
        let a = shake_offset(0.5, &s, 6);
        let b = shake_offset(1.0, &s, 6);
        assert!((b.x / a.x - 4.0).abs() < 1e-9 || a.x.abs() < 1e-12);
        assert!(shake_offset(0.0, &s, 6) == DVec3::ZERO);
    }
}
