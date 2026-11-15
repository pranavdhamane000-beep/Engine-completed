//! Secondary motion ribbon pass plan (spec §29, WP14).
//!
//! Maps secondary chains and sword trails into ribbon buckets for the
//! arena. Chains draw OVER (premultiplied, cloth-like) with the
//! `chain_ribbon.wgsl` shader into bucket 1.

use crate::gpu_arena::VfxBucket;
use anim_vfx::gpu_abi::{VfxDrawPacket, VfxEffectType, VfxVertex};
use anim_vfx::stylized::SwordTrail;
use glam::DVec2;

/// The ribbon draw bucket.
pub const RIBBON_BUCKET: u16 = 1;

/// The chain ribbon shader key.
pub const RIBBON_SHADER: u16 = 1;

/// Over blend (premultiplied) — cloth and hair read as solid geometry.
pub const BLEND_OVER: u16 = 0;

/// The WGSL source of the ribbon pass.
pub const SHADER_CHAIN_RIBBON: &str = include_str!("../shaders/chain_ribbon.wgsl");

/// The vertices of a sword-trail ribbon, in the trail's point order.
///
/// Each point contributes a quad pair (two triangles expanded CPU-side as
/// four vertices: two edge vertices duplicated for the strip).
pub fn ribbon_vertices(trail: &SwordTrail) -> Vec<VfxVertex> {
    let pairs = trail.ribbon_vertices();
    let mut out = Vec::with_capacity(pairs.len() * 2);
    for (i, (left, right)) in pairs.iter().enumerate() {
        // A sample WITHOUT an authored opacity emits NO quad. The
        // pre-fix unwrap_or(0.0) emitted invisible vertices, making
        // short opacity arrays look like authored transparency
        // (ADR-0022 T2.f item 24).
        let Some(&opacity) = trail.opacities.get(i) else { continue };
        let alpha = opacity as f32;
        let color = [1.0, 1.0, 1.0, alpha];
        out.push(VfxVertex::new(*left, color, 1.0));
        out.push(VfxVertex::new(*right, color, 1.0));
    }
    out
}

/// The vertices of a chain ribbon from the chain node positions.
///
/// Each consecutive node pair forms one ribbon segment; the width comes
/// from the chain radius. This consumes the SIM's resolved chain state —
/// the render side never mutates it.
pub fn chain_vertices(positions: &[DVec2], radius: f64, opacity: f64) -> Vec<VfxVertex> {
    let mut out = Vec::with_capacity(positions.len() * 2);
    for (i, pos) in positions.iter().enumerate() {
        let next = positions.get(i + 1).copied().unwrap_or(*pos);
        let prev = positions
            .get(i.saturating_sub(1).min(positions.len() - 1))
            .copied()
            .unwrap_or(*pos);
        let dir = next - prev;
        let normal = if dir.length_squared() > f64::EPSILON {
            DVec2::new(-dir.y, dir.x).normalize()
        } else {
            DVec2::Y
        };
        let half = radius * 0.5;
        let color = [1.0, 1.0, 1.0, opacity as f32];
        out.push(VfxVertex::new(*pos - normal * half, color, radius as f32));
        out.push(VfxVertex::new(*pos + normal * half, color, radius as f32));
    }
    out
}

/// Build the ribbon bucket for one chain.
///
/// `chain_id` is informational — the bucket's sort key comes from the
/// caller so ribbon ordering matches the sim's canonical chain order.
pub fn ribbon_bucket(
    _chain_id: u64,
    vertices: Vec<VfxVertex>,
    sort_key: u128,
) -> VfxBucket {
    VfxBucket::new(
        VfxDrawPacket::new(
            vertices.len() as u32,
            0,
            0,
            0,
            VfxEffectType::SwordTrail as u32,
        ),
        RIBBON_BUCKET,
        RIBBON_SHADER,
        BLEND_OVER,
        sort_key,
        vertices,
    )
}

/// Build the ribbon buckets for a frame.
///
/// The sort keys are the chain ids, so the arena order matches the sim's
/// canonical chain order.
pub fn ribbon_buckets(entries: &[(u64, Vec<VfxVertex>)]) -> Vec<VfxBucket> {
    let mut ordered: Vec<&(u64, Vec<VfxVertex>)> = entries.iter().collect();
    ordered.sort_by_key(|(id, _)| *id);
    ordered
        .iter()
        .map(|(id, verts)| ribbon_bucket(*id, verts.clone(), *id as u128))
        .collect()
}

/// Pack the ribbon buckets into the arena.
pub fn pack_ribbons(
    entries: &[(u64, Vec<VfxVertex>)],
) -> crate::gpu_arena::RenderArenaResult {
    crate::gpu_arena::pack_packets(&ribbon_buckets(entries))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::FramePos;

    #[test]
    fn the_trail_vertices_are_stable() {
        let mut trail = SwordTrail::empty(FramePos::from_f64(0.0));
        trail.push(DVec2::ZERO, 4.0, 1.0, FramePos::from_f64(0.0));
        trail.push(DVec2::X, 4.0, 0.5, FramePos::from_f64(1.0));
        let a = ribbon_vertices(&trail);
        let b = ribbon_vertices(&trail);
        assert_eq!(a, b);
        assert_eq!(a.len(), 4);
        // The second point carries its own opacity.
        assert!((a[2].color[3] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_chain_vertices_pair_each_node() {
        let positions = vec![DVec2::ZERO, DVec2::new(1.0, 0.0), DVec2::new(2.0, 0.0)];
        let verts = chain_vertices(&positions, 0.2, 1.0);
        assert_eq!(verts.len(), 6);
        // The colors carry the opacity.
        assert!((verts[0].color[3] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_ribbon_buckets_are_ordered_by_chain() {
        let entries = vec![
            (9u64, vec![VfxVertex::new(DVec2::ZERO, [1.0; 4], 1.0)]),
            (2u64, vec![VfxVertex::new(DVec2::ONE, [1.0; 4], 1.0)]),
        ];
        let buckets = ribbon_buckets(&entries);
        assert_eq!(buckets[0].sort_key, 2);
        assert_eq!(buckets[1].sort_key, 9);
    }

    #[test]
    fn the_shader_declares_the_vfx_vertex_layout() {
        assert!(SHADER_CHAIN_RIBBON.contains("position: vec2<f32>"));
        assert!(SHADER_CHAIN_RIBBON.contains("color: vec4<f32>"));
    }
}

#[cfg(test)]
mod ribbon_truth_tests {
    use super::*;
    use anim_core::{FramePos, Rational};
    use anim_vfx::stylized::sword_trail::SwordTrail;
    use glam::DVec2;

    #[test]
    fn missing_opacities_drop_quads_instead_of_fabricating_transparency() {
        // 3 points, 1 authored opacity: the pre-fix builder emitted 6
        // vertices, 4 of them with a FABRICATED alpha of 0.0. The
        // honest output contains only the authored quad.
        let trail = SwordTrail {
            points: vec![DVec2::new(0.0, 0.0), DVec2::new(1.0, 0.0), DVec2::new(2.0, 0.0)],
            widths: vec![0.2, 0.2, 0.2],
            opacities: vec![0.8],
            frame: FramePos::new(0, Rational::zero()).unwrap(),
        };
        let verts = ribbon_vertices(&trail);
        assert_eq!(
            verts.len(),
            2,
            "one authored opacity must yield one quad (2 vertices), not three quads"
        );
        assert!(
            (verts[0].color[3] - 0.8).abs() < 1e-6,
            "the authored alpha must pass through, got {}",
            verts[0].color[3]
        );
    }
}
