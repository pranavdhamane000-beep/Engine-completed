//! GPU arena packing for VFX draw packets (spec §29).
//!
//! Deterministic bucket ordering and arena packing: packets are ordered by
//! `(bucket, sort_key)`, their vertices are packed into one contiguous
//! vertex arena, and each packet records its vertex range.
//!
//! The CPU-side arena never allocates wgpu resources — upload is the GPU
//! half's job (cross-WP integration). The layout constants here are tested
//! EXACTLY against the WGSL layout (spec §29 Validation).

use anim_vfx::gpu_abi::{VfxDrawPacket, VfxVertex};

/// The stride of a [`VfxVertex`] in the arena, in bytes.
///
/// WGSL layout (each VFX shader):
///   position: vec2<f32>  @offset 0
///   color:    vec4<f32>  @offset 8
///   size:     f32        @offset 24
///   pad:      f32        @offset 28
///   TOTAL 32 bytes.
pub const VERTEX_STRIDE_BYTES: usize = 32;

/// A draw packet plus its render-side ordering fields (spec §29
/// DrawPacket: bucket, vertex range, shader, blend, sort key).
#[derive(Debug, Clone, PartialEq)]
pub struct VfxBucket {
    /// The POD packet (vertex/index counts and offsets, effect type).
    pub packet: VfxDrawPacket,
    /// The draw bucket. Lower buckets draw first.
    pub bucket: u16,
    /// The shader key (the WGSL entry the GPU half selects).
    pub shader: u16,
    /// The blend mode selector.
    pub blend: u16,
    /// The stable sort key within the bucket.
    pub sort_key: u128,
    /// The packet's vertices.
    pub vertices: Vec<VfxVertex>,
}

impl VfxBucket {
    /// A bucket from a packet and its vertices.
    pub fn new(
        packet: VfxDrawPacket,
        bucket: u16,
        shader: u16,
        blend: u16,
        sort_key: u128,
        vertices: Vec<VfxVertex>,
    ) -> Self {
        Self { packet, bucket, shader, blend, sort_key, vertices }
    }
}

/// A packet's position in the packed arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaRange {
    /// The arena vertex offset of the packet's first vertex.
    pub vertex_start: u32,
    /// The number of vertices the packet contributes.
    pub vertex_count: u32,
}

/// One packed packet in the arena.
#[derive(Debug, Clone, PartialEq)]
pub struct PackedPacket {
    /// The packet's draw parameters (bucket, shader, blend, sort key).
    pub source_bucket: u16,
    pub shader: u16,
    pub blend: u16,
    pub sort_key: u128,
    /// The POD packet (effect type etc.).
    pub packet: VfxDrawPacket,
    /// The packet's arena range.
    pub range: ArenaRange,
}

/// The packed VFX arena for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct VfxArena {
    /// The packets in the canonical `(bucket, sort_key)` order.
    pub packets: Vec<PackedPacket>,
    /// The packed vertex arena, in the same order.
    pub vertices: Vec<VfxVertex>,
    /// The buckets that appeared, in ascending order (deduplicated).
    pub buckets: Vec<u16>,
}

impl VfxArena {
    /// The number of packed vertices.
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// The packed size in bytes.
    pub fn byte_size(&self) -> usize {
        self.vertices.len() * VERTEX_STRIDE_BYTES
    }
}

/// The arena packing error.
#[derive(Debug, Clone, PartialEq)]
pub enum ArenaError {
    /// Two packets share a (bucket, sort_key) pair — the draw order would
    /// be ambiguous.
    DuplicateSortKey { bucket: u16, sort_key: u128 },
}

/// The arena packing result.
pub type RenderArenaResult = Result<VfxArena, ArenaError>;

