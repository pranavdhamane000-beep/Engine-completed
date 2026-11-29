//! Draw extraction, validation and total ordering (spec §15.7, §15.8).
//!
//! `extract_frame` is a PURE function of (immutable scene snapshot,
//! immutable simulation frame, caller-owned previous state, quality).
//! It builds one `RenderFrame` per call:
//!   1. Resolve the cut-resolved active camera (exactly one or none).
//!   2. Validate finiteness (transforms, z, opacity, depth) — any
//!      violation fails extraction with a typed error. No clamping,
//!      no silent fallbacks.
//!   3. Build items: scene nodes (asset-bearing, visible), simulation
//!      particles (transparent, premultiplied) and spring bodies (the
//!      sim transform REPLACES the node's world transform).
//!   4. Verify unique (entity, draw_index) sort identities.
//!   5. Stable total sort by (layer_order ASC, quantized view depth
//!      DESC, material_pass ASC, entity ASC, draw_index ASC).
//!
//! ADR-0010 records the additive fields beyond the §15.8 sketch
//! (`opacity`, `velocity_valid`, `camera_id`) and the particle
//! identity choice (sim-derived particle id → synthetic NodeId).

use crate::alpha::{validate_alpha_mode, AlphaMode};
use crate::camera::{quantize_view_depth, CameraMatrices, HistoryState};
use crate::error::{RenderError, RenderResult};
use crate::graph::{MATERIAL_ORDERED_2D, MATERIAL_TRANSPARENT};
use crate::trail::{TrailGeometry, PROP_TRAIL_DRAW_INDEX};
use crate::RenderQuality;
use anim_scene::hierarchy::Mat3;
use anim_scene::snapshot::{EvaluatedNode, SceneSnapshot};
use glam::{Mat4, Vec3, Vec4};
use std::collections::BTreeMap;

// Layer quantum lives in ONE place (ADR-0022 T2.f item 22); this is
// the only reader.
use crate::graph::LAYER_QUANTUM;

/// §15.8 DrawItem (+ the ADR-0010 additive fields). Matrices are glam
/// (column-major, f32) and bytemuck-castable for instance upload in the
/// GPU half.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawItem {
    pub entity: anim_core::NodeId,
    pub draw_index: u32,
    pub layer_order: i32,
    pub material_pass: u16,
    pub view_depth: f32,
    pub current_transform: Mat4,
    /// Used by the velocity pass (GPU half) — read via instance upload.
    #[allow(dead_code)]
    pub previous_transform: Mat4,
    pub alpha_mode: AlphaMode,
    /// ADDITIVE (ADR-0010): authored node opacity in [0, 1] folded into
    /// the instance data at draw time.
    pub opacity: f32,
    /// ADDITIVE (ADR-0010): linear straight-authored tint (rgb·a applied
    /// at draw time per the item's alpha mode). Extraction uses white ×
    /// node opacity; crafted frames may carry arbitrary validated tints.
    pub tint: [f32; 4],
    /// ADDITIVE (ADR-0010): this item's velocity pair is trustworthy.
    pub velocity_valid: bool,
    /// ADDITIVE (WP23 Slice E0): the asset this item draws from, when it draws
    /// from artwork at all. Until this field existed the renderer had no way to
    /// name an asset: `node.asset` was used only as a *visibility filter* and
    /// every pixel came from a flat tint (measured 2026-11-19 - the only
    /// `texture_2d` in the whole WGSL set are post/output reading render
    /// targets, `decode_png_rgba8` had zero callers outside `anim_assets`, and
    /// `InstanceData` carried no texture field at all). `None` keeps the
    /// historical untinted-quad path byte-for-byte, which is what lets the G5
    /// goldens stay valid while the textured path is added beside them.
    pub asset: Option<anim_core::id::AssetId>,
}

/// §15.8 RenderFrame (+ `camera_id`, ADR-0010 additive: the renderer
/// needs the NEW active-camera identity for its post-submission
/// `PreviousFrameState` bookkeeping, and the §15.8 sketch omits it).
#[derive(Debug, Clone, PartialEq)]
pub struct RenderFrame {
    pub scene_id: anim_core::SceneId,
    pub revision: anim_core::Revision,
    pub tick: anim_sim::SimTick,
    pub position: anim_core::FramePos,
    pub camera_post: Option<crate::camera::CameraPostSample>,
    pub items: Vec<DrawItem>,
    pub prop_trails: BTreeMap<anim_core::NodeId, TrailGeometry>,
    pub meshes: BTreeMap<crate::skinning::MeshKey, crate::skinning::MeshGeometry>,
    pub camera: CameraMatrices,
    pub camera_id: Option<anim_core::NodeId>,
    pub cut: bool,
    /// Active multi-rig identities and whether this frame changes topology.
    pub character_rigs: BTreeMap<anim_core::NodeId, u128>,
    pub cel_indices: BTreeMap<anim_core::NodeId, i64>,
    pub topology_changed: bool,
    pub quality: RenderQuality,
}

impl RenderFrame {
    pub(crate) fn is_prop_trail(&self, item: &DrawItem) -> bool {
        item.draw_index == PROP_TRAIL_DRAW_INDEX
            && self.prop_trails.contains_key(&item.entity)
    }
}

/// Previous-frame state the CALLER (renderer) owns and updates only
/// after a successful submission (§15.7).
#[derive(Debug, Clone)]
pub struct PreviousFrameState {
    pub history: HistoryState,
    /// Current viewport aspect (updated at resize; a change invalidates
    /// history as ProjectionChange — enforced by the renderer).
    pub viewport_aspect: f64,
    /// Active camera id of the last valid frame (cut detection).
    pub previous_camera_id: Option<anim_core::NodeId>,
    pub previous_character_rigs: BTreeMap<anim_core::NodeId, u128>,
    /// Last-submitted scene-node world transforms (BTreeMap — the sort
    /// prohibition concerns OUTPUT ORDER; storage stays deterministic).
    pub previous_node_transforms: BTreeMap<anim_core::NodeId, Mat4>,
    /// Last-submitted asset per draw identity; cel/face changes invalidate velocity.
    pub previous_node_assets:
        BTreeMap<(anim_core::NodeId, u32), Option<anim_core::AssetId>>,
    pub previous_cel_indices: BTreeMap<anim_core::NodeId, i64>,
    mesh_scope: Option<(anim_core::SceneId, anim_core::Revision, u64)>,
    mesh_history: BTreeMap<crate::skinning::MeshKey, crate::skinning::MeshHistoryEntry>,
}

