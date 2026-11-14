//! Particle pass plan (spec §29, WP14).
//!
//! Maps the particle simulation's draw packets into render buckets for the
//! arena. This is the CPU-side pass PLAN: the GPU half uploads and draws
//! the packed arena (cross-WP integration).
//!
//! Particles draw ADDITIVE (spark-like glow) with the
//! `particle_billboard.wgsl` shader into bucket 0.

use crate::gpu_arena::VfxBucket;
use anim_vfx::gpu_abi::{VfxDrawPacket, VfxEffectType};
use anim_vfx::particles::ParticlePacket;

/// The particle draw bucket.
pub const PARTICLE_BUCKET: u16 = 0;

/// The particle shader key.
pub const PARTICLE_SHADER: u16 = 0;

/// Additive premultiplied blend (glowing particles).
pub const BLEND_ADDITIVE: u16 = 1;

/// The WGSL source of the particle pass.
pub const SHADER_PARTICLE_BILLBOARD: &str =
    include_str!("../shaders/particle_billboard.wgsl");

/// Build the particle pass bucket from one emitter's packet.
///
/// The bucket's vertices are the packet's billboard corners in the stable
/// particle order, so the plan is byte-identical for identical state.
pub fn particle_bucket(packet: &ParticlePacket, sort_key: u128) -> VfxBucket {
    let draw_packet = VfxDrawPacket::new(
        packet.vertices.len() as u32,
        0,
        0,
        0,
        VfxEffectType::Particle as u32,
    );
    VfxBucket::new(
        draw_packet,
        PARTICLE_BUCKET,
        PARTICLE_SHADER,
        BLEND_ADDITIVE,
        sort_key,
        packet.vertices.clone(),
    )
}

/// Build the particle buckets for a frame from all emitters.
///
/// The emitters are ordered by emitter id — the caller passes them in that
/// order (the sim's canonical order) and the sort key is the emitter id, so
/// the arena order is stable regardless of how the packets were collected.
pub fn particle_buckets(packets: &[ParticlePacket]) -> Vec<VfxBucket> {
    let mut ordered: Vec<&ParticlePacket> = packets.iter().collect();
    ordered.sort_by_key(|p| p.emitter_id);
    ordered.iter().map(|p| particle_bucket(p, p.emitter_id as u128)).collect()
}

/// Pack the particle buckets into the arena.
pub fn pack_particles(packets: &[ParticlePacket]) -> crate::gpu_arena::RenderArenaResult {
    crate::gpu_arena::pack_packets(&particle_buckets(packets))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_vfx::particles::Particle;
    use glam::DVec2;

    fn live_particle(id: u64) -> Particle {
        Particle {
            id,
            position: DVec2::new(1.0, 2.0),
            velocity: DVec2::ZERO,
            age: 0.0,
            life: 1.0,
            size: 4.0,
            color: [1.0, 1.0, 1.0, 1.0],
        }
    }

    #[test]
    fn the_particle_bucket_carries_the_packet_vertices() {
        let packet = anim_vfx::particles::build_packet(7, &[live_particle(0)]);
        let bucket = particle_bucket(&packet, 7);
        assert_eq!(bucket.bucket, PARTICLE_BUCKET);
        assert_eq!(bucket.shader, PARTICLE_SHADER);
        assert_eq!(bucket.blend, BLEND_ADDITIVE);
        assert_eq!(bucket.sort_key, 7);
        assert_eq!(bucket.vertices.len(), 4);
        assert_eq!(bucket.packet.effect_type, VfxEffectType::Particle as u32);
    }

    #[test]
    fn the_particle_buckets_are_ordered_by_emitter() {
        let a = anim_vfx::particles::build_packet(9, &[live_particle(0)]);
        let b = anim_vfx::particles::build_packet(2, &[live_particle(1)]);
        let buckets = particle_buckets(&[a, b]);
        assert_eq!(buckets[0].sort_key, 2);
        assert_eq!(buckets[1].sort_key, 9);
    }

    #[test]
    fn the_shader_declares_the_vfx_vertex_layout() {
        // The layout test pairs the WGSL struct with the Rust struct.
        assert!(SHADER_PARTICLE_BILLBOARD.contains("position: vec2<f32>"));
        assert!(SHADER_PARTICLE_BILLBOARD.contains("color: vec4<f32>"));
        assert!(SHADER_PARTICLE_BILLBOARD.contains("size: f32"));
    }
}
