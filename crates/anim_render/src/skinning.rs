//! CPU linear-blend skinning reference (blueprint Task 15).

use crate::{RenderError, RenderResult};
use anim_core::NodeId;
use anim_project::schema::skin::SkinBindingV1;
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub struct CpuSkinnedMesh {
    pub positions: Vec<[f64; 2]>,
    pub uvs: Vec<[f64; 2]>,
    pub indices: Vec<u32>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    pub current: [f32; 3],
    pub previous: [f32; 3],
    pub uv: [f32; 2],
}

unsafe impl bytemuck::Zeroable for MeshVertex {}
unsafe impl bytemuck::Pod for MeshVertex {}

impl MeshVertex {
    pub const ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32x2,
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeshGeometry {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub topology_version: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MeshKey {
    pub entity: NodeId,
    pub draw_index: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeshHistoryEntry {
    pub topology_version: u64,
    pub previous_positions: Vec<[f32; 3]>,
}

pub fn mesh_geometry(
    skin: &SkinBindingV1,
    solved: &BTreeMap<NodeId, [f64; 6]>,
    previous: Option<&MeshHistoryEntry>,
    z: f32,
) -> RenderResult<MeshGeometry> {
    let cpu = skin_mesh(skin, solved)?;
    let topology_version = topology_version(skin);
    let previous_positions = previous
        .filter(|entry| {
            entry.topology_version == topology_version
                && entry.previous_positions.len() == cpu.positions.len()
        })
        .map(|entry| entry.previous_positions.clone())
        .unwrap_or_else(|| {
            cpu.positions
                .iter()
                .map(|position| [position[0] as f32, position[1] as f32, z])
                .collect()
        });
    let vertices = cpu
        .positions
        .iter()
        .zip(cpu.uvs.iter())
        .zip(previous_positions.iter())
        .map(|((position, uv), previous)| {
            let current = [position[0] as f32, position[1] as f32, z];
            if !current
                .into_iter()
                .chain(previous.iter().copied())
                .chain(uv.iter().map(|value| *value as f32))
                .all(|value| value.is_finite())
            {
                return Err(RenderError::InvalidSnapshot(
                    "unrepresentable skin vertex".into(),
                ));
            }
            Ok(MeshVertex {
                current,
                previous: *previous,
                uv: [uv[0] as f32, uv[1] as f32],
            })
        })
        .collect::<RenderResult<Vec<_>>>()?;
    Ok(MeshGeometry { vertices, indices: cpu.indices, topology_version })
}

pub fn topology_version(skin: &SkinBindingV1) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in (skin.vertices.len() as u64).to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    for triangle in &skin.triangles {
        for index in triangle {
            for byte in index.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
    }
    hash
}

#[derive(Debug, Clone)]
pub struct MeshRange {
    pub vertices: Range<u32>,
    pub indices: Range<u32>,
}

#[derive(Debug, Clone)]
pub struct PackedMeshes {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub ranges: BTreeMap<usize, MeshRange>,
}

impl PackedMeshes {
    pub fn build(
        frame: &crate::draw_list::RenderFrame,
        max_buffer_size: u64,
    ) -> RenderResult<Self> {
        let mut packed =
            Self { vertices: Vec::new(), indices: Vec::new(), ranges: BTreeMap::new() };
        for (slot, item) in frame.items.iter().enumerate() {
            let Some(mesh) = frame
                .meshes
                .get(&MeshKey { entity: item.entity, draw_index: item.draw_index })
            else {
                continue;
            };
            if item.material_pass != crate::graph::MATERIAL_ORDERED_2D
                || !matches!(
                    item.alpha_mode,
                    crate::AlphaMode::Straight | crate::AlphaMode::Premultiplied
                )
            {
                return Err(RenderError::InvalidSnapshot(
                    "weighted skin must be an ordered textured draw".into(),
                ));
            }
            let base = u32::try_from(packed.vertices.len()).map_err(|_| mesh_oom())?;
            let vertex_end = checked_count(
                packed.vertices.len(),
                mesh.vertices.len(),
                max_buffer_size,
                std::mem::size_of::<MeshVertex>(),
            )?;
            let index_start =
                u32::try_from(packed.indices.len()).map_err(|_| mesh_oom())?;
            let index_end = checked_count(
                packed.indices.len(),
                mesh.indices.len(),
                max_buffer_size,
                std::mem::size_of::<u32>(),
            )?;
            packed
                .vertices
                .try_reserve(vertex_end as usize - packed.vertices.len())
                .map_err(|_| mesh_oom())?;
            packed
                .indices
                .try_reserve(index_end as usize - packed.indices.len())
                .map_err(|_| mesh_oom())?;
            packed.vertices.extend(&mesh.vertices);
            for &index in &mesh.indices {
                if index as usize >= mesh.vertices.len() {
                    return Err(RenderError::InvalidSnapshot(
                        "invalid skin triangle index".into(),
                    ));
                }
                packed.indices.push(base + index);
            }
            packed.ranges.insert(
                slot,
                MeshRange { vertices: base..vertex_end, indices: index_start..index_end },
            );
        }
        Ok(packed)
    }
}

fn checked_count(
    existing: usize,
    added: usize,
    max_bytes: u64,
    stride: usize,
) -> RenderResult<u32> {
    let count = existing
        .checked_add(added)
        .and_then(|count| u32::try_from(count).ok())
        .ok_or_else(mesh_oom)?;
    if u64::from(count).checked_mul(stride as u64).is_none_or(|bytes| bytes > max_bytes) {
        return Err(mesh_oom());
    }
    Ok(count)
}

fn mesh_oom() -> RenderError {
    RenderError::OutOfMemory(
        "weighted skin geometry exceeds the adapter buffer or index limit".into(),
    )
}

pub struct GpuMeshBuffers {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    record: crate::memory::resource::ResourceId,
}

impl GpuMeshBuffers {
    pub fn upload(
        buffers: &mut Option<Self>,
        packed: &PackedMeshes,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        memory: &mut crate::MemoryManager,
    ) -> RenderResult<()> {
        if packed.ranges.is_empty() {
            return Ok(());
        }
        let vertices = bytemuck::cast_slice(&packed.vertices);
        let indices = bytemuck::cast_slice(&packed.indices);
        let vertex_bytes = vertices.len() as u64;
        let index_bytes = indices.len() as u64;
        if buffers.as_ref().is_none_or(|buffers| {
            buffers.vertices.size() < vertex_bytes || buffers.indices.size() < index_bytes
        }) {
            let limit = device.limits().max_buffer_size;
            let capacity = |required: u64, previous: u64| {
                required
                    .checked_next_power_of_two()
                    .filter(|size| *size <= limit)
                    .unwrap_or(required)
                    .max(previous)
            };
            let previous = buffers.as_ref().map_or((0, 0), |buffers| {
                (buffers.vertices.size(), buffers.indices.size())
            });
            let vertex_capacity = capacity(vertex_bytes, previous.0);
            let index_capacity = capacity(index_bytes, previous.1);
            let total = vertex_capacity.checked_add(index_capacity).ok_or_else(mesh_oom)?;
            let permit = memory
                .preflight_allocation(total, crate::ResourcePriority::CurrentFrame)
                .map_err(|error| error.to_render_error())?;
            let allocate = |label, size, usage| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let gpu_vertices = allocate(
                "anim_render.skin.vertices",
                vertex_capacity,
                wgpu::BufferUsages::VERTEX,
            );
            let gpu_indices = allocate(
                "anim_render.skin.indices",
                index_capacity,
                wgpu::BufferUsages::INDEX,
            );
            if let Some(error) = pollster::block_on(device.pop_error_scope()) {
                return Err(RenderError::OutOfMemory(error.to_string()));
            }
            permit.commit();
            let record = memory
                .register_resource(crate::memory::resource::ResourceRecord {
                    id: crate::memory::resource::ResourceId::PLACEHOLDER,
                    label: "weighted_skin_buffers".into(),
                    bytes: total,
                    source: crate::ContentSource::Regenerable,
                    priority: crate::ResourcePriority::CurrentFrame,
                    last_used_serial: 0,
                    last_used_frame: 0,
                    resident: true,
                    locked: false,
                    reload_state: crate::memory::resource::ReloadState::Resident,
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
        let buffers = buffers.as_ref().ok_or_else(mesh_oom)?;
        queue.write_buffer(&buffers.vertices, 0, vertices);
        queue.write_buffer(&buffers.indices, 0, indices);
        Ok(())
    }
}

pub fn skin_mesh(
    skin: &SkinBindingV1,
    solved: &BTreeMap<NodeId, [f64; 6]>,
) -> RenderResult<CpuSkinnedMesh> {
    let mut positions = Vec::with_capacity(skin.vertices.len());
    let mut uvs = Vec::with_capacity(skin.vertices.len());
    let inverse_binds: BTreeMap<_, _> =
        skin.bones.iter().map(|entry| (entry.bone, entry.inverse_bind.m)).collect();
    for (vertex_index, vertex) in skin.vertices.iter().enumerate() {
        let total: f64 = vertex.influences.iter().map(|influence| influence.weight).sum();
        if !total.is_finite() || total <= 0.0 {
            return Err(RenderError::InvalidSnapshot(format!(
                "skin vertex {vertex_index} has invalid weight sum {total}"
            )));
        }
        let mut x = 0.0;
        let mut y = 0.0;
        for influence in &vertex.influences {
            let affine = solved.get(&influence.bone).ok_or_else(|| {
                RenderError::InvalidSnapshot(format!(
                    "skin vertex {vertex_index} references unsolved bone {}",
                    influence.bone
                ))
            })?;
            let inverse_bind = inverse_binds.get(&influence.bone).ok_or_else(|| {
                RenderError::InvalidSnapshot(format!(
                    "skin vertex {vertex_index} references bone {} without inverse bind",
                    influence.bone
                ))
            })?;
            let bound = apply(*inverse_bind, [vertex.bind[0], vertex.bind[1]]);
            let world = apply(affine_matrix(*affine), bound);
            let weight = influence.weight / total;
            x += world[0] * weight;
            y += world[1] * weight;
        }
        if !x.is_finite() || !y.is_finite() {
            return Err(RenderError::InvalidSnapshot(format!(
                "skin vertex {vertex_index} produced a non-finite position"
            )));
        }
        positions.push([x, y]);
        uvs.push(vertex.uv);
    }
    let indices =
        skin.triangles.iter().flat_map(|triangle| triangle.iter().copied()).collect();
    Ok(CpuSkinnedMesh { positions, uvs, indices })
}

pub fn affine_matrix([rotation, sx, sy, tx, ty, _depth]: [f64; 6]) -> [[f64; 3]; 3] {
    let (sin, cos) = rotation.sin_cos();
    [[cos * sx, -sin * sy, tx], [sin * sx, cos * sy, ty], [0.0, 0.0, 1.0]]
}

fn apply(matrix: [[f64; 3]; 3], [x, y]: [f64; 2]) -> [f64; 2] {
    [
        matrix[0][0] * x + matrix[0][1] * y + matrix[0][2],
        matrix[1][0] * x + matrix[1][1] * y + matrix[1][2],
    ]
}