impl PreviousFrameState {
    /// Fresh state: no history at all.
    pub fn fresh() -> Self {
        Self {
            history: HistoryState::fresh(),
            viewport_aspect: 1.0,
            previous_camera_id: None,
            previous_character_rigs: BTreeMap::new(),
            previous_node_transforms: BTreeMap::new(),
            previous_node_assets: BTreeMap::new(),
            previous_cel_indices: BTreeMap::new(),
            mesh_scope: None,
            mesh_history: BTreeMap::new(),
        }
    }

    /// The post-submission update hook (§15.7): records THIS frame's
    /// camera pair and transforms, validates history for the NEXT
    /// extraction, and commits the cut serial for THIS frame's cut.
    /// Callers that invalidated for non-cut reasons (load, seek, resize,
    /// …) must invalidate the renderer's history before extraction.
    pub fn record_successful_submission(
        &mut self,
        frame: &RenderFrame,
        new_generation: u64,
    ) {
        self.record_rendered_items(frame, &frame.items, new_generation);
    }

    /// The dominant branch can have a different draw list while sharing
    /// the original frame's pose and camera.
    pub(crate) fn record_rendered_items(
        &mut self,
        frame: &RenderFrame,
        items: &[DrawItem],
        new_generation: u64,
    ) {
        self.history.previous_view_proj = frame.camera.current_view_proj;
        self.history.previous_tick = Some(frame.tick);
        self.history.target_generation = new_generation;
        self.history.valid = true;
        if frame.cut {
            self.history.cut_serial = self.history.cut_serial.wrapping_add(1);
        }
        self.previous_camera_id = frame.camera_id;
        self.previous_character_rigs = frame.character_rigs.clone();
        self.previous_node_transforms.clear();
        self.previous_node_assets.clear();
        self.previous_cel_indices = frame.cel_indices.clone();
        for item in items.iter().filter(|item| !frame.is_prop_trail(item)) {
            self.previous_node_transforms.insert(item.entity, item.current_transform);
            self.previous_node_assets.insert((item.entity, item.draw_index), item.asset);
        }
        self.mesh_history.clear();
        self.mesh_scope = Some((frame.scene_id, frame.revision, new_generation));
        for item in items {
            let key = crate::skinning::MeshKey {
                entity: item.entity,
                draw_index: item.draw_index,
            };
            let Some(mesh) = frame.meshes.get(&key) else { continue };
            self.mesh_history.insert(
                key,
                crate::skinning::MeshHistoryEntry {
                    topology_version: mesh.topology_version,
                    previous_positions: mesh
                        .vertices
                        .iter()
                        .map(|vertex| vertex.current)
                        .collect(),
                },
            );
        }
    }

    pub fn previous_mesh(
        &self,
        frame: &RenderFrame,
        key: crate::skinning::MeshKey,
        topology_version: u64,
        vertex_count: usize,
    ) -> Option<&crate::skinning::MeshHistoryEntry> {
        if frame.cut
            || frame.topology_changed
            || !self.history.valid
            || self.mesh_scope
                != Some((frame.scene_id, frame.revision, self.history.target_generation))
        {
            return None;
        }
        self.mesh_history.get(&key).filter(|entry| {
            entry.topology_version == topology_version
                && entry.previous_positions.len() == vertex_count
        })
    }

    pub(crate) fn invalidate_meshes(&mut self) {
        self.mesh_scope = None;
        self.mesh_history.clear();
    }
}

/// Convert the engine's row-major 2D affine (p' = M·[x, y, 1]ᵀ,
/// translation in [0][2]/[1][2]) into a column-major glam Mat4.
/// The z axis passes through (2D plane coordinates).
pub fn mat4_from_mat3(m: &Mat3) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(m[0][0] as f32, m[1][0] as f32, 0.0, 0.0),
        Vec4::new(m[0][1] as f32, m[1][1] as f32, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0, 0.0),
        Vec4::new(m[0][2] as f32, m[1][2] as f32, 0.0, 1.0),
    )
}

/// Pure translation matrix (particles/bodies carry exact positions).
/// Apply scene layer depth to perspective artwork. Higher layer values are
/// closer to the authored camera, which looks along local +Z.
pub fn scene_node_transform(
    node: &anim_scene::snapshot::EvaluatedNode,
    camera: Option<&crate::camera::CameraView>,
) -> Mat4 {
    let mut world = mat4_from_mat3(&node.world_transform);
    if camera.is_some_and(|camera| camera.perspective) {
        world.w_axis.z = -(node.physical_depth.unwrap_or(node.z) as f32);
    }
    world
}

fn translation_mat4(p: [f32; 3]) -> Mat4 {
    Mat4::from_translation(Vec3::from_array(p))
}

/// Particle draw transform: position · rotation · UNIFORM sprite size
/// (unit quad → world-space sprite box). Documentation/pinned in
/// ADR-0010: particles carry no authored anchor offset (center = pos).
fn particle_transform(p: [f32; 3], rotation: f32, size: f32) -> Mat4 {
    translation_mat4(p)
        * Mat4::from_rotation_z(rotation)
        * Mat4::from_scale(Vec3::splat(size))
}

/// §15.9 extract_frame. Fails typed on: non-finite transforms, invalid
/// opacity, invalid alpha cutoffs, non-finite view depth, duplicate
/// sort identities, non-finite cameras/viewport data.
pub fn extract_frame(
    scene: &SceneSnapshot,
    sim: &anim_sim::state::SimulationFrame,
    previous: &PreviousFrameState,
    quality: RenderQuality,
) -> RenderResult<RenderFrame> {
    extract_frame_with_camera(scene, sim, previous, quality, None, false)
}

