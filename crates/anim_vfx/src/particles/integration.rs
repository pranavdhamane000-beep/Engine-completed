//! Particle integration and stable removal (spec §29 Particle motion).
//!
//! The motion order is FIXED: gravity, wind, drag, then collision. The
//! removal compaction is stable: dead particles are removed in index order
//! and the identity mapping stays reproducible.

use crate::particles::presets::ParticlePreset;
use glam::DVec2;

/// A single simulated particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    /// The stable identity of the particle (its spawn ordinal).
    pub id: u64,
    pub position: DVec2,
    pub velocity: DVec2,
    pub age: f64,
    pub life: f64,
    pub size: f64,
    pub color: [f32; 4],
}

impl Particle {
    /// Whether the particle is still alive.
    pub fn is_alive(&self) -> bool {
        self.age < self.life
    }

    /// The normalized age, 0..1.
    pub fn t(&self) -> f64 {
        if self.life <= 0.0 {
            1.0
        } else {
            (self.age / self.life).clamp(0.0, 1.0)
        }
    }
}

/// Integrate the live particles for one step.
///
/// The order is fixed: gravity, wind, drag. The colour and size follow the
/// authored gradient over the particle's normalized age.
pub fn integrate_particles(particles: &mut [Particle], preset: &ParticlePreset, dt: f64) {
    let dt = dt.max(0.0);
    let gravity = DVec2::new(preset.gravity[0] as f64, preset.gravity[1] as f64);
    let wind = DVec2::new(preset.wind[0] as f64, preset.wind[1] as f64);
    let drag_factor = preset.drag.powf(dt);

    for p in particles.iter_mut() {
        if !p.is_alive() {
            continue;
        }
        // 1. gravity
        p.velocity += gravity * dt;
        // 2. wind
        p.velocity += wind * dt;
        // 3. drag
        p.velocity *= drag_factor;
        // 4. integrate the position
        p.position += p.velocity * dt;
        // 5. age and the visual gradient
        p.age += dt;
        let t = p.t();
        p.size = preset.start_size + (preset.end_size - preset.start_size) * t;
        for (i, c) in p.color.iter_mut().enumerate() {
            *c = preset.start_color[i]
                + (preset.end_color[i] - preset.start_color[i]) * t as f32;
        }
    }
}

/// Remove the dead particles, keeping the order of the survivors.
///
/// The compaction is STABLE: the survivors keep their relative order and
/// their identities, so the identity mapping is reproducible.
pub fn compact_dead(particles: &mut Vec<Particle>) -> usize {
    let before = particles.len();
    particles.retain(|p| p.is_alive());
    before - particles.len()
}

/// The number of live particles.
pub fn alive_count(particles: &[Particle]) -> usize {
    particles.iter().filter(|p| p.is_alive()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn particle(id: u64) -> Particle {
        Particle {
            id,
            position: DVec2::ZERO,
            velocity: DVec2::new(0.0, 10.0),
            age: 0.0,
            life: 1.0,
            size: 4.0,
            color: [1.0, 1.0, 1.0, 1.0],
        }
    }

    #[test]
    fn gravity_accelerates_the_particle() {
        let preset = ParticlePreset::default();
        let mut particles = vec![particle(0)];
        integrate_particles(&mut particles, &preset, 1.0);
        // The motion order is gravity, wind, drag: (10 + 98) * 0.98.
        let expected = (10.0 + 98.0) * preset.drag;
        assert!((particles[0].velocity.y - expected).abs() < 1e-6);
    }

    #[test]
    fn the_removal_compaction_is_stable() {
        let mut particles = vec![particle(0), particle(1), particle(2), particle(3)];
        particles[1].age = 2.0; // dead
        particles[3].age = 2.0; // dead
        let removed = compact_dead(&mut particles);
        assert_eq!(removed, 2);
        assert_eq!(particles.len(), 2);
        // The survivors keep their order and identities.
        assert_eq!(particles[0].id, 0);
        assert_eq!(particles[1].id, 2);
    }

    #[test]
    fn the_alive_count_matches_the_compaction() {
        let mut particles = vec![particle(0), particle(1)];
        particles[0].age = 5.0;
        assert_eq!(alive_count(&particles), 1);
        compact_dead(&mut particles);
        assert_eq!(alive_count(&particles), 1);
    }

    #[test]
    fn the_size_follows_the_authored_gradient() {
        let preset =
            ParticlePreset { start_size: 10.0, end_size: 0.0, ..ParticlePreset::default() };
        let mut particles = vec![particle(0)];
        integrate_particles(&mut particles, &preset, 0.5);
        assert!((particles[0].size - 5.0).abs() < 1e-6);
    }
}
