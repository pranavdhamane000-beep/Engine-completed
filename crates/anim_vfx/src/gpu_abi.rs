//! VFX GPU ABI — POD draw packets shared with the renderer.
//!
//! These types are bytemuck Pod/Zeroable so they can be uploaded directly
//! to GPU buffers without serialization overhead.

use bytemuck::{Pod, Zeroable};
use glam::DVec2;

/// A POD vertex for VFX draw packets.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct VfxVertex {
    pub position: [f32; 2],
    pub color: [f32; 4],
    pub size: f32,
    pub _pad: f32,
}

impl VfxVertex {
    pub fn new(position: DVec2, color: [f32; 4], size: f32) -> Self {
        Self { position: [position.x as f32, position.y as f32], color, size, _pad: 0.0 }
    }
}

/// A POD draw packet emitted by VFX simulation for the renderer.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct VfxDrawPacket {
    pub vertex_count: u32,
    pub index_count: u32,
    pub vertex_offset: u32,
    pub index_offset: u32,
    pub effect_type: u32,
    pub _pad: u32,
}

impl VfxDrawPacket {
    pub fn new(
        vertex_count: u32,
        index_count: u32,
        vertex_offset: u32,
        index_offset: u32,
        effect_type: u32,
    ) -> Self {
        Self {
            vertex_count,
            index_count,
            vertex_offset,
            index_offset,
            effect_type,
            _pad: 0,
        }
    }
}

/// VFX effect type identifiers (matches WGSL effect_type uniform).
#[repr(u32)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VfxEffectType {
    #[default]
    Particle = 0,
    SwordTrail = 1,
    ImpactFlash = 2,
    SpeedLines = 3,
    ShakeWave = 4,
    Smear = 5,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vfx_vertex_is_pod() {
        let v = VfxVertex::new(DVec2::new(1.0, 2.0), [1.0, 0.0, 0.0, 1.0], 4.0);
        assert!((v.position[0] - 1.0).abs() < f32::EPSILON);
        assert!((v.position[1] - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn vfx_draw_packet_creation() {
        let packet = VfxDrawPacket::new(100, 50, 0, 0, VfxEffectType::Particle as u32);
        assert_eq!(packet.vertex_count, 100);
        assert_eq!(packet.index_count, 50);
        assert_eq!(packet.effect_type, VfxEffectType::Particle as u32);
    }
}