/// Extract with an authored camera sample and any timeline cut since the last
/// rendered frame. A cut marker may name the same camera as the previous shot.
pub fn extract_frame_with_camera(
    scene: &SceneSnapshot,
    sim: &anim_sim::state::SimulationFrame,
    previous: &PreviousFrameState,
    quality: RenderQuality,
    authored: Option<&crate::camera::CameraView>,
    timeline_cut: bool,
) -> RenderResult<RenderFrame> {
    extract_frame_with_view(scene, sim, previous, quality, authored, None, timeline_cut)
}

/// Extract one shot view of a two-active-camera transition. `camera_node`
/// names the shot's camera explicitly; without it the snapshot's single
/// cut-resolved active camera is used (the legacy path). Callers that pass
/// `camera_node` may leave more than one `EvaluatedCamera.active` true, because
/// the shot board - not a cut marker - decided which two cameras are on screen.
pub fn extract_frame_with_view(
    scene: &SceneSnapshot,
    sim: &anim_sim::state::SimulationFrame,
    previous: &PreviousFrameState,
    quality: RenderQuality,
    authored: Option<&crate::camera::CameraView>,
    camera_node: Option<anim_core::NodeId>,
    timeline_cut: bool,
) -> RenderResult<RenderFrame> {
    // ---- 1. active camera (exactly one or none, unless a view is forced) ----
    let actives: Vec<&anim_scene::snapshot::EvaluatedCamera> =
        scene.cameras.iter().filter(|c| c.active).collect();
    if actives.len() > 1 && camera_node.is_none() {
        return Err(RenderError::InvalidSnapshot(format!(
            "{} active cameras at once (cut resolution is single-shot)",
            actives.len()
        )));
    }
    let active = actives.first().copied();
    let view_proj = match authored {
        Some(camera) => camera.view_proj,
        None => CameraMatrices::eval2d(active, previous.viewport_aspect)?.current_view_proj,
    };

    // ---- 2. cut detection (identity change against the last valid frame) ----
    let active_id = camera_node.or_else(|| active.map(|c| c.id));
    let cut = previous.history.valid
        && (timeline_cut
            || (previous.previous_camera_id.is_some()
                && previous.previous_camera_id != active_id));

    // ---- 3. material items ----
    let mut items: Vec<DrawItem> = Vec::new();

    // Body lookup: a sim body REPLACES its scene node's transform.
    let mut bodies_by_id: BTreeMap<anim_core::NodeId, &anim_sim::state::BodyTransform> =
        BTreeMap::new();
    for b in &sim.bodies {
        if !b.current.iter().all(|v| v.is_finite())
            || !b.previous.iter().all(|v| v.is_finite())
        {
            return Err(RenderError::NaNTransform(format!("body {}", b.id), 0));
        }
        bodies_by_id.insert(b.id, b);
    }
    let character_rigs = scene.character_rigs.as_ref().clone();
    let cel_indices: BTreeMap<_, _> = scene
        .nodes
        .iter()
        .filter_map(|node| node.cel_index.map(|index| (node.id, index)))
        .collect();
    let topology_changed =
        previous.history.valid && previous.previous_character_rigs != character_rigs;
    let history_valid = previous.history.valid && !topology_changed;
    let prop_transforms: BTreeMap<_, _> = sim
        .combat
        .iter()
        .flat_map(|combat| &combat.props)
        .map(|prop| (prop.entity, crate::draw_bones::character_affine_to_mat4(prop.affine)))
        .collect();

    let mut prop_trails = BTreeMap::new();
    for node in scene.nodes.iter() {
        if !node.visible
            || (node.asset.is_none() && !sim.prop_trails.contains_key(&node.id))
        {
            continue; // nothing to draw (MVP: asset-bearing + visible only)
        }
        validate_node_finiteness(node)?;
        let entity = node.id;
        let layer_order = quantize_layer(node.z, entity)?;

        let asset_changed = history_valid
            && previous
                .previous_node_assets
                .get(&(entity, 0))
                .copied()
                .is_some_and(|asset| asset != node.asset);
        let cel_changed = history_valid
            && previous
                .previous_cel_indices
                .get(&entity)
                .is_some_and(|index| cel_indices.get(&entity) != Some(index));
        // Transform override: physical bodies follow the simulation.
        let (current, previous_xform, velocity_valid, view_depth) = match bodies_by_id
            .remove(&entity)
        {
            Some(b) => (
                translation_mat4(b.current),
                translation_mat4(b.previous),
                history_valid, // sim-tracked exact pair
                b.current[2],
            ),
            None => {
                let prop = prop_transforms.get(&entity);
                let current = prop.copied().map_or_else(
                    || scene_node_transform(node, authored),
                    |mut transform| {
                        transform.w_axis.z =
                            if authored.is_some_and(|camera| camera.perspective) {
                                -transform.w_axis.z
                            } else {
                                0.0
                            };
                        transform
                    },
                );
                let previous_xform = previous
                    .previous_node_transforms
                    .get(&entity)
                    .copied()
                    .unwrap_or(current);
                // A node without a recorded previous is NEW (topology
                // change) → no velocity. History-invalid → none either.
                let has_previous = previous.previous_node_transforms.contains_key(&entity);
                let depth = prop.map_or(0.0, |transform| transform.w_axis.z);
                (current, previous_xform, history_valid && has_previous, depth)
            }
        };
        let (previous_xform, velocity_valid) = if asset_changed || cel_changed {
            (current, false)
        } else {
            (previous_xform, velocity_valid)
        };
        if !current.is_finite() || !previous_xform.is_finite() {
            return Err(RenderError::NaNTransform(entity.to_string(), 0));
        }

        let item = DrawItem {
            entity,
            draw_index: 0,
            layer_order,
            material_pass: MATERIAL_ORDERED_2D,
            view_depth: authored.map_or(view_depth, |camera| {
                camera.view.transform_point3(current.w_axis.truncate()).z
            }),
            current_transform: current,
            previous_transform: previous_xform,
            // MVP material contract: unlit textured quad, straight-alpha
            // decode → premultiplied in the ordered-2D pass. ADR-0010.
            alpha_mode: AlphaMode::Straight,
            opacity: node.opacity as f32,
            tint: [1.0, 1.0, 1.0, node.opacity as f32],
            velocity_valid,
            asset: node.asset,
        };
        if node.asset.is_some() {
            items.push(item);
        }
        if let Some(points) = sim.prop_trails.get(&entity) {
            let perspective = authored.is_some_and(|camera| camera.perspective);
            if let Some(geometry) = TrailGeometry::from_samples(points, perspective)? {
                prop_trails.insert(entity, geometry);
                items.push(DrawItem {
                    draw_index: PROP_TRAIL_DRAW_INDEX,
                    current_transform: Mat4::IDENTITY,
                    previous_transform: Mat4::IDENTITY,
                    velocity_valid: false,
                    alpha_mode: AlphaMode::Premultiplied,
                    tint: [item.opacity; 4],
                    asset: None,
                    ..item
                });
            }
        }
    }
    // Any remaining sim body whose node produced no item (node missing,
    // invisible or asset-less) is a topology discontinuity owned by the
    // scene — the sim cannot invent drawables; the CALLER invalidates
    // history through TopologyDiscontinuity when topology changes.

    // ---- particles: TRANSPARENT pass, premultiplied, sim identity ----
    for p in &sim.particles {
        if !p.position.iter().all(|v| v.is_finite())
            || !p.previous_position.iter().all(|v| v.is_finite())
        {
            return Err(RenderError::NaNTransform(format!("particle {}", p.id), 0));
        }
        // Particle identity = the sim's derived id (unique per frame by
        // construction; collisions fail the explicit duplicate check).
        let entity = anim_core::NodeId::from_u128(p.id);
        // Freshly spawned (age <= 1): previous_position is fabricated
        // (spawn origin), NOT a real previous frame → invalid velocity.
        let velocity_valid = history_valid && p.age_ticks > 1;
        items.push(DrawItem {
            entity,
            draw_index: 0,
            layer_order: crate::graph::PARTICLE_LAYER_ORDER,
            material_pass: MATERIAL_TRANSPARENT,
            view_depth: authored.map_or(p.position[2], |camera| {
                camera.view.transform_point3(Vec3::from_array(p.position)).z
            }),
            current_transform: particle_transform(p.position, p.rotation, p.size),
            previous_transform: particle_transform(p.previous_position, p.rotation, p.size),
            alpha_mode: AlphaMode::Premultiplied,
            opacity: 1.0,
            tint: [1.0, 1.0, 1.0, 1.0],
            velocity_valid,
            // Particles are geometry the simulation invented; there is no
            // authored artwork behind one, so they keep the quad path.
            asset: None,
        });
    }

    // ---- 4. unique (entity, draw_index) sort identities ----
    let mut keys: Vec<(anim_core::NodeId, u32)> =
        items.iter().map(|i| (i.entity, i.draw_index)).collect();
    keys.sort_unstable();
    let dup =
        keys.iter().zip(keys.iter().skip(1)).find_map(|(a, b)| (a == b).then_some(*a));
    if let Some((entity, index)) = dup {
        return Err(RenderError::DuplicateSortIdentity(entity.to_string(), index));
    }

    // ---- validate alpha modes ----
    for item in &items {
        validate_alpha_mode(item.alpha_mode)?;
    }

    // ---- 5. stable total sort (§15.7) ----
    sort_items_total(&mut items)?;

    Ok(RenderFrame {
        scene_id: scene.scene_id,
        revision: scene.revision,
        tick: sim.tick,
        position: scene.position,
        camera_post: authored.and_then(crate::camera::CameraView::camera_post).map(
            |mut sample| {
                sample.optics.motion_history_valid &= history_valid && !cut;
                sample
            },
        ),
        items,
        prop_trails,
        meshes: BTreeMap::new(),
        camera: CameraMatrices {
            current_view_proj: view_proj,
            previous_view_proj: if previous.history.valid
                && !(cut && (timeline_cut || authored.is_some()))
            {
                previous.history.previous_view_proj
            } else {
                view_proj
            },
        },
        camera_id: active_id,
        cut,
        character_rigs,
        cel_indices,
        topology_changed,
        quality,
    })
}

