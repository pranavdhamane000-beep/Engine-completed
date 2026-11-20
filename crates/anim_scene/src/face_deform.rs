//! The face-deform DRAW PACKET: what the solved face moved, per part, this
//! frame (spec §41 line 2461's renderer half, ADR-0031).
//!
//! The type lives here, in the scene layer, for the same directional reason
//! ADR-0029 gave for cel publication: `anim_render` depends on `anim_scene`
//! and must NEVER solve the face (spec §47 prohibits solvers in render —
//! it "consumes solutions and draw packets"), while `anim_character` computes
//! the deform next to the solver that produced the weights. A plain-data
//! packet is the only shape both sides can name without a forbidden edge.
//!
//! Identity is a first-class value: an empty or all-identity packet must
//! leave a `RenderFrame` byte-for-byte unchanged, and that property — not a
//! promise — is what keeps every existing golden valid when this rides the
//! production loop (draw_bones asserts it; the certified fixtures carry no
//! face at all).

use anim_core::NodeId;
use std::collections::BTreeMap;

/// Bumped only when the zone table or the composition order changes, so a
/// digest or a review note can name which deform model produced it.
pub const FACE_DEFORM_PACKET_VERSION: u32 = 1;

/// One part's displacement for one frame, in normalized scene units applied
/// as a world-space offset with a local scale (ADR-0031 D2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartDeform {
    /// World-space XY offset.
    pub translation: [f32; 2],
    /// Per-axis scale multiplier; `1.0` is unchanged.
    pub scale: [f32; 2],
}

impl Default for PartDeform {
    /// Hand-written on purpose: a derived Default would give `scale: [0.0,
    /// 0.0]` — a zeroed quad, not an identity — which is exactly the silent
    /// mute ADR-0017 D6 caught for face amplitudes.
    fn default() -> Self {
        Self { translation: [0.0, 0.0], scale: [1.0, 1.0] }
    }
}

impl PartDeform {
    /// The do-nothing deform.
    pub fn is_identity(&self) -> bool {
        self.translation == [0.0, 0.0] && self.scale == [1.0, 1.0]
    }
}

/// Per-frame deform for every bound face part, keyed by node.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceDeformPacket {
    /// The deform model version this packet was built under.
    pub version: u32,
    /// `BTreeMap` so iteration order — and therefore any draw consequence —
    /// is a function of node identity, not of argument order (the same
    /// determinism rule as the cel library and the atlas packer).
    pub parts: BTreeMap<NodeId, PartDeform>,
}

impl Default for FaceDeformPacket {
    fn default() -> Self {
        Self { version: FACE_DEFORM_PACKET_VERSION, parts: BTreeMap::new() }
    }
}

impl FaceDeformPacket {
    /// Whether applying this packet cannot change a frame at all.
    pub fn is_identity(&self) -> bool {
        self.parts.values().all(PartDeform::is_identity)
    }
}
