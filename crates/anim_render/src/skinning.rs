//! CPU linear-blend skinning reference (blueprint Task 15).

use crate::{RenderError, RenderResult};
use anim_core::NodeId;
use anim_project::schema::deformation::SkinDeformationV1;
use anim_project::schema::skin::SkinBindingV1;
use anim_scene::deformation::ResolvedSkinDeformation;
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub struct CpuSkinnedMesh {
    pub positions: Vec<[f64; 2]>,
    pub depths: Vec<f64>,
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
    deformation: Option<(&SkinDeformationV1, &ResolvedSkinDeformation)>,
    solved: &BTreeMap<NodeId, [f64; 6]>,
    authored_depths: &BTreeMap<NodeId, f64>,
    previous: Option<&MeshHistoryEntry>,
    z: f32,
    depth_scale: f32,
) -> RenderResult<MeshGeometry> {
    let cpu = skin_mesh(skin, deformation, solved, authored_depths)?;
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
                .zip(cpu.depths.iter())
                .map(|(position, depth)| {
                    [
                        position[0] as f32,
                        position[1] as f32,
                        z - *depth as f32 * depth_scale,
                    ]
                })
                .collect()
        });
    let vertices = cpu
        .positions
        .iter()
        .zip(cpu.depths.iter())
        .zip(cpu.uvs.iter())
        .zip(previous_positions.iter())
        .map(|(((position, depth), uv), previous)| {
            let current =
                [position[0] as f32, position[1] as f32, z - *depth as f32 * depth_scale];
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
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&skin.version.to_le_bytes());
    for matrix in [&skin.rest_owner, &skin.rest_art] {
        for row in matrix.m {
            for value in row {
                bytes.extend_from_slice(&value.to_bits().to_le_bytes());
            }
        }
    }
    bytes.extend_from_slice(&(skin.bones.len() as u64).to_le_bytes());
    for bone in &skin.bones {
        bytes.extend_from_slice(&bone.bone.0.as_u128().to_le_bytes());
        for row in bone.inverse_bind.m {
            for value in row {
                bytes.extend_from_slice(&value.to_bits().to_le_bytes());
            }
        }
    }
    bytes.extend_from_slice(&(skin.vertices.len() as u64).to_le_bytes());
    for vertex in &skin.vertices {
        for value in vertex.bind {
            bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        for value in vertex.uv {
            bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        bytes.extend_from_slice(&(vertex.influences.len() as u64).to_le_bytes());
        for influence in &vertex.influences {
            bytes.extend_from_slice(&influence.bone.0.as_u128().to_le_bytes());
            bytes.extend_from_slice(&influence.weight.to_bits().to_le_bytes());
        }
    }
    bytes.extend_from_slice(&(skin.triangles.len() as u64).to_le_bytes());
    for triangle in &skin.triangles {
        for index in triangle {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
    }
    let hash = anim_core::domain_hash("anim_render/skin_topology_v1", &bytes);
    u64::from_le_bytes([
        hash[0], hash[1], hash[2], hash[3], hash[4], hash[5], hash[6], hash[7],
    ])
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
    pub ranges: BTreeMap<MeshKey, MeshRange>,
}

impl PackedMeshes {
    pub fn build(
        frame: &crate::draw_list::RenderFrame,
        max_buffer_size: u64,
    ) -> RenderResult<Self> {
        Self::build_for_items(frame, &frame.items, max_buffer_size)
    }

    pub(crate) fn build_for_items(
        frame: &crate::draw_list::RenderFrame,
        items: &[crate::draw_list::DrawItem],
        max_buffer_size: u64,
    ) -> RenderResult<Self> {
        let mut packed =
            Self { vertices: Vec::new(), indices: Vec::new(), ranges: BTreeMap::new() };
        for item in items {
            let key = MeshKey { entity: item.entity, draw_index: item.draw_index };
            let Some(mesh) = frame.meshes.get(&key) else { continue };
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
            if mesh.vertices.is_empty()
                || mesh.indices.is_empty()
                || !mesh.indices.len().is_multiple_of(3)
            {
                return Err(RenderError::InvalidSnapshot(
                    "weighted skin needs complete triangles".into(),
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
                key,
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
    uploaded_indices: Vec<u32>,
}

impl GpuMeshBuffers {
    pub(crate) fn prepare(
        buffers: &mut Option<Self>,
        packed: &PackedMeshes,
        device: &wgpu::Device,
        memory: &mut crate::MemoryManager,
    ) -> RenderResult<()> {
        if packed.ranges.is_empty() {
            return Ok(());
        }
        let vertex_bytes = std::mem::size_of_val(packed.vertices.as_slice()) as u64;
        let index_bytes = std::mem::size_of_val(packed.indices.as_slice()) as u64;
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
            // Normally render_scene has already waited for the previous frame.
            // If its completion poll failed, settle that submission before we
            // retire its buffers. The old allocation is still charged below.
            let submitted = memory.submitted_high();
            if buffers.is_some() && memory.completed_high() < submitted {
                device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| {
                    RenderError::InvalidSnapshot(format!("mesh buffer retirement: {error}"))
                })?;
                memory.on_completed(submitted);
            }
            let permit = memory
                .preflight_owned_allocation(total, crate::ResourcePriority::CurrentFrame)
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
                    locked: true,
                    reload_state: crate::memory::resource::ReloadState::Resident,
                })
                .map_err(|error| error.to_render_error())?;
            permit.commit();
            if let Some(old) = buffers.replace(Self {
                vertices: gpu_vertices,
                indices: gpu_indices,
                record,
                uploaded_indices: Vec::new(),
            }) {
                memory.retire_completed_resource(old.record);
            }
        }
        Ok(())
    }

    /// Enqueue geometry uploads immediately before the draw submission, after
    /// every fallible encoding step. A refused frame leaves no pending mesh writes.
    pub(crate) fn write(&mut self, packed: &PackedMeshes, queue: &wgpu::Queue) {
        if packed.ranges.is_empty() {
            return;
        }
        queue.write_buffer(&self.vertices, 0, bytemuck::cast_slice(&packed.vertices));
        if self.uploaded_indices != packed.indices {
            queue.write_buffer(&self.indices, 0, bytemuck::cast_slice(&packed.indices));
            self.uploaded_indices.clone_from(&packed.indices);
        }
    }
}

pub fn skin_mesh(
    skin: &SkinBindingV1,
    deformation: Option<(&SkinDeformationV1, &ResolvedSkinDeformation)>,
    solved: &BTreeMap<NodeId, [f64; 6]>,
    authored_depths: &BTreeMap<NodeId, f64>,
) -> RenderResult<CpuSkinnedMesh> {
    let mut bind_positions: Vec<[f64; 2]> =
        skin.vertices.iter().map(|vertex| vertex.bind).collect();
    if let Some((spec, resolved)) = deformation {
        apply_deformation(&mut bind_positions, spec, resolved)?;
        validate_deformed_triangles(skin, &bind_positions)?;
    }
    let mut positions = Vec::with_capacity(skin.vertices.len());
    let mut depths = Vec::with_capacity(skin.vertices.len());
    let mut uvs = Vec::with_capacity(skin.vertices.len());
    let inverse_binds: BTreeMap<_, _> =
        skin.bones.iter().map(|entry| (entry.bone, entry.inverse_bind.m)).collect();
    for (vertex_index, vertex) in skin.vertices.iter().enumerate() {
        let total: f64 = vertex.influences.iter().map(|influence| influence.weight).sum();
        if !total.is_finite()
            || (total - 1.0).abs() > anim_project::schema::skin::WEIGHT_SUM_TOLERANCE
        {
            return Err(RenderError::InvalidSnapshot(format!(
                "skin vertex {vertex_index} has invalid weight sum {total}; expected 1 ± {}",
                anim_project::schema::skin::WEIGHT_SUM_TOLERANCE
            )));
        }
        let mut x = 0.0;
        let mut y = 0.0;
        let mut depth = 0.0;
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
            let authored_depth =
                authored_depths.get(&influence.bone).copied().ok_or_else(|| {
                    RenderError::InvalidSnapshot(format!(
                    "skin vertex {vertex_index} references bone {} without authored depth",
                    influence.bone
                ))
                })?;
            let bound = apply(*inverse_bind, bind_positions[vertex_index]);
            let world = apply(affine_matrix(*affine), bound);
            let weight = influence.weight / total;
            x += world[0] * weight;
            y += world[1] * weight;
            depth += (affine[5] - authored_depth) * weight;
        }
        if !x.is_finite() || !y.is_finite() || !depth.is_finite() {
            return Err(RenderError::InvalidSnapshot(format!(
                "skin vertex {vertex_index} produced a non-finite position or depth"
            )));
        }
        positions.push([x, y]);
        depths.push(depth);
        uvs.push(vertex.uv);
    }
    let indices =
        skin.triangles.iter().flat_map(|triangle| triangle.iter().copied()).collect();
    Ok(CpuSkinnedMesh { positions, depths, uvs, indices })
}

fn apply_deformation(
    positions: &mut [[f64; 2]],
    spec: &SkinDeformationV1,
    resolved: &ResolvedSkinDeformation,
) -> RenderResult<()> {
    if spec.morphs.len() != resolved.morph_weights.len()
        || spec.ffd_lattices.len() != resolved.ffd_offsets.len()
    {
        return Err(RenderError::InvalidSnapshot(
            "resolved skin deformation does not match its authored channels".into(),
        ));
    }
    let mut total_weight = 0.0;
    for (morph, weight) in spec.morphs.iter().zip(&resolved.morph_weights) {
        if !weight.is_finite() || !(0.0..=1.0).contains(weight) {
            return Err(RenderError::InvalidSnapshot(
                "resolved morph weight is outside [0,1]".into(),
            ));
        }
        if morph.deltas.len() != positions.len() {
            return Err(RenderError::InvalidSnapshot(
                "morph delta count does not match skin vertices".into(),
            ));
        }
        total_weight += *weight;
        if *weight == 0.0 {
            continue;
        }
        for (position, delta) in positions.iter_mut().zip(&morph.deltas) {
            position[0] += delta[0] * *weight;
            position[1] += delta[1] * *weight;
        }
    }
    if total_weight > 0.0 {
        for position in &mut *positions {
            position[0] /= total_weight;
            position[1] /= total_weight;
        }
    }

    for (lattice, offsets) in spec.ffd_lattices.iter().zip(&resolved.ffd_offsets) {
        let [min_x, min_y, max_x, max_y] = lattice.bounds;
        let [columns, rows] = lattice.grid;
        if !lattice.bounds.iter().all(|value| value.is_finite())
            || min_x >= max_x
            || min_y >= max_y
            || columns < 2
            || rows < 2
            || columns > anim_project::schema::deformation::MAX_FFD_GRID_EDGE
            || rows > anim_project::schema::deformation::MAX_FFD_GRID_EDGE
        {
            return Err(RenderError::InvalidSnapshot(
                "FFD lattice has invalid bounds or grid".into(),
            ));
        }
        let expected = (columns as usize).checked_mul(rows as usize).ok_or_else(|| {
            RenderError::InvalidSnapshot("FFD control count overflow".into())
        })?;
        if offsets.len() != expected || lattice.controls.len() != expected {
            return Err(RenderError::InvalidSnapshot(
                "FFD control count does not match its grid".into(),
            ));
        }
        for position in &mut *positions {
            let gx = ((position[0] - min_x) / (max_x - min_x) * (columns - 1) as f64)
                .clamp(0.0, (columns - 1) as f64);
            let gy = ((position[1] - min_y) / (max_y - min_y) * (rows - 1) as f64)
                .clamp(0.0, (rows - 1) as f64);
            let x0 = (gx.floor() as usize).min(columns as usize - 2);
            let y0 = (gy.floor() as usize).min(rows as usize - 2);
            let tx = gx - x0 as f64;
            let ty = gy - y0 as f64;
            let index = |x: usize, y: usize| y * columns as usize + x;
            let o00 = offsets[index(x0, y0)];
            let o10 = offsets[index(x0 + 1, y0)];
            let o01 = offsets[index(x0, y0 + 1)];
            let o11 = offsets[index(x0 + 1, y0 + 1)];
            let offset = bilinear(o00, o10, o01, o11, tx, ty);
            position[0] += offset[0];
            position[1] += offset[1];
        }
    }
    if positions.iter().flatten().any(|value| !value.is_finite()) {
        return Err(RenderError::InvalidSnapshot(
            "skin deformation produced a non-finite bind position".into(),
        ));
    }
    Ok(())
}

fn validate_deformed_triangles(
    skin: &SkinBindingV1,
    positions: &[[f64; 2]],
) -> RenderResult<()> {
    for (index, triangle) in skin.triangles.iter().enumerate() {
        let [a, b, c] = *triangle;
        let rest_area = signed_area(
            skin.vertices[a as usize].bind,
            skin.vertices[b as usize].bind,
            skin.vertices[c as usize].bind,
        );
        let deformed_area = signed_area(
            positions[a as usize],
            positions[b as usize],
            positions[c as usize],
        );
        if !deformed_area.is_finite()
            || deformed_area.abs() <= f64::EPSILON
            || rest_area * deformed_area < 0.0
        {
            return Err(RenderError::InvalidSnapshot(format!(
                "skin deformation collapses or flips triangle {index}"
            )));
        }
    }
    Ok(())
}

fn signed_area(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn bilinear(
    o00: [f64; 2],
    o10: [f64; 2],
    o01: [f64; 2],
    o11: [f64; 2],
    tx: f64,
    ty: f64,
) -> [f64; 2] {
    [
        o00[0] * (1.0 - tx) * (1.0 - ty)
            + o10[0] * tx * (1.0 - ty)
            + o01[0] * (1.0 - tx) * ty
            + o11[0] * tx * ty,
        o00[1] * (1.0 - tx) * (1.0 - ty)
            + o10[1] * tx * (1.0 - ty)
            + o01[1] * (1.0 - tx) * ty
            + o11[1] * tx * ty,
    ]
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