/// Extract saved scene artwork, including rigid and weighted character bindings,
/// from the same evaluated scene and simulation pose.
pub fn extract_project_frame(
    scene: &anim_project::SceneData,
    snapshot: &SceneSnapshot,
    sim: &anim_sim::state::SimulationFrame,
    previous: &PreviousFrameState,
    quality: RenderQuality,
    camera: Option<&crate::camera::CameraView>,
    timeline_cut: bool,
) -> RenderResult<RenderFrame> {
    extract_project_frame_for_view(
        scene,
        snapshot,
        sim,
        previous,
        quality,
        camera,
        None,
        timeline_cut,
    )
}

/// `extract_project_frame` for an explicitly named shot camera. Two-shot
/// transitions evaluate both cameras against the SAME solved world, one
/// `PreviousFrameState` per view.
#[allow(clippy::too_many_arguments)]
pub fn extract_project_frame_for_view(
    scene: &anim_project::SceneData,
    snapshot: &SceneSnapshot,
    sim: &anim_sim::state::SimulationFrame,
    previous: &PreviousFrameState,
    quality: RenderQuality,
    camera: Option<&crate::camera::CameraView>,
    camera_node: Option<anim_core::NodeId>,
    timeline_cut: bool,
) -> RenderResult<RenderFrame> {
    let mut frame = extract_frame_with_view(
        snapshot,
        sim,
        previous,
        quality,
        camera,
        camera_node,
        timeline_cut,
    )?;
    crate::draw_bones::apply_scene_character_pose(
        &mut frame,
        scene,
        snapshot,
        sim,
        previous,
        camera.is_some_and(|camera| camera.perspective),
    )?;
    Ok(frame)
}

