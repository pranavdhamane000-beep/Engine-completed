//! Particle system (spec §29 Algorithms).
//!
//! Emitter-based particles with deterministic emission, integration and
//! stable draw packet generation. All particle state is derived from the
//! authored emitter parameters and the simulation time — no wall-clock, no
//! mutable RNG.
//!
//! The system is split per the spec's file list:
//! - [`presets`] — the authored preset parameters and the built-in library.
//! - [`emitter`] — the emitter, the spawn streams and the emission carrier.
//! - [`integration`] — the fixed-order motion and the stable compaction.
//! - [`packet`] — the POD draw packet the renderer consumes.

pub mod emitter;
pub mod integration;
pub mod packet;
pub mod presets;

pub use emitter::{
    spawn_attributes, spawn_draw, spawn_frame, spawn_key, Emitter, SpawnAttributes,
    SpawnLabel, SPAWN_STREAM_DOMAIN,
};
pub use integration::{alive_count, compact_dead, integrate_particles, Particle};
pub use packet::{build_packet, ParticlePacket};
pub use presets::{builtin_presets, ParticlePreset};

use crate::error::VfxResult;
use anim_core::FramePos;
use glam::DVec2;

/// The result of one emitter step.
#[derive(Debug, Clone, PartialEq)]
pub struct EmitterStep {
    /// The number of particles spawned this step.
    pub spawned: u32,
    /// The particles that died this step.
    pub died: usize,
}

/// Step an emitter by one simulation step.
///
/// The step spawns the accumulated particles, integrates the live ones and
/// compacts the dead ones. The result is a pure function of the emitter
/// state and the step size.
pub fn step_emitter(
    emitter: &mut Emitter,
    particles: &mut Vec<Particle>,
    dt: f64,
    burst: u32,
) -> VfxResult<EmitterStep> {
    emitter.validate()?;

    let count = emitter.accumulate(dt, burst);
    for _ in 0..count {
        let ordinal = emitter.spawned;
        let attributes = spawn_attributes(emitter, ordinal, 0.0);
        particles.push(Particle {
            id: ordinal,
            position: attributes.position,
            velocity: attributes.velocity,
            age: 0.0,
            life: attributes.life,
            size: attributes.size,
            color: attributes.color,
        });
        emitter.spawned += 1;
    }

    // The capacity limit truncates the emission DETERMINISTICALLY.
    if particles.len() > emitter.preset.max_particles {
        let excess = particles.len() - emitter.preset.max_particles;
        particles.truncate(emitter.preset.max_particles);
        emitter.spawned += excess as u64;
    }

    integrate_particles(particles, &emitter.preset, dt);
    let died = compact_dead(particles);

    Ok(EmitterStep { spawned: count, died })
}

/// Sample the particles of an emitter for a frame without stepping it.
///
/// This is the read-only path used by the renderer and the export.
pub fn sample_particles(
    emitter: &Emitter,
    particles: &[Particle],
    frame: FramePos,
) -> VfxResult<ParticlePacket> {
    emitter.validate()?;
    let _ = frame;
    Ok(build_packet(emitter.id, particles))
}

/// The world position of an emitter at a frame.
pub fn emitter_position(emitter: &Emitter, _frame: FramePos) -> DVec2 {
    emitter.position
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitter() -> Emitter {
        Emitter::new(1, DVec2::new(10.0, 0.0), ParticlePreset::default())
    }

    #[test]
    fn stepping_the_emitter_spawns_particles() {
        let mut e = emitter();
        let mut particles = Vec::new();
        let step = step_emitter(&mut e, &mut particles, 1.0 / 60.0, 0).unwrap();
        assert!(step.spawned >= 1);
        assert!(!particles.is_empty());
    }

    #[test]
    fn the_particle_state_is_reproducible() {
        let run = || {
            let mut e = emitter();
            let mut particles = Vec::new();
            for _ in 0..60 {
                step_emitter(&mut e, &mut particles, 1.0 / 60.0, 0).unwrap();
            }
            particles
        };
        let a = run();
        let b = run();
        assert_eq!(a, b);
    }

    #[test]
    fn the_capacity_limit_truncates_deterministically() {
        let preset = ParticlePreset { max_particles: 4, ..ParticlePreset::default() };
        let mut e = Emitter::new(1, DVec2::ZERO, preset);
        let mut particles = Vec::new();
        for _ in 0..20 {
            step_emitter(&mut e, &mut particles, 1.0 / 60.0, 0).unwrap();
        }
        assert!(particles.len() <= 4);
    }

    #[test]
    fn the_packet_is_stable() {
        let mut e = emitter();
        let mut particles = Vec::new();
        step_emitter(&mut e, &mut particles, 1.0 / 60.0, 0).unwrap();
        let a = sample_particles(&e, &particles, FramePos::from_f64(1.0)).unwrap();
        let b = sample_particles(&e, &particles, FramePos::from_f64(1.0)).unwrap();
        assert_eq!(a.draw_packet, b.draw_packet);
    }
}
