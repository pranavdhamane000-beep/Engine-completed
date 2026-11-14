//! Particle draw packets (spec §29).
//!
//! The packet is a stable, POD-friendly description of the particles an
//! emitter contributes to the frame. The renderer consumes the packet; it
//! never reads the simulation state directly.

use crate::gpu_abi::{VfxDrawPacket, VfxEffectType, VfxVertex};
use crate::particles::integration::Particle;
use glam::DVec2;

/// The particle packet of one emitter for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticlePacket {
    pub emitter_id: u64,
    /// The live particles, in their stable order.
    pub particles: Vec<Particle>,
    /// The POD draw packet for the renderer.
    pub draw_packet: VfxDrawPacket,
    /// The vertices of the billboard quads.
    pub vertices: Vec<VfxVertex>,
}

impl ParticlePacket {
    /// The number of LIVE particles the packet draws.
    pub fn count(&self) -> usize {
        self.particles.iter().filter(|p| p.is_alive()).count()
    }
}

/// Build the draw packet for a set of particles.
///
/// The vertices are the billboard corners of each particle, in the stable
/// particle order, so the packet is byte-identical for identical state.
pub fn build_packet(emitter_id: u64, particles: &[Particle]) -> ParticlePacket {
    let mut vertices = Vec::with_capacity(particles.len() * 4);
    for p in particles.iter().filter(|p| p.is_alive()) {
        let half = p.size * 0.5;
        let (x, y) = (p.position.x, p.position.y);
        // A quad: bottom-left, bottom-right, top-right, top-left.
        vertices.push(VfxVertex::new(
            DVec2::new(x - half, y - half),
            p.color,
            p.size as f32,
        ));
        vertices.push(VfxVertex::new(
            DVec2::new(x + half, y - half),
            p.color,
            p.size as f32,
        ));
        vertices.push(VfxVertex::new(
            DVec2::new(x + half, y + half),
            p.color,
            p.size as f32,
        ));
        vertices.push(VfxVertex::new(
            DVec2::new(x - half, y + half),
            p.color,
            p.size as f32,
        ));
    }
    let draw_packet =
        VfxDrawPacket::new(vertices.len() as u32, 0, 0, 0, VfxEffectType::Particle as u32);
    ParticlePacket { emitter_id, particles: particles.to_vec(), draw_packet, vertices }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::integration::Particle;

    fn particle(id: u64, alive: bool) -> Particle {
        Particle {
            id,
            position: DVec2::new(1.0, 2.0),
            velocity: DVec2::ZERO,
            age: if alive { 0.0 } else { 5.0 },
            life: 1.0,
            size: 4.0,
            color: [1.0, 1.0, 1.0, 1.0],
        }
    }

    #[test]
    fn each_particle_contributes_four_vertices() {
        let particles = vec![particle(0, true), particle(1, true)];
        let packet = build_packet(7, &particles);
        assert_eq!(packet.vertices.len(), 8);
        assert_eq!(packet.draw_packet.vertex_count, 8);
        assert_eq!(packet.draw_packet.effect_type, VfxEffectType::Particle as u32);
    }

    #[test]
    fn dead_particles_contribute_nothing() {
        let particles = vec![particle(0, true), particle(1, false)];
        let packet = build_packet(7, &particles);
        assert_eq!(packet.vertices.len(), 4);
        assert_eq!(packet.count(), 1);
    }

    #[test]
    fn the_packet_is_reproducible() {
        let particles = vec![particle(0, true), particle(1, true)];
        let a = build_packet(7, &particles);
        let b = build_packet(7, &particles);
        assert_eq!(a.vertices, b.vertices);
        assert_eq!(a.draw_packet, b.draw_packet);
    }
}
