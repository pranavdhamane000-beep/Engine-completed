//! Stylized anime VFX effects (spec §29 Algorithms).
//!
//! Smear frames, impact flashes, speed lines, sword trails and shockwaves.
//! All effects are deterministic from the authored parameters and the
//! canonical history — no physical simulation, no mutable RNG.
//!
//! The effects are split per the spec's file list:
//! - [`smear`] — the motion-blurred afterimage.
//! - [`impact_flash`] — the layered contact burst.
//! - [`speed_lines`] — the camera-facing radial lines.
//! - [`sword_trail`] — the weapon-tip ribbon and its ring buffer.
//! - [`shockwave`] — the expanding impact ring.

pub mod impact_flash;
pub mod shockwave;
pub mod smear;
pub mod speed_lines;
pub mod sword_trail;

pub use impact_flash::{layer_envelope, FlashLayer, ImpactFlash, FLASH_DURATION_SECONDS};
pub use shockwave::{ShakeWave, SHOCKWAVE_DURATION_SECONDS};
pub use smear::{Smear, Smear3, MAX_SMEAR_ASPECT};
pub use speed_lines::{line_endpoints, speed_line_jitter, SpeedLineCamera, SpeedLines};
pub use sword_trail::{SwordTrail, SwordTrailBuffer, DEGENERATE_EPSILON, MAX_TRAIL_POINTS};

use crate::gpu_abi::{VfxDrawPacket, VfxEffectType, VfxVertex};

/// Generate a stylized draw packet from VFX effect data.
pub fn stylized_draw_packet(
    effect_type: VfxEffectType,
    vertices: Vec<VfxVertex>,
) -> VfxDrawPacket {
    VfxDrawPacket::new(vertices.len() as u32, 0, 0, 0, effect_type as u32)
}

/// The vertices of a radial burst (the impact flash and the shockwave share
/// the ring geometry).
pub fn ring_vertices(
    center: glam::DVec2,
    radius: f64,
    color: [f32; 4],
    segments: u32,
) -> Vec<VfxVertex> {
    let mut out = Vec::with_capacity((segments as usize + 1) * 2);
    let segments = segments.max(2);
    for i in 0..=segments {
        let a = (i as f64 / segments as f64) * std::f64::consts::TAU;
        let dir = glam::DVec2::new(a.cos(), a.sin());
        out.push(VfxVertex::new(center, color, radius as f32));
        out.push(VfxVertex::new(center + dir * radius, color, radius as f32));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stylized_packet_counts_the_vertices() {
        let vertices = vec![
            VfxVertex::new(glam::DVec2::new(0.0, 0.0), [1.0, 0.0, 0.0, 1.0], 4.0),
            VfxVertex::new(glam::DVec2::new(10.0, 0.0), [1.0, 0.0, 0.0, 1.0], 4.0),
        ];
        let packet = stylized_draw_packet(VfxEffectType::ImpactFlash, vertices);
        assert_eq!(packet.vertex_count, 2);
        assert_eq!(packet.effect_type, VfxEffectType::ImpactFlash as u32);
    }

    #[test]
    fn the_ring_vertices_are_reproducible() {
        let a = ring_vertices(glam::DVec2::ZERO, 10.0, [1.0, 1.0, 1.0, 1.0], 8);
        let b = ring_vertices(glam::DVec2::ZERO, 10.0, [1.0, 1.0, 1.0, 1.0], 8);
        assert_eq!(a, b);
        assert_eq!(a.len(), 18);
    }
}