/// Pack draw packets into the deterministic arena.
///
/// The ordering is `(bucket, sort_key)` — the plan NEVER depends on the
/// order the packets were produced in. Packets with zero vertices are
/// dropped (they draw nothing); their draw parameters would otherwise
/// create empty ranges.
pub fn pack_packets(buckets: &[VfxBucket]) -> Result<VfxArena, ArenaError> {
    let mut indexed: Vec<&VfxBucket> = buckets.iter().collect();
    indexed.sort_by_key(|b| (b.bucket, b.sort_key));

    // Duplicate (bucket, sort_key) pairs are ambiguous — reject.
    for w in indexed.windows(2) {
        let a = (w[0].bucket, w[0].sort_key);
        let b = (w[1].bucket, w[1].sort_key);
        if a == b {
            return Err(ArenaError::DuplicateSortKey { bucket: a.0, sort_key: a.1 });
        }
    }

    let mut out_packets = Vec::with_capacity(indexed.len());
    let mut out_vertices = Vec::new();
    let mut seen_buckets: Vec<u16> = Vec::new();
    for bucket in indexed {
        if bucket.vertices.is_empty() {
            continue;
        }
        let vertex_start = out_vertices.len() as u32;
        out_vertices.extend_from_slice(&bucket.vertices);
        if seen_buckets.last() != Some(&bucket.bucket) {
            seen_buckets.push(bucket.bucket);
        }
        out_packets.push(PackedPacket {
            source_bucket: bucket.bucket,
            shader: bucket.shader,
            blend: bucket.blend,
            sort_key: bucket.sort_key,
            packet: bucket.packet,
            range: ArenaRange { vertex_start, vertex_count: bucket.vertices.len() as u32 },
        });
    }
    Ok(VfxArena { packets: out_packets, vertices: out_vertices, buckets: seen_buckets })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_vfx::gpu_abi::VfxEffectType;

    fn packet(vertex_count: u32, effect: VfxEffectType) -> VfxDrawPacket {
        VfxDrawPacket::new(vertex_count, 0, 0, 0, effect as u32)
    }

    fn vertex(x: f64) -> VfxVertex {
        VfxVertex::new(glam::DVec2::new(x, x), [1.0; 4], 4.0)
    }

    #[test]
    fn the_vertex_stride_matches_the_wgsl_layout() {
        // WGSL: vec2<f32> + vec4<f32> + f32 + f32 pad = 32 bytes.
        assert_eq!(
            std::mem::size_of::<VfxVertex>(),
            VERTEX_STRIDE_BYTES,
            "VfxVertex must be exactly {VERTEX_STRIDE_BYTES} bytes to match the WGSL layout"
        );
        // The alignment must divide the stride cleanly (no implicit pad
        // between array elements in the storage buffer).
        assert_eq!(
            VERTEX_STRIDE_BYTES % std::mem::align_of::<VfxVertex>(),
            0,
            "the WGSL array stride must be a multiple of the element alignment"
        );
    }

    #[test]
    fn the_vertex_field_offsets_match_the_wgsl_layout() {
        // position: vec2<f32> @0, color: vec4<f32> @8, size: f32 @24,
        // pad: f32 @28.
        assert_eq!(std::mem::offset_of!(VfxVertex, position), 0);
        assert_eq!(std::mem::offset_of!(VfxVertex, color), 8);
        assert_eq!(std::mem::offset_of!(VfxVertex, size), 24);
        assert_eq!(std::mem::offset_of!(VfxVertex, _pad), 28);
    }

    #[test]
    fn the_arena_orders_by_bucket_then_sort_key() {
        let arena = pack_packets(&[
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                1,
                0,
                0,
                9,
                vec![vertex(1.0)],
            ),
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                0,
                0,
                0,
                5,
                vec![vertex(2.0)],
            ),
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                1,
                0,
                0,
                2,
                vec![vertex(3.0)],
            ),
        ])
        .unwrap();
        // (0,5), (1,2), (1,9).
        assert_eq!(arena.packets[0].source_bucket, 0);
        assert_eq!(arena.packets[1].sort_key, 2);
        assert_eq!(arena.packets[2].sort_key, 9);
        // The arena ranges are contiguous.
        assert_eq!(arena.packets[0].range.vertex_start, 0);
        assert_eq!(arena.packets[1].range.vertex_start, 1);
        assert_eq!(arena.packets[2].range.vertex_start, 2);
        assert_eq!(arena.vertex_count(), 3);
        assert_eq!(arena.byte_size(), 3 * VERTEX_STRIDE_BYTES);
    }

    #[test]
    fn the_arena_is_independent_of_production_order() {
        let a = pack_packets(&[
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                1,
                0,
                0,
                9,
                vec![vertex(1.0)],
            ),
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                0,
                0,
                0,
                5,
                vec![vertex(2.0)],
            ),
        ])
        .unwrap();
        let b = pack_packets(&[
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                0,
                0,
                0,
                5,
                vec![vertex(2.0)],
            ),
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                1,
                0,
                0,
                9,
                vec![vertex(1.0)],
            ),
        ])
        .unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn duplicate_sort_keys_are_rejected() {
        let err = pack_packets(&[
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                1,
                0,
                0,
                5,
                vec![vertex(1.0)],
            ),
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                1,
                0,
                0,
                5,
                vec![vertex(2.0)],
            ),
        ])
        .unwrap_err();
        assert_eq!(err, ArenaError::DuplicateSortKey { bucket: 1, sort_key: 5 });
    }

    #[test]
    fn empty_packets_are_dropped_and_buckets_are_recorded() {
        let arena = pack_packets(&[
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                3,
                0,
                0,
                1,
                vec![vertex(1.0)],
            ),
            VfxBucket::new(packet(0, VfxEffectType::Smear), 1, 0, 0, 2, vec![]),
            VfxBucket::new(
                packet(1, VfxEffectType::Particle),
                1,
                0,
                0,
                7,
                vec![vertex(2.0)],
            ),
        ])
        .unwrap();
        assert_eq!(arena.packets.len(), 2);
        assert_eq!(arena.buckets, vec![1, 3]);
    }
}