/// Validate one evaluated node's finite inputs (transform, z, opacity).
fn validate_node_finiteness(node: &EvaluatedNode) -> RenderResult<()> {
    for row in 0..3 {
        for col in 0..3 {
            if !node.world_transform[row][col].is_finite() {
                return Err(RenderError::NaNTransform(node.id.to_string(), 0));
            }
        }
    }
    if !node.z.is_finite() || node.physical_depth.is_some_and(|depth| !depth.is_finite()) {
        return Err(RenderError::NaNTransform(node.id.to_string(), 0));
    }
    if !node.opacity.is_finite() || !(0.0..=1.0).contains(&node.opacity) {
        return Err(RenderError::InvalidOpacity(node.opacity));
    }
    Ok(())
}

/// Quantize the project draw-order z into layer_order (documented units).
fn quantize_layer(z: f64, entity: anim_core::NodeId) -> RenderResult<i32> {
    let scaled = z * LAYER_QUANTUM;
    if !scaled.is_finite() || scaled > i32::MAX as f64 || scaled < i32::MIN as f64 {
        return Err(RenderError::NaNTransform(entity.to_string(), 0));
    }
    // One bound, one constant: content must stay strictly below the
    // particle band, or "particles on top" silently stops being true.
    if scaled.round() >= crate::graph::PARTICLE_LAYER_ORDER as f64 {
        return Err(RenderError::ZOutOfRange(entity.to_string(), z));
    }
    Ok(scaled.round() as i32)
}

