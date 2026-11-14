//! anim_vfx — Secondary Motion and Cinematic VFX (spec §27, WP14).
//!
//! Implements spring-chain secondary motion and the cinematic VFX pipeline.
//! Supplies deterministic hair, cloth and accessory follow-through,
//! emitter-based particles, stylized anime effects, stable draw packets,
//! ordered HDR post effects and an extensible preset library.
//! All effects consume canonical character, weapon, contact and camera state
//! and produce render packets without mutating project data.
//!
//! Depends on anim_core, anim_scene, anim_sim, anim_camera view data and
//! anim_render only as a consumer. anim_sim/secondary must not depend on
//! anim_vfx, anim_camera or anim_render. anim_vfx may read simulation state
//! and emit POD draw packets but must not allocate wgpu resources.

#![deny(clippy::all)]
#![allow(clippy::multiple_crate_versions)]
#![allow(clippy::indexing_slicing)]

pub mod error;
pub mod gpu_abi;
pub mod particles;
pub mod post;
pub mod registry;
pub mod stylized;

pub use error::VfxError;
pub use gpu_abi::{VfxDrawPacket, VfxVertex};
pub use particles::{sample_particles, Emitter, ParticlePacket, ParticlePreset};
pub use post::{PostEffectOrder, PostEffectSpec};
pub use registry::VfxRegistry;
pub use stylized::{
    stylized_draw_packet, ImpactFlash, ShakeWave, Smear, SpeedLines, SwordTrail,
};

pub use anim_core::{FramePos, Rational};

/// Default secondary motion stiffness.
pub const DEFAULT_STIFFNESS: f64 = 0.85;

/// Default secondary motion damping.
pub const DEFAULT_DAMPING: f64 = 0.15;

/// Default particle emission rate (particles per second).
pub const DEFAULT_EMISSION_RATE: f64 = 60.0;

/// Default VFX fade duration in seconds.
pub const DEFAULT_FADE_SECONDS: f64 = 0.5;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_stiffness_is_valid() {
        assert!((0.0..=1.0).contains(&DEFAULT_STIFFNESS));
    }

    #[test]
    fn default_damping_is_valid() {
        assert!((0.0..=1.0).contains(&DEFAULT_DAMPING));
    }

    #[test]
    fn default_emission_rate_is_positive() {
        assert!((0.0..).contains(&DEFAULT_EMISSION_RATE));
    }
}
