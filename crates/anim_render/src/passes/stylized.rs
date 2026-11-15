//! Stylized effect pass plan (spec §29, WP14).
//!
//! Maps the stylized anime effects — impact flashes, shockwaves, speed
//! lines, smears — into buckets for the arena. Stylized effects draw into
//! bucket 2 with per-effect shader keys.

use crate::gpu_arena::VfxBucket;
use anim_vfx::gpu_abi::{VfxDrawPacket, VfxEffectType, VfxVertex};
use anim_vfx::stylized::{ImpactFlash, ShakeWave, Smear, SpeedLineCamera, SpeedLines};
use glam::DVec2;

/// The stylized draw bucket.
pub const STYLIZED_BUCKET: u16 = 2;

/// Shader keys per stylized effect (pinned).
pub const SHADER_SWORD_TRAIL: u16 = 1;
pub const SHADER_IMPACT_FLASH: u16 = 2;
pub const SHADER_SPEED_LINES: u16 = 3;
pub const SHADER_SHOCKWAVE: u16 = 4;
pub const SHADER_SMEAR: u16 = 5;

/// Over blend (premultiplied).
pub const BLEND_OVER: u16 = 0;
/// Additive premultiplied blend (glows).
pub const BLEND_ADDITIVE: u16 = 1;

/// The WGSL sources of the stylized passes.
pub const SHADER_SPEED_LINES_WGSL: &str = include_str!("../shaders/speed_lines.wgsl");
pub const SHADER_SHOCKWAVE_WGSL: &str = include_str!("../shaders/shockwave.wgsl");

/// A queued stylized effect for one frame.
#[derive(Debug, Clone, PartialEq)]
pub enum StylizedEffect {
    /// A layered contact burst.
    ImpactFlash(ImpactFlash),
    /// An expanding ring.
    Shockwave(ShakeWave),
    /// Radial camera-facing lines.
    SpeedLines(SpeedLines, SpeedLineCamera),
    /// A motion-blurred afterimage.
    Smear(Smear),
}

impl StylizedEffect {
    /// The effect's bucket key (the priority — higher wins).
    /// Canonical variant order for tie-breaking equal sort keys.
    pub fn discriminant(&self) -> u8 {
        match self {
            StylizedEffect::ImpactFlash(_) => 0,
            StylizedEffect::Shockwave(_) => 1,
            StylizedEffect::SpeedLines(_, _) => 2,
            StylizedEffect::Smear(_) => 3,
        }
    }

    pub fn sort_key(&self) -> u128 {
        match self {
            StylizedEffect::ImpactFlash(f) => f.frame.to_f64() as u128,
            StylizedEffect::Shockwave(w) => w.frame.to_f64() as u128,
            StylizedEffect::SpeedLines(l, _) => l.frame.to_f64() as u128,
            StylizedEffect::Smear(s) => s.frame.to_f64() as u128,
        }
    }

    /// The shader key and blend of the effect.
    pub fn shader_and_blend(&self) -> (u16, u16) {
        match self {
            StylizedEffect::ImpactFlash(_) => (SHADER_IMPACT_FLASH, BLEND_ADDITIVE),
            StylizedEffect::Shockwave(_) => (SHADER_SHOCKWAVE, BLEND_ADDITIVE),
            StylizedEffect::SpeedLines(_, _) => (SHADER_SPEED_LINES, BLEND_OVER),
            StylizedEffect::Smear(_) => (SHADER_SMEAR, BLEND_OVER),
        }
    }

    /// The effect type identifier.
    pub fn effect_type(&self) -> VfxEffectType {
        match self {
            StylizedEffect::ImpactFlash(_) => VfxEffectType::ImpactFlash,
            StylizedEffect::Shockwave(_) => VfxEffectType::ShakeWave,
            StylizedEffect::SpeedLines(_, _) => VfxEffectType::SpeedLines,
            StylizedEffect::Smear(_) => VfxEffectType::Smear,
        }
    }
}