/// Stable total comparator (§15.7): (layer_order ASC, quantized view
/// depth DESC, material_pass ASC, entity ASC, draw_index ASC). Rust's
/// `sort_by` is stable and this comparator is a strict weak order over
/// every field pair → total, hash-free, timing-free ordering.
pub fn sort_items_total(items: &mut [DrawItem]) -> RenderResult<()> {
    // Quantize depths FIRST so a failure cannot reorder anything.
    let quantized: RenderResult<Vec<i32>> =
        items.iter().map(|i| quantize_view_depth(i.view_depth)).collect();
    let quantized = quantized?;

    let mut staged: Vec<(i32, DrawItem)> =
        items.iter().copied().zip(quantized).map(|(item, depth)| (depth, item)).collect();
    staged.sort_by(|a, b| {
        a.1.layer_order
            .cmp(&b.1.layer_order)
            .then_with(|| a.0.cmp(&b.0).reverse()) // depth DESCENDING
            .then_with(|| a.1.material_pass.cmp(&b.1.material_pass))
            .then_with(|| a.1.entity.cmp(&b.1.entity))
            .then_with(|| a.1.draw_index.cmp(&b.1.draw_index))
    });
    for (slot, (_, item)) in items.iter_mut().zip(staged) {
        *slot = item;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{AssetId, FramePos, NodeId, Rational, Revision, SceneId};
    use anim_scene::hierarchy::IDENTITY;
    use anim_sim::clock::SimTick;

    fn node(
        id: NodeId,
        z: f64,
        opacity: f64,
        visible: bool,
        with_asset: bool,
    ) -> EvaluatedNode {
        EvaluatedNode {
            id,
            parent: None,
            world_transform: IDENTITY,
            z,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity,
            visible,
            asset: if with_asset { Some(AssetId::from_u128(1)) } else { None },
        }
    }

    fn snapshot(
        nodes: Vec<EvaluatedNode>,
        cameras: Vec<anim_scene::snapshot::EvaluatedCamera>,
    ) -> SceneSnapshot {
        SceneSnapshot {
            scene_id: SceneId::new_v4(),
            revision: Revision(7),
            position: FramePos::new(0, Rational::zero()).unwrap(),
            time: Rational::zero(),
            nodes: nodes.into(),
            cameras: cameras.into(),
            audio_cues: Vec::new().into(),
            simulation_inputs: Vec::new().into(),
            events: Vec::new().into(),
            character_rigs: Default::default(),
        }
    }

    fn active_camera(id: NodeId) -> anim_scene::snapshot::EvaluatedCamera {
        anim_scene::snapshot::EvaluatedCamera {
            id,
            center_x: 0.0,
            center_y: 0.0,
            rotation: 0.0,
            zoom: 1.0,
            active: true,
        }
    }

    fn particle(
        id: u128,
        emitter: NodeId,
        position: [f32; 3],
        age: u64,
    ) -> anim_sim::state::ParticleDraw {
        anim_sim::state::ParticleDraw {
            id,
            emitter,
            position,
            previous_position: position,
            size: 0.2,
            rotation: 0.0,
            age_ticks: age,
            age_frac: 0.5,
        }
    }

    fn sim_frame(
        tick: i64,
        particles: Vec<anim_sim::state::ParticleDraw>,
        bodies: Vec<anim_sim::state::BodyTransform>,
    ) -> anim_sim::state::SimulationFrame {
        anim_sim::state::SimulationFrame {
            tick: SimTick(tick),
            particles,
            bodies,
            characters: Vec::new(),
            combat: None,
            prop_trails: BTreeMap::new(),
        }
    }

    #[test]
    fn combat_prop_uses_solved_transform_and_keeps_scene_layer() {
        use anim_sim::stages::combat::{CombatFrame, PropFrame};
        let id = NodeId::from_u128(18);
        let scene = snapshot(vec![node(id, 2.0, 1.0, true, true)], Vec::new());
        let mut sim = sim_frame(1, Vec::new(), Vec::new());
        let previous = PreviousFrameState::fresh();
        let authored =
            extract_frame(&scene, &sim, &previous, RenderQuality::Export).unwrap();
        sim.combat = Some(CombatFrame {
            props: vec![PropFrame {
                weapon: NodeId::from_u128(1).0,
                entity: id,
                affine: [std::f64::consts::FRAC_PI_2, 2.0, 2.0, 7.0, 8.0, 9.0],
                tip: [7.0, 10.0],
                trail: Vec::new(),
                trail_spec: None,
                attached: true,
            }],
            ..CombatFrame::default()
        });
        let resolved =
            extract_frame(&scene, &sim, &previous, RenderQuality::Export).unwrap();
        assert_eq!(resolved.items[0].layer_order, authored.items[0].layer_order);
        assert_eq!(resolved.items[0].view_depth, 9.0);
        let tip = resolved.items[0].current_transform.transform_point3(Vec3::X);
        assert!((tip - Vec3::new(7.0, 10.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn only_visible_asset_bearing_nodes_draw() {
        let a = NodeId::new_v4();
        let b = NodeId::new_v4();
        let c = NodeId::new_v4();
        let scene = snapshot(
            vec![
                node(a, 0.0, 1.0, true, true),
                node(b, 1.0, 1.0, false, true),
                node(c, 2.0, 1.0, true, false),
            ],
            Vec::new(),
        );
        let frame = extract_frame(
            &scene,
            &sim_frame(4, Vec::new(), Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        assert_eq!(frame.items.len(), 1);
        assert_eq!(frame.items[0].entity, a);
        assert_eq!(frame.items[0].material_pass, MATERIAL_ORDERED_2D);
        assert_eq!(frame.items[0].alpha_mode, AlphaMode::Straight);
        assert_eq!(frame.revision.0, 7);
        assert_eq!(frame.tick, SimTick(4));
    }

    #[test]
    fn layer_order_quantizes_z_and_sorts_ascending() {
        let a = NodeId::new_v4();
        let b = NodeId::new_v4();
        let scene = snapshot(
            vec![node(a, 5.0, 1.0, true, true), node(b, -3.0, 1.0, true, true)],
            Vec::new(),
        );
        let frame = extract_frame(
            &scene,
            &sim_frame(1, Vec::new(), Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        assert_eq!(frame.items.len(), 2);
        // backward z first (ASC layer order)
        assert_eq!(frame.items[0].entity, b);
        assert_eq!(frame.items[0].layer_order, -3 * 4096);
        assert_eq!(frame.items[1].entity, a);
        assert_eq!(frame.items[1].layer_order, 5 * 4096);
    }

    #[test]
    fn transparent_sort_is_depth_descending_within_a_layer() {
        let e = NodeId::new_v4();
        let far = particle(101, e, [0.0, 0.0, 4.0], 5);
        let near = particle(102, e, [1.0, 1.0, 1.0], 5);
        let scene = snapshot(Vec::new(), Vec::new());
        let frame = extract_frame(
            &scene,
            &sim_frame(2, vec![far, near], Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        // same layer, same material: depth 4 FIRST (far back), then 1
        assert!(frame.items[0].view_depth > frame.items[1].view_depth);
        assert_eq!(frame.items[0].view_depth, 4.0);
        assert_eq!(frame.items[1].view_depth, 1.0);
        assert_eq!(frame.items[0].material_pass, MATERIAL_TRANSPARENT);
    }

    #[test]
    fn equal_depth_ties_fall_through_material_then_entity() {
        // same layer (particles), same depth → material asc, then entity asc
        let newer = NodeId::new_v4();
        let p_hi_entity = particle(901, newer, [0.0, 0.0, 2.5], 3);
        let p_lo_entity = particle(900, newer, [1.0, 1.0, 2.5], 3);
        let scene = snapshot(Vec::new(), Vec::new());
        let frame = extract_frame(
            &scene,
            &sim_frame(3, vec![p_lo_entity, p_hi_entity], Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        // both candidates stay in particle band; entity 0x?? low first
        let e_ids: Vec<NodeId> = frame.items.iter().map(|i| i.entity).collect();
        assert_eq!(e_ids[0], NodeId::from_u128(900));
        assert_eq!(e_ids[1], NodeId::from_u128(901));
    }

    #[test]
    fn particles_render_in_the_top_layer_band() {
        let big_z_node = node(NodeId::new_v4(), 100_000.0, 1.0, true, true);
        let e = NodeId::new_v4();
        let scene = snapshot(vec![big_z_node], Vec::new());
        let frame = extract_frame(
            &scene,
            &sim_frame(1, vec![particle(5, e, [0.0; 3], 3)], Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        assert_eq!(frame.items.len(), 2);
        // The node's layer (100000 × 4096) is still below the particle
        // band → node first, particle LAST (transparent on top).
        assert_eq!(frame.items[1].material_pass, MATERIAL_TRANSPARENT);
        assert_eq!(frame.items[0].material_pass, MATERIAL_ORDERED_2D);
        assert!(frame.items[1].layer_order >= crate::graph::PARTICLE_LAYER_ORDER);
    }

    #[test]
    fn z_beyond_the_particle_band_is_refused_not_silently_on_top() {
        // ADR-0022 T2.f item 22: at z >= PARTICLE_LAYER_ORDER /
        // LAYER_QUANTUM (~131071.99) the node's quantized layer reaches
        // the particle band and particles silently STOP drawing on top.
        // 140_000 was accepted by the pre-fix i32-range check (it fits
        // i32 at 573,440,000) — the guarantee was broken, not refused.
        let node_big = node(NodeId::from_u128(4242), 140_000.0, 1.0, true, true);
        let scene = snapshot(vec![node_big], Vec::new());
        let result = extract_frame(
            &scene,
            &sim_frame(1, Vec::new(), Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        );
        assert!(
            matches!(result, Err(crate::error::RenderError::ZOutOfRange(..))),
            "z beyond MAX_SCENE_Z must be a typed refusal, got {result:?}"
        );
        // The bound is exactly what the quantum and band constants imply,
        // with NO tolerance: the previous assertion allowed a full 1.0 of
        // drift, and 1.0 is wider than the gap between the safe edge
        // (131071.9998) and the first unsafe integer (131072.0) — so the
        // setting that defeats "particles on top" passed the check written
        // to catch it (ADR-0023).
        assert_eq!(
            crate::graph::MAX_SCENE_Z,
            (crate::graph::PARTICLE_LAYER_ORDER / crate::graph::LAYER_QUANTUM as i32)
                as f64,
            "MAX_SCENE_Z must BE the derivation, not a copy of it"
        );
        // And the guard is live at the boundary, not just numerically equal:
        // the largest accepted z, and the next one up refused.
        let at_bound =
            node(NodeId::from_u128(4243), crate::graph::MAX_SCENE_Z, 1.0, true, true);
        extract_frame(
            &snapshot(vec![at_bound], Vec::new()),
            &sim_frame(1, Vec::new(), Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .expect(
            "z exactly at MAX_SCENE_Z must extract - refusing it would be a \
                 silent regression of authored content",
        );
        let just_over =
            node(NodeId::from_u128(4244), crate::graph::MAX_SCENE_Z + 1.0, 1.0, true, true);
        let over = extract_frame(
            &snapshot(vec![just_over], Vec::new()),
            &sim_frame(1, Vec::new(), Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        );
        assert!(
            matches!(over, Err(crate::error::RenderError::ZOutOfRange(..))),
            "z = MAX_SCENE_Z + 1 must be a typed refusal; if it extracts, the \
             particle band is reachable again and particles stop drawing on top \
             silently (got {over:?})"
        );
    }

    #[test]
    fn duplicate_identity_fails_extraction() {
        let n = NodeId::new_v4();
        // a particle whose derived id collides with the node's identity
        let colliding = particle(n.0.as_u128(), n, [0.0; 3], 2);
        let scene = snapshot(vec![node(n, 0.0, 1.0, true, true)], Vec::new());
        let err = extract_frame(
            &scene,
            &sim_frame(1, vec![colliding], Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap_err();
        assert!(matches!(err, RenderError::DuplicateSortIdentity(_, _)));
    }

    #[test]
    fn invalid_node_data_fails_typed() {
        let bad_transform = node(NodeId::new_v4(), 0.0, 1.0, true, true);
        let mut bad = bad_transform.clone();
        bad.world_transform = [[1.0, 0.0, 0.0], [0.0, 1.0, f64::NAN], [0.0, 0.0, 1.0]];
        let scene = snapshot(vec![bad], Vec::new());
        assert!(matches!(
            extract_frame(
                &scene,
                &sim_frame(1, Vec::new(), Vec::new()),
                &PreviousFrameState::fresh(),
                RenderQuality::Preview
            )
            .unwrap_err(),
            RenderError::NaNTransform(_, _)
        ));

        let bad_opacity = node(NodeId::new_v4(), 0.0, 1.5, true, true);
        let scene = snapshot(vec![bad_opacity], Vec::new());
        assert!(matches!(
            extract_frame(
                &scene,
                &sim_frame(1, Vec::new(), Vec::new()),
                &PreviousFrameState::fresh(),
                RenderQuality::Preview
            )
            .unwrap_err(),
            RenderError::InvalidOpacity(_)
        ));

        let extreme_z = node(NodeId::new_v4(), 1e18, 1.0, true, true);
        let scene = snapshot(vec![extreme_z], Vec::new());
        assert!(matches!(
            extract_frame(
                &scene,
                &sim_frame(1, Vec::new(), Vec::new()),
                &PreviousFrameState::fresh(),
                RenderQuality::Preview
            )
            .unwrap_err(),
            RenderError::NaNTransform(_, _)
        ));

        let bad_particle = particle(7, NodeId::new_v4(), [f32::NAN, 0.0, 0.0], 2);
        let scene = snapshot(Vec::new(), Vec::new());
        assert!(matches!(
            extract_frame(
                &scene,
                &sim_frame(1, vec![bad_particle], Vec::new()),
                &PreviousFrameState::fresh(),
                RenderQuality::Preview
            )
            .unwrap_err(),
            RenderError::NaNTransform(_, _)
        ));
    }

    #[test]
    fn bodies_override_their_nodes_transform() {
        let n = NodeId::new_v4();
        let body = anim_sim::state::BodyTransform {
            id: n,
            current: [3.0, -1.0, 0.0],
            previous: [2.5, -1.0, 0.0],
        };
        let scene = snapshot(vec![node(n, 0.0, 1.0, true, true)], Vec::new());
        let frame = extract_frame(
            &scene,
            &sim_frame(9, Vec::new(), vec![body]),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        let item = &frame.items[0];
        let col3 = item.current_transform.to_cols_array_2d()[3];
        assert_eq!((col3[0], col3[1]), (3.0, -1.0));
        let prev3 = item.previous_transform.to_cols_array_2d()[3];
        assert_eq!((prev3[0], prev3[1]), (2.5, -1.0));
    }

    #[test]
    fn nonfinite_body_fails_extraction() {
        let body = anim_sim::state::BodyTransform {
            id: NodeId::new_v4(),
            current: [f32::INFINITY, 0.0, 0.0],
            previous: [0.0; 3],
        };
        let scene = snapshot(Vec::new(), Vec::new());
        assert!(matches!(
            extract_frame(
                &scene,
                &sim_frame(1, Vec::new(), vec![body]),
                &PreviousFrameState::fresh(),
                RenderQuality::Preview
            )
            .unwrap_err(),
            RenderError::NaNTransform(_, _)
        ));
    }

    #[test]
    fn fresh_history_gives_no_valid_velocity_and_no_cut() {
        let n = NodeId::new_v4();
        let scene = snapshot(vec![node(n, 0.0, 1.0, true, true)], vec![active_camera(n)]);
        let frame = extract_frame(
            &scene,
            &sim_frame(1, Vec::new(), Vec::new()),
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        assert!(!frame.cut);
        assert!(!frame.items[0].velocity_valid);
        assert_eq!(frame.camera_id, Some(n));
    }

    #[test]
    fn multiple_active_cameras_fail() {
        let id = NodeId::new_v4();
        let scene =
            snapshot(Vec::new(), vec![active_camera(id), active_camera(NodeId::new_v4())]);
        assert!(matches!(
            extract_frame(
                &scene,
                &sim_frame(1, Vec::new(), Vec::new()),
                &PreviousFrameState::fresh(),
                RenderQuality::Preview
            )
            .unwrap_err(),
            RenderError::InvalidSnapshot(_)
        ));
    }

    #[test]
    fn velocity_validity_follows_history_and_spawnage() {
        let body_node = NodeId::new_v4();
        let emitter = NodeId::new_v4();
        let scene = snapshot(vec![node(body_node, 0.0, 1.0, true, true)], Vec::new());
        let sim = sim_frame(
            2,
            vec![
                particle(11, emitter, [0.0; 3], 2), // mature
                particle(12, emitter, [1.0; 3], 1), // freshly spawned
            ],
            vec![anim_sim::state::BodyTransform {
                id: body_node,
                current: [0.0; 3],
                previous: [0.0; 3],
            }],
        );

        // history invalid → NOTHING has valid velocity
        let fresh = extract_frame(
            &scene,
            &sim,
            &PreviousFrameState::fresh(),
            RenderQuality::Preview,
        )
        .unwrap();
        assert!(fresh.items.iter().all(|i| !i.velocity_valid));
        assert!(!fresh.cut);

        // record a successful submission → next extraction has history
        let mut previous = PreviousFrameState::fresh();
        previous.record_successful_submission(&fresh, 0);
        previous.previous_node_transforms.insert(body_node, glam::Mat4::IDENTITY);

        let valid = extract_frame(&scene, &sim, &previous, RenderQuality::Preview).unwrap();
        let by_entity: BTreeMap<NodeId, bool> =
            valid.items.iter().map(|i| (i.entity, i.velocity_valid)).collect();
        assert!(by_entity[&anim_core::NodeId::from_u128(11)]);
        assert!(
            !by_entity[&anim_core::NodeId::from_u128(12)],
            "freshly spawned must be velocity-invalid"
        );
        assert!(by_entity[&body_node], "bodies carry sim-tracked pairs");
        assert!(!valid.cut, "same camera id → no cut");
    }

    #[test]
    fn camera_identity_change_is_a_cut() {
        let cam_a = active_camera(NodeId::new_v4());
        let cam_b = active_camera(NodeId::new_v4());

        // Previous: valid history rendered cam_a.
        let mut previous = PreviousFrameState::fresh();
        previous.history.valid = true;
        previous.previous_camera_id = Some(cam_a.id);
        previous.history.previous_tick = Some(SimTick(1));

        let scene = snapshot(Vec::new(), vec![cam_b.clone()]);
        let frame = extract_frame(
            &scene,
            &sim_frame(2, Vec::new(), Vec::new()),
            &previous,
            RenderQuality::Preview,
        )
        .unwrap();
        assert!(frame.cut, "camera identity changed → cut");
        assert_eq!(frame.camera_id, Some(cam_b.id));

        // Same camera → no cut
        let scene_same = snapshot(Vec::new(), vec![cam_a.clone()]);
        let no_cut = extract_frame(
            &scene_same,
            &sim_frame(3, Vec::new(), Vec::new()),
            &previous,
            RenderQuality::Preview,
        )
        .unwrap();
        assert!(!no_cut.cut);
    }

    #[test]
    fn authored_camera_motion_uses_only_submitted_history_and_resets_at_a_cut() {
        let cam = active_camera(NodeId::new_v4());
        let scene = snapshot(Vec::new(), vec![cam]);
        let sample = |x| crate::camera::CameraView {
            view_proj: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            view: Mat4::IDENTITY,
            close_up: false,
            perspective: false,
            optics: None,
        };
        let extract = |previous: &PreviousFrameState, x, tick, cut| {
            extract_frame_with_camera(
                &scene,
                &sim_frame(tick, Vec::new(), Vec::new()),
                previous,
                RenderQuality::Export,
                Some(&sample(x)),
                cut,
            )
            .unwrap()
        };
        let mut previous = PreviousFrameState::fresh();
        let first = extract(&previous, 0.0, 0, false);
        assert_eq!(first.camera.current_view_proj, first.camera.previous_view_proj);
        previous.record_successful_submission(&first, 0);
        let dropped = extract(&previous, -0.25, 1, false);
        let pan = extract(&previous, -0.5, 2, false);
        assert_ne!(dropped.camera.current_view_proj, pan.camera.previous_view_proj);
        assert_eq!(pan.camera.previous_view_proj, first.camera.current_view_proj);
        assert_eq!(
            pan.camera.current_view_proj.w_axis.x - pan.camera.previous_view_proj.w_axis.x,
            -0.5
        );
        let cut = extract(&previous, 0.75, 3, true);
        assert!(cut.cut);
        assert_eq!(cut.camera.current_view_proj, cut.camera.previous_view_proj);
        previous.record_successful_submission(&cut, 0);
        let next = extract(&previous, 0.5, 4, false);
        assert_eq!(next.camera.previous_view_proj, cut.camera.current_view_proj);

        for reason in [
            crate::camera::HistoryInvalidation::ProjectionChange,
            crate::camera::HistoryInvalidation::TargetResize,
            crate::camera::HistoryInvalidation::DiscontinuousSeek,
        ] {
            previous.history.invalidate(&reason);
            let frame = extract(&previous, -0.75, 5, false);
            assert_eq!(frame.camera.current_view_proj, frame.camera.previous_view_proj);
        }
    }

    #[test]
    fn record_commits_camera_pair_and_cut_serial() {
        let cam = active_camera(NodeId::new_v4());
        let mut previous = PreviousFrameState::fresh();
        let scene = snapshot(Vec::new(), vec![cam.clone()]);
        // history invalid → cut false, but submission records the camera
        let frame = extract_frame(
            &scene,
            &sim_frame(1, Vec::new(), Vec::new()),
            &previous,
            RenderQuality::Preview,
        )
        .unwrap();
        let before_serial = previous.history.cut_serial;
        previous.record_successful_submission(&frame, 42);
        assert_eq!(previous.previous_camera_id, Some(cam.id));
        assert!(previous.history.valid);
        assert_eq!(previous.history.previous_tick, Some(SimTick(1)));
        assert_eq!(previous.history.target_generation, 42);
        assert_eq!(previous.history.cut_serial, before_serial, "no cut → serial unchanged");

        // camera SWITCH next frame → cut detected + serial bumps on record
        let cam2 = active_camera(NodeId::new_v4());
        let scene2 = snapshot(Vec::new(), vec![cam2.clone()]);
        let frame2 = extract_frame(
            &scene2,
            &sim_frame(2, Vec::new(), Vec::new()),
            &previous,
            RenderQuality::Preview,
        )
        .unwrap();
        assert!(frame2.cut);
        previous.record_successful_submission(&frame2, 43);
        assert_eq!(previous.history.cut_serial, before_serial + 1);
        assert_eq!(previous.previous_camera_id, Some(cam2.id));
    }
}
