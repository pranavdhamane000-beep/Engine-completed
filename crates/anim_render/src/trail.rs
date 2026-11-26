//! Indexed prop geometry submitted in the ordered 2D pass.

use crate::draw_list::RenderFrame;
use crate::memory::resource::{ReloadState, ResourceId, ResourceRecord};
use crate::{ContentSource, MemoryManager, RenderError, RenderResult, ResourcePriority};
use anim_sim::stages::combat::PropTrailPoint;
use anim_vfx::stylized::sword_trail::bevel_ribbon;
use glam::DVec2;
use std::collections::BTreeMap;
use std::ops::Range;

/// Reserved after the prop and any artwork overlays at the same sort key.
pub const PROP_TRAIL_DRAW_INDEX: u32 = u32::MAX;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TrailVertex {
    position: [f32; 3],
    opacity: f32,
}

// The packed GPU layout is exactly four consecutive f32 values.
unsafe impl bytemuck::Zeroable for TrailVertex {}
unsafe impl bytemuck::Pod for TrailVertex {}

impl TrailVertex {
    pub(crate) const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32];
}

/// Geometry owned by one draw item.
#[derive(Debug, Clone, PartialEq)]
pub struct TrailGeometry {
    vertices: Vec<TrailVertex>,
    indices: Vec<u32>,
}

impl TrailGeometry {
    pub(crate) fn from_samples(
        points: &[PropTrailPoint],
        perspective: bool,
    ) -> RenderResult<Option<Self>> {
        let samples: Vec<_> = points
            .iter()
            .map(|p| (DVec2::new(p.position[0], p.position[1]), p.width))
            .collect();
        let mesh = bevel_ribbon(&samples).ok_or_else(|| {
            RenderError::InvalidSnapshot("invalid prop trail coordinates or widths".into())
        })?;
        if mesh.indices.is_empty() {
            return Ok(None);
        }
        let vertices = mesh
            .vertices
            .into_iter()
            .map(|vertex| {
                let sample = points[vertex.sample];
                let z = if perspective { -sample.position[2] } else { 0.0 };
                let position =
                    [vertex.position.x as f32, vertex.position.y as f32, z as f32];
                let opacity = sample.opacity as f32;
                if !position.iter().all(|v| v.is_finite())
                    || !(0.0..=1.0).contains(&opacity)
                {
                    return Err(RenderError::InvalidSnapshot(
                        "unrepresentable prop trail vertex".into(),
                    ));
                }
                Ok(TrailVertex { position, opacity })
            })
            .collect::<RenderResult<Vec<_>>>()?;
        Ok(Some(Self { vertices, indices: mesh.indices }))
    }
}

pub(crate) struct PackedTrails {
    vertices: Vec<TrailVertex>,
    indices: Vec<u32>,
    /// A prop's ribbon keeps its identity across draw lists with different slots.
    pub ranges: BTreeMap<anim_core::NodeId, Range<u32>>,
}

impl PackedTrails {
    pub fn build(frame: &RenderFrame, max_buffer_size: u64) -> RenderResult<Self> {
        let mut packed =
            Self { vertices: Vec::new(), indices: Vec::new(), ranges: BTreeMap::new() };
        for item in frame.items.iter().filter(|item| frame.is_prop_trail(item)) {
            if item.material_pass != crate::graph::MATERIAL_ORDERED_2D
                || item.alpha_mode != crate::AlphaMode::Premultiplied
                || item.asset.is_some()
            {
                return Err(RenderError::InvalidSnapshot(
                    "prop trail must be an untextured premultiplied ordered draw".into(),
                ));
            }
            let mesh = &frame.prop_trails[&item.entity];
            let base = u32::try_from(packed.vertices.len()).map_err(|_| oom())?;
            let index_start = u32::try_from(packed.indices.len()).map_err(|_| oom())?;
            let vertices = projected_count::<TrailVertex>(
                packed.vertices.len(),
                mesh.vertices.len(),
                max_buffer_size,
            )?;
            let end = projected_count::<u32>(
                packed.indices.len(),
                mesh.indices.len(),
                max_buffer_size,
            )?;
            packed
                .vertices
                .try_reserve(vertices as usize - packed.vertices.len())
                .map_err(|_| oom())?;
            packed
                .indices
                .try_reserve(end as usize - packed.indices.len())
                .map_err(|_| oom())?;
            packed.vertices.extend(&mesh.vertices);
            for &index in &mesh.indices {
                if index as usize >= mesh.vertices.len() {
                    return Err(RenderError::InvalidSnapshot(
                        "invalid prop trail triangle index".into(),
                    ));
                }
                packed.indices.push(base + index);
            }
            if packed.ranges.insert(item.entity, index_start..end).is_some() {
                return Err(RenderError::InvalidSnapshot(
                    "prop trail has multiple ordered draw slots".into(),
                ));
            }
        }
        if packed.ranges.len() != frame.prop_trails.len() {
            return Err(RenderError::InvalidSnapshot(
                "prop trail geometry lacks a unique ordered draw slot".into(),
            ));
        }
        Ok(packed)
    }
}