/// The vertices of one stylized effect at a frame.
///
/// Each effect resolves its geometry analytically — the plan is a pure
/// function of the effect state and the frame.
pub fn stylized_vertices(
    effect: &StylizedEffect,
    at: anim_core::FramePos,
) -> Vec<VfxVertex> {
    match effect {
        StylizedEffect::ImpactFlash(flash) => {
            let radius = flash.radius_at(at);
            let intensity = flash.total_intensity(at) as f32;
            let color = [1.0, 0.9, 0.7, intensity];
            anim_vfx::stylized::ring_vertices(flash.position, radius, color, 16)
        }
        StylizedEffect::Shockwave(wave) => {
            let radius = wave.radius_at(at);
            let intensity = wave.intensity_at(at) as f32;
            let color = [0.9, 0.95, 1.0, intensity];
            anim_vfx::stylized::ring_vertices(wave.position, radius, color, 24)
        }
        StylizedEffect::SpeedLines(lines, camera) => {
            let angles = lines.line_angles(camera, at.to_f64() as u64);
            let mut out = Vec::with_capacity(angles.len() * 4);
            for angle in angles {
                let (start, end) = anim_vfx::stylized::line_endpoints(
                    camera.subject_center,
                    camera.subject_half_extents,
                    angle,
                    lines.length,
                );
                let color = [1.0, 1.0, 1.0, 0.5];
                // A thin quad: two edge vertices per endpoint.
                let dir = (start - end).normalize_or_zero();
                let normal = DVec2::new(-dir.y, dir.x);
                for (a, b) in [(start, end), (end, start)] {
                    out.push(VfxVertex::new(a - normal * 0.5, color, 1.0));
                    out.push(VfxVertex::new(b + normal * 0.5, color, 1.0));
                }
            }
            out
        }
        StylizedEffect::Smear(smear) => {
            // A stretched quad along the smear direction.
            let dir = smear.direction.normalize_or_zero();
            let normal = DVec2::new(-dir.y, dir.x);
            let half_len = smear.length * 0.5;
            let half_width = 0.5;
            let center = smear.position;
            let corners = [
                center - dir * half_len - normal * half_width,
                center + dir * half_len - normal * half_width,
                center + dir * half_len + normal * half_width,
                center - dir * half_len + normal * half_width,
            ];
            let color = [1.0, 1.0, 1.0, smear.opacity as f32];
            corners.iter().map(|c| VfxVertex::new(*c, color, 1.0)).collect()
        }
    }
}

/// Build the stylized bucket for one effect.
pub fn stylized_bucket(effect: &StylizedEffect, at: anim_core::FramePos) -> VfxBucket {
    let vertices = stylized_vertices(effect, at);
    let (shader, blend) = effect.shader_and_blend();
    VfxBucket::new(
        VfxDrawPacket::new(vertices.len() as u32, 0, 0, 0, effect.effect_type() as u32),
        STYLIZED_BUCKET,
        shader,
        blend,
        effect.sort_key(),
        vertices,
    )
}

/// Build the stylized buckets for a frame.
///
/// Ordered by sort key with a VARIANT tie-break: equal keys (very
/// possible - the key truncates the frame to integer seconds) no
/// longer depend on the queue's insertion order. The pre-fix
/// doc claimed "stable regardless of queue order" while a plain
/// sort_by_key on tied inputs preserved EXACTLY that order
/// (ADR-0022 T2.f item 24).
pub fn stylized_buckets(
    effects: &[StylizedEffect],
    at: anim_core::FramePos,
) -> Vec<VfxBucket> {
    let mut ordered: Vec<&StylizedEffect> = effects.iter().collect();
    ordered.sort_by(|a, b| {
        a.sort_key()
            .cmp(&b.sort_key())
            .then_with(|| a.discriminant().cmp(&b.discriminant()))
    });
    ordered.iter().map(|e| stylized_bucket(e, at)).collect()
}

/// Pack the stylized buckets into the arena.
pub fn pack_stylized(
    effects: &[StylizedEffect],
    at: anim_core::FramePos,
) -> crate::gpu_arena::RenderArenaResult {
    crate::gpu_arena::pack_packets(&stylized_buckets(effects, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::FramePos;
    use glam::DVec2;

    #[test]
    fn the_flash_resolves_an_expanding_ring() {
        let flash = ImpactFlash::new(DVec2::ZERO, 10.0, 1.0, FramePos::from_f64(0.0));
        let verts =
            stylized_vertices(&StylizedEffect::ImpactFlash(flash), FramePos::from_f64(0.0));
        assert!(!verts.is_empty());
        // The ring is center + edge pairs.
        assert_eq!(verts.len() % 2, 0);
    }

    #[test]
    fn the_stylized_buckets_are_ordered_by_key() {
        let early = StylizedEffect::ImpactFlash(ImpactFlash::new(
            DVec2::ZERO,
            5.0,
            1.0,
            FramePos::from_f64(10.0),
        ));
        let late = StylizedEffect::ImpactFlash(ImpactFlash::new(
            DVec2::ZERO,
            5.0,
            1.0,
            FramePos::from_f64(20.0),
        ));
        let buckets = stylized_buckets(&[late, early], FramePos::from_f64(12.0));
        assert_eq!(buckets[0].sort_key, 10);
        assert_eq!(buckets[1].sort_key, 20);
    }

    #[test]
    fn each_effect_has_its_own_shader() {
        let flash = StylizedEffect::ImpactFlash(ImpactFlash::new(
            DVec2::ZERO,
            5.0,
            1.0,
            FramePos::from_f64(0.0),
        ));
        let wave = StylizedEffect::Shockwave(ShakeWave::new(
            DVec2::ZERO,
            5.0,
            50.0,
            1.0,
            FramePos::from_f64(0.0),
        ));
        assert_eq!(flash.shader_and_blend().0, SHADER_IMPACT_FLASH);
        assert_eq!(wave.shader_and_blend().0, SHADER_SHOCKWAVE);
        // Glows are additive; lines are over.
        assert_eq!(flash.shader_and_blend().1, BLEND_ADDITIVE);
    }

    #[test]
    fn the_speed_line_and_shockwave_shaders_declare_the_layout() {
        assert!(SHADER_SPEED_LINES_WGSL.contains("position: vec2<f32>"));
        assert!(SHADER_SHOCKWAVE_WGSL.contains("color: vec4<f32>"));
    }
}

#[cfg(test)]
mod stylized_truth_tests {
    use super::*;
    use anim_core::{FramePos, Rational};

    fn flash() -> StylizedEffect {
        StylizedEffect::ImpactFlash(anim_vfx::stylized::impact_flash::ImpactFlash {
            position: glam::DVec2::ZERO,
            radius: 1.0,
            intensity: 1.0,
            frame: FramePos::new(24, Rational::zero()).unwrap(),
        })
    }

    fn shockwave() -> StylizedEffect {
        StylizedEffect::Shockwave(anim_vfx::stylized::shockwave::ShakeWave {
            position: glam::DVec2::ZERO,
            radius: 2.0,
            max_radius: 8.0,
            intensity: 1.0,
            frame: FramePos::new(24, Rational::zero()).unwrap(),
        })
    }

    #[test]
    fn equal_sort_keys_tie_break_by_variant_not_queue_order() {
        // Both effects land on the SAME integer-second sort key. The
        // pre-fix sort_by_key preserved queue order for ties while the
        // doc claimed order-independence.
        let q_a = vec![shockwave(), flash()];
        let q_b = vec![flash(), shockwave()];
        let at = FramePos::new(24, Rational::zero()).unwrap();
        let a = stylized_buckets(&q_a, at);
        let b = stylized_buckets(&q_b, at);
        assert_eq!(a.len(), b.len(), "both queues must produce the SAME bucket sequence");
        let same =
            a.iter().zip(b.iter()).all(|(x, y)| format!("{x:?}") == format!("{y:?}"));
        assert!(same, "tied buckets must be canonically ordered, not queue-ordered");
    }
}