fn projected_count<T>(existing: usize, added: usize, max_bytes: u64) -> RenderResult<u32> {
    let count =
        existing.checked_add(added).and_then(|n| u32::try_from(n).ok()).ok_or_else(oom)?;
    if u64::from(count) * std::mem::size_of::<T>() as u64 > max_bytes {
        return Err(oom());
    }
    Ok(count)
}

fn oom() -> RenderError {
    RenderError::OutOfMemory(
        "prop trail geometry exceeds the adapter buffer or index limit".into(),
    )
}

/// Buffer pair shares one lifetime and memory record. After rendering the
/// device has completed its submission, so the next upload can reuse or
/// replace both buffers without leaving in-flight data behind.
pub(crate) struct GpuTrailBuffers {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    record: ResourceId,
}

impl GpuTrailBuffers {
    pub fn upload(
        buffers: &mut Option<Self>,
        packed: &PackedTrails,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        memory: &mut MemoryManager,
    ) -> RenderResult<()> {
        if packed.ranges.is_empty() {
            return Ok(());
        }
        let vertices = bytemuck::cast_slice(&packed.vertices);
        let indices = bytemuck::cast_slice(&packed.indices);
        let vertex_bytes = vertices.len() as u64;
        let index_bytes = indices.len() as u64;
        if buffers.as_ref().is_none_or(|b| {
            b.vertices.size() < vertex_bytes || b.indices.size() < index_bytes
        }) {
            let limit = device.limits().max_buffer_size;
            let size = |required: u64, previous: u64| {
                required
                    .checked_next_power_of_two()
                    .filter(|n| *n <= limit)
                    .unwrap_or(required)
                    .max(previous)
            };
            let previous =
                buffers.as_ref().map_or((0, 0), |b| (b.vertices.size(), b.indices.size()));
            let vertex_capacity = size(vertex_bytes, previous.0);
            let index_capacity = size(index_bytes, previous.1);
            let allocate = |label, size, kind| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage: kind | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let gpu_vertices = allocate(
                "anim_render.trail.vertices",
                vertex_capacity,
                wgpu::BufferUsages::VERTEX,
            );
            let gpu_indices = allocate(
                "anim_render.trail.indices",
                index_capacity,
                wgpu::BufferUsages::INDEX,
            );
            if let Some(error) = pollster::block_on(device.pop_error_scope()) {
                return Err(RenderError::OutOfMemory(error.to_string()));
            }
            let record = memory
                .register_resource(ResourceRecord {
                    id: ResourceId::PLACEHOLDER,
                    label: "prop_trail_buffers".into(),
                    bytes: vertex_capacity.checked_add(index_capacity).ok_or_else(oom)?,
                    source: ContentSource::Regenerable,
                    priority: ResourcePriority::CurrentFrame,
                    last_used_serial: 0,
                    last_used_frame: 0,
                    resident: true,
                    locked: false,
                    reload_state: ReloadState::Resident,
                })
                .map_err(|error| error.to_render_error())?;
            if let Some(old) = buffers.replace(Self {
                vertices: gpu_vertices,
                indices: gpu_indices,
                record,
            }) {
                memory.release_resource(old.record);
            }
        }
        let buffers = buffers.as_ref().ok_or_else(oom)?;
        queue.write_buffer(&buffers.vertices, 0, vertices);
        queue.write_buffer(&buffers.indices, 0, indices);
        Ok(())
    }
}
