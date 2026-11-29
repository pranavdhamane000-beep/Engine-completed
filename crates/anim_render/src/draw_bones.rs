//! Apply solved character poses and face deformation to extracted artwork.
//!
//! Render-side responsibility ends HERE: the packet arrives pre-computed by
//! the solver layer because spec §47 prohibits this crate from solving faces.
//! What lives here is the draw-list discipline - uniqueness refusals, the
//! identity no-op, and the velocity-pair rule.
//!
//! The pair rule, stated plainly because it is a simplification: BOTH sides
//! of the transform pair receive the same deform. Deforming only the current
//! transform would publish a full frame's worth of bogus inter-frame motion
//! into the velocity path; deforming both means velocity reflects the node's
//! own movement but NOT the deform's. The passes that consume extracted
//! items today (ordered_2d/transparent, pinned by
//! `production_extraction_never_feeds_the_mrt_or_alpha_test_paths`) never
//! read velocity, so today's pixels are unaffected either way - the choice
//! is made for the day one does.

use crate::draw_list::{PreviousFrameState, RenderFrame};
use crate::error::{RenderError, RenderResult};
use crate::skinning::{mesh_geometry, topology_version, MeshKey};
use anim_core::NodeId;
use anim_scene::face_deform::FaceDeformPacket;
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

pub(crate) fn apply_scene_character_pose(
    frame: &mut RenderFrame,
    scene: &anim_project::SceneData,
    snapshot: &anim_scene::snapshot::SceneSnapshot,
    sim: &anim_sim::state::SimulationFrame,
    previous: &PreviousFrameState,
    perspective: bool,
) -> RenderResult<()> {
    if sim.characters.is_empty() || scene.characters.is_empty() {
        return Ok(());
    }
    let solved: BTreeMap<_, _> = sim
        .characters
        .iter()
        .flat_map(|character| &character.world_affines)
        .map(|(id, affine)| (NodeId::from_u128(*id), *affine))
        .collect();
    let solved_mat4 = solved
        .iter()
        .map(|(&bone, &affine)| (bone, character_affine_to_mat4(affine)))
        .collect();
    let mut rigid = BTreeMap::new();
    let mut skins = BTreeMap::new();
    for (owner, default) in &scene.characters {
        let selected = snapshot.character_rigs.get(owner).copied();
        let binding = match selected {
            Some(rig_id) if rig_id == default.rig_id.as_u128() => Some(default),
            Some(rig_id) => scene.character_variants.get(owner).and_then(|variants| {
                variants
                    .iter()
                    .find(|(id, _)| id.as_u128() == rig_id)
                    .map(|(_, binding)| binding)
            }),
            None => Some(default),
        };
        let Some(binding) = binding else {
            continue;
        };
        rigid.extend(
            binding
                .bindings
                .iter()
                .filter(|(art, _)| !binding.skins.contains_key(art))
                .map(|(&art, entry)| (art, entry.bone)),
        );
        skins.extend(binding.skins.iter().map(|(&art, skin)| (art, skin)));
    }
    let authored: BTreeMap<_, _> =
        snapshot.nodes.iter().map(|node| (node.id, node.clone())).collect();
    let depth_scale = if perspective { 1.0 } else { 0.0 };
    apply_character_attachments(frame, &solved_mat4, &authored, &rigid, depth_scale)?;
    if skins.is_empty() {
        return Ok(());
    }
    let authored_depths = authored
        .iter()
        .map(|(&id, node)| (id, node.physical_depth.unwrap_or(node.z)))
        .collect();
    for item in frame.items.iter().filter(|item| item.asset.is_some()) {
        let Some(skin) = skins.get(&item.entity) else { continue };
        let key = MeshKey { entity: item.entity, draw_index: item.draw_index };
        let history =
            previous.previous_mesh(frame, key, topology_version(skin), skin.vertices.len());
        let depth =
            authored[&item.entity].physical_depth.unwrap_or(authored[&item.entity].z);
        let z = if perspective { -(depth as f32) } else { 0.0 };
        let deformation = match (
            scene.skin_deformations.get(&item.entity),
            authored[&item.entity].deformation.as_deref(),
        ) {
            (Some(spec), Some(resolved)) => Some((spec, resolved)),
            (None, None) => None,
            _ => {
                return Err(RenderError::InvalidSnapshot(format!(
                    "artwork {} has mismatched deformation data",
                    item.entity
                )))
            }
        };
        let geometry = mesh_geometry(
            skin,
            deformation,
            &solved,
            &authored_depths,
            history,
            z,
            depth_scale,
        )?;
        frame.meshes.insert(key, geometry);
    }
    Ok(())
}

/// Rigid-attachment substitution for a bound artwork child of a solved pivot.
///
/// `solved_pivot` and `authored_pivot` are world matrices of the SAME joint in
/// the solved and authored poses; `authored_art` is the artwork child's authored
/// world matrix. The child's solved world is:
///
///   solvedPivotWorld × inverse(authoredPivotWorld) × authoredArtWorld
///
/// Identity oracle: if solved_pivot == authored_pivot, the result equals
/// authored_art exactly. Translation-only substitution would lose rest
/// rotation and trimmed cell offsets, so the full affine is kept.
pub fn rigid_attachment(
    solved_pivot: &Mat4,
    authored_pivot: &Mat4,
    authored_art: &Mat4,
) -> RenderResult<Mat4> {
    if !solved_pivot.is_finite() || !authored_pivot.is_finite() || !authored_art.is_finite()
    {
        return Err(RenderError::NaNTransform("rigid_attachment input".into(), 0));
    }
    let inverse = authored_pivot.inverse();
    if !inverse.is_finite() {
        return Err(RenderError::InvalidSnapshot(
            "authored pivot world is not invertible".into(),
        ));
    }
    Ok(solved_pivot * inverse * authored_art)
}

/// Apply rigid-attachment substitutions to every named draw item. Each key
/// is an artwork child entity; the tuple is `(solved_pivot, authored_pivot,
/// authored_art_world)`. A missing item is skipped; a duplicate is refused
/// (picking by enumeration order would be nondeterministic). Depth and z are
/// untouched here — the caller retains the evaluated z mapping.
pub fn apply_rigid_attachments(
    frame: &mut RenderFrame,
    attachments: &BTreeMap<NodeId, (Mat4, Mat4, Mat4)>,
) -> RenderResult<()> {
    for (entity, (solved, authored, art_world)) in attachments {
        let matches: Vec<usize> = frame
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.entity == *entity)
            .map(|(i, _)| i)
            .collect();
        match matches.len() {
            0 => continue,
            1 => {}
            n => {
                return Err(RenderError::InvalidSnapshot(format!(
                    "artwork {entity} has {n} draw items - refusing ambiguous attachment"
                )))
            }
        }
        let solved_art = rigid_attachment(solved, authored, art_world)?;
        let index = matches[0];
        // Both sides of the pair receive the same rigid motion (velocity-pair
        // rule from the face module); velocity reflects the node's own
        // movement, not the attachment.
        frame.items[index].current_transform = solved_art;
        frame.items[index].previous_transform = solved_art;
    }
    Ok(())
}

/// Reconstruct a Mat4 from the character packet's affine tuple
/// `[rotation, scale_x, scale_y, tx, ty, depth]` (row-major trs_matrix).
pub fn character_affine_to_mat4(a: [f64; 6]) -> Mat4 {
    let [rot, sx, sy, tx, ty, depth] = a;
    let c = rot.cos() as f32;
    let s = rot.sin() as f32;
    Mat4::from_cols_array(&[
        c * sx as f32,
        s * sx as f32,
        0.0,
        0.0,
        -s * sy as f32,
        c * sy as f32,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        tx as f32,
        ty as f32,
        depth as f32,
        1.0,
    ])
}

/// Apply solved character transforms to all artwork children bound to rig
/// pivots. Each binding is `(art_node -> bone_node)`. For each visible art
/// node whose parent is a bound bone, the solved world is:
/// `solvedPivot × inverse(authoredPivot) × authoredArt` (full affine).
///
/// `solved_world_by_bone` maps bone NodeId -> solved Mat4, built from the
/// character packet. `authored` is the scene snapshot (gives authored pivot
/// and art world matrices). A bone missing from the solved packet is skipped
/// (no solved pose -> no substitution); ambiguous/dual bindings are refused.
pub fn apply_character_attachments(
    frame: &mut RenderFrame,
    solved_world_by_bone: &BTreeMap<anim_core::NodeId, Mat4>,
    authored_nodes: &std::collections::BTreeMap<
        anim_core::NodeId,
        anim_scene::snapshot::EvaluatedNode,
    >,
    bindings: &BTreeMap<anim_core::NodeId, anim_core::NodeId>,
    depth_scale: f32,
) -> RenderResult<()> {
    // Detect dual ownership: the same art node bound to more than one bone
    // is impossible in a BTreeMap, but a bone used as an art node AND a pivot
    // is a conflict — refuse rather than guess.
    for (art, bone) in bindings {
        if bindings.contains_key(bone) {
            return Err(RenderError::InvalidSnapshot(format!(
                "node {bone} is both a rig pivot and a bound artwork child"
            )));
        }
        let solved = match solved_world_by_bone.get(bone) {
            Some(s) => s,
            None => continue, // bone not solved this frame -> no substitution
        };
        let art_node = match authored_nodes.get(art) {
            Some(n) => n,
            None => continue,
        };
        let pivot_node = match authored_nodes.get(bone) {
            Some(n) => n,
            None => continue,
        };
        let authored_art = crate::draw_list::mat4_from_mat3(&art_node.world_transform);
        let authored_pivot = crate::draw_list::mat4_from_mat3(&pivot_node.world_transform);
        let mut solved_art = rigid_attachment(solved, &authored_pivot, &authored_art)?;
        let depth_delta =
            solved.w_axis.z - pivot_node.physical_depth.unwrap_or(pivot_node.z) as f32;
        // Substitute only on items that actually exist for this art entity.
        let mut applied = false;
        for item in frame.items.iter_mut() {
            if item.entity == *art {
                solved_art.w_axis.z =
                    item.current_transform.w_axis.z - depth_delta * depth_scale;
                item.current_transform = solved_art;
                item.previous_transform = solved_art;
                applied = true;
            }
        }
        if !applied {
            // No draw item for a hidden/absent variant is a normal skip.
        }
    }
    Ok(())
}

/// Deform every uniquely-drawn part the packet names; ignore the rest.
///
/// * absent node - skipped: a part with no draw item has nothing to move,
///   and the CEL path (`face_draw`) already refuses a bound part it must
///   cull but cannot find; two rules for one absence would only disagree.
/// * duplicate node - refused: moving "the" item when two exist would pick
///   by enumeration order, which is the argument-order nondeterminism the
///   atlas and cel library exist to forbid.
/// * identity entry - skipped, so an empty or all-identity packet provably
///   cannot touch a frame (`empty_packet_leaves_the_frame_byte_identical`).
pub fn apply_face_deform(
    frame: &mut RenderFrame,
    packet: &FaceDeformPacket,
) -> RenderResult<()> {
    for (node, deform) in &packet.parts {
        if deform.is_identity() {
            continue;
        }
        let matches: Vec<usize> = frame
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.entity == *node && !frame.is_prop_trail(item))
            .map(|(index, _)| index)
            .collect();
        match matches.len() {
            0 => continue,
            1 => {}
            n => {
                return Err(RenderError::InvalidSnapshot(format!(
                    "face part {node:?} has {n} draw items - refusing to deform one of them"
                )))
            }
        }
        let index = matches[0];
        let offset = Mat4::from_translation(Vec3::new(
            deform.translation[0],
            deform.translation[1],
            0.0,
        ));
        let scale = Mat4::from_scale(Vec3::new(deform.scale[0], deform.scale[1], 1.0));
        // Local scale first, world offset second: the part grows about
        // its own origin and then slides in the viewport, matching how
        // the zone table's units were authored (normalized screen space).
        // Both sides of the transform pair move together - see the module
        // header for the velocity-pair rule.
        let item = &mut frame.items[index];
        item.current_transform = offset * scale * item.current_transform;
        item.previous_transform = offset * scale * item.previous_transform;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::NodeId;
    use anim_scene::face_deform::PartDeform;

    fn frame_with(node: NodeId, count: usize) -> RenderFrame {
        let camera = crate::CameraMatrices::eval2d(None, 64.0 / 48.0).expect("camera");
        let mut frame = RenderFrame {
            scene_id: anim_core::SceneId::from_u128(1),
            revision: anim_core::Revision::FIRST,
            tick: anim_sim::SimTick(0),
            position: anim_core::FramePos::zero(),
            camera_post: None,
            items: Vec::new(),
            prop_trails: BTreeMap::new(),
            meshes: BTreeMap::new(),
            camera,
            camera_id: None,
            cut: false,
            character_rigs: BTreeMap::new(),
            cel_indices: BTreeMap::new(),
            topology_changed: false,
            quality: crate::RenderQuality::Preview,
        };
        for _ in 0..count {
            frame.items.push(crate::draw_list::DrawItem {
                entity: node,
                draw_index: 0,
                layer_order: 0,
                material_pass: crate::graph::MATERIAL_ORDERED_2D,
                view_depth: 0.0,
                current_transform: Mat4::IDENTITY,
                previous_transform: Mat4::IDENTITY,
                alpha_mode: crate::AlphaMode::Straight,
                opacity: 1.0,
                tint: [1.0, 1.0, 1.0, 1.0],
                velocity_valid: false,
                asset: None,
            });
        }
        frame
    }

    #[test]
    fn empty_packet_leaves_the_frame_byte_identical() {
        let base = frame_with(NodeId::from_u128(8), 2);
        let mut frame = base.clone();
        apply_face_deform(&mut frame, &FaceDeformPacket::default()).expect("infallible");
        assert_eq!(
            frame, base,
            "an empty packet must be a proven no-op - every \
                                 certified fixture takes this path"
        );
        let mut identity = FaceDeformPacket::default();
        identity.parts.insert(
            NodeId::from_u128(99),
            PartDeform { translation: [0.0, 0.0], scale: [1.0, 1.0] },
        );
        let mut frame = base.clone();
        apply_face_deform(&mut frame, &identity).expect("infallible");
        assert_eq!(
            frame, base,
            "an identity entry for an ABSENT node must not \
                                 change anything either"
        );
    }

    #[test]
    fn a_deformed_part_moves_and_both_transform_sides_move_with_it() {
        let node = NodeId::from_u128(8);
        let frame = frame_with(node, 1);
        let other = frame_with(NodeId::from_u128(9), 1);
        let mut mixed = other.clone();
        mixed.items.extend(frame.items.clone());
        let mut packet = FaceDeformPacket::default();
        packet
            .parts
            .insert(node, PartDeform { translation: [0.1, -0.25], scale: [1.05, 1.05] });
        apply_face_deform(&mut mixed, &packet).expect("single item per node");
        let moved = &mixed.items[1];
        assert_eq!(moved.current_transform, moved.previous_transform);
        assert_ne!(moved.current_transform, Mat4::IDENTITY);
        let translation = moved.current_transform.w_axis;
        assert!(
            (translation.x - 0.1).abs() < 1e-6 && (translation.y - (-0.25)).abs() < 1e-6,
            "world offset must land exactly on the packet's numbers: {translation:?}"
        );
        assert_eq!(
            mixed.items[0], other.items[0],
            "an unbound node's item must be untouched - the deform is per part, \
             not global"
        );
    }

    #[test]
    fn a_duplicated_part_is_refused_not_guessed() {
        let node = NodeId::from_u128(8);
        let mut frame = frame_with(node, 2);
        let before = frame.clone();
        let mut packet = FaceDeformPacket::default();
        packet
            .parts
            .insert(node, PartDeform { translation: [0.0, -0.25], scale: [1.0, 1.0] });
        let err = apply_face_deform(&mut frame, &packet)
            .expect_err("two items for one bound node cannot be resolved by order");
        assert!(err.to_string().contains("2 draw items"));
        assert_eq!(frame, before, "a refusal must leave the frame unchanged");
    }

    #[test]
    fn rigid_attachment_identity_oracle() {
        let pivot = Mat4::from_translation(Vec3::new(3.0, 4.0, 0.0))
            * Mat4::from_rotation_z(0.6)
            * Mat4::from_scale(Vec3::new(1.2, 0.8, 1.0));
        let art =
            Mat4::from_translation(Vec3::new(5.0, 1.0, 0.0)) * Mat4::from_rotation_z(0.2);
        // solved == authored => child unchanged, EXACTLY (full affine).
        let result = rigid_attachment(&pivot, &pivot, &art).unwrap();
        let ra = result.to_cols_array();
        let aa = art.to_cols_array();
        for i in 0..16 {
            assert!((ra[i] - aa[i]).abs() < 1e-6);
        }
    }

    #[test]
    fn rigid_attachment_follows_the_solved_pivot_full_affine() {
        let authored_pivot =
            Mat4::from_rotation_z(0.3) * Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0));
        let solved_pivot =
            Mat4::from_rotation_z(0.8) * Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0));
        let art = Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)); // off-center marker
        let result = rigid_attachment(&solved_pivot, &authored_pivot, &art).unwrap();
        // The marker's world position must change with the pivot's rotation,
        // not merely translate — translation-only substitution would fail.
        let authored_result =
            rigid_attachment(&authored_pivot, &authored_pivot, &art).unwrap();
        assert!(
            (result.w_axis - authored_result.w_axis).length() > 1e-3,
            "a rotated solved pivot must move an off-center marker"
        );
    }

    #[test]
    fn rigid_attachment_refuses_non_invertible_pivot() {
        let singular = Mat4::from_scale(Vec3::new(0.0, 1.0, 1.0));
        let err = rigid_attachment(&singular, &singular, &Mat4::IDENTITY);
        assert!(err.is_err(), "a non-invertible authored pivot must be refused");
    }

    #[test]
    fn apply_rigid_attachments_is_per_item_and_refuses_duplicates() {
        let art_node = NodeId::from_u128(12);
        let other = NodeId::from_u128(13);
        let mut frame = frame_with(other, 1);
        frame.items.extend(frame_with(art_node, 2).items);
        let base = frame.clone();
        let mut attachments = BTreeMap::new();
        let pivot = Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0));
        attachments.insert(art_node, (pivot, Mat4::IDENTITY, Mat4::IDENTITY));
        let err = apply_rigid_attachments(&mut frame, &attachments)
            .expect_err("two items for one artwork child is ambiguous");
        assert!(err.to_string().contains("ambiguous"));
        assert_eq!(frame, base, "an ambiguous attachment must leave the frame unchanged");

        // A single item is substituted on both sides of the pair.
        let mut frame = frame_with(art_node, 1);
        apply_rigid_attachments(&mut frame, &attachments).unwrap();
        assert_eq!(frame.items[0].current_transform, pivot);
        assert_eq!(frame.items[0].previous_transform, pivot);
    }

    #[test]
    fn character_affine_round_trips_rotation_and_translation() {
        let a = [0.6f64, 1.2, 0.8, 3.0, -2.0, 0.5];
        let m = character_affine_to_mat4(a);
        let col = m.to_cols_array();
        let c = 0.6f64.cos() as f32;
        let s = 0.6f64.sin() as f32;
        assert!((col[0] - c * 1.2).abs() < 1e-5);
        assert!((col[1] - s * 1.2).abs() < 1e-5);
        assert!((col[12] - 3.0).abs() < 1e-5);
        assert!((col[13] - (-2.0)).abs() < 1e-5);
    }

    #[test]
    fn character_attachment_identity_leaves_art_unchanged() {
        use anim_scene::snapshot::EvaluatedNode;
        let art = NodeId::from_u128(20);
        let bone = NodeId::from_u128(21);
        let prop = NodeId::from_u128(22);
        let mut frame = frame_with(prop, 1);
        frame.items.extend(frame_with(art, 1).items);
        let base = frame.clone();

        let art_node = EvaluatedNode {
            id: art,
            parent: Some(bone),
            world_transform: [[1.0, 0.0, 5.0], [0.0, 1.0, 1.0], [0.0, 0.0, 1.0]],
            z: 0.0,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity: 1.0,
            visible: true,
            asset: None,
        };
        let bone_node = EvaluatedNode {
            id: bone,
            parent: None,
            world_transform: [[1.0, 0.0, 2.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            z: 0.0,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity: 1.0,
            visible: true,
            asset: None,
        };
        let authored: std::collections::BTreeMap<NodeId, EvaluatedNode> =
            [(art, art_node), (bone, bone_node)].into_iter().collect();
        let bindings: std::collections::BTreeMap<NodeId, NodeId> =
            [(art, bone)].into_iter().collect();

        // Solved pivot == authored pivot -> art world unchanged (identity oracle).
        let solved_bone =
            crate::draw_list::mat4_from_mat3(&authored[&bone].world_transform);
        let solved: std::collections::BTreeMap<NodeId, Mat4> =
            [(bone, solved_bone)].into_iter().collect();
        apply_character_attachments(&mut frame, &solved, &authored, &bindings, 0.0)
            .unwrap();
        let art_item = frame.items.iter().find(|i| i.entity == art).unwrap();
        let base_art = base.items.iter().find(|i| i.entity == art).unwrap();
        // The authored draw item started as identity; after identity attachment
        // it becomes the authored art world (mat4_from_mat3), which is the
        // correct full-affine substitution (not identity).
        let expected = crate::draw_list::mat4_from_mat3(&authored[&art].world_transform);
        let a = art_item.current_transform.to_cols_array();
        let e = expected.to_cols_array();
        for i in 0..16 {
            assert!((a[i] - e[i]).abs() < 1e-4);
        }
        assert_eq!(
            a,
            art_item.previous_transform.to_cols_array(),
            "both sides move together"
        );
        // Unbound prop untouched.
        let prop_item = frame.items.iter().find(|i| i.entity == prop).unwrap();
        assert_eq!(prop_item, base.items.iter().find(|i| i.entity == prop).unwrap());
        let _ = base_art;
    }

    #[test]
    fn character_attachment_applies_solved_depth_delta_to_art_layer() {
        use anim_scene::snapshot::EvaluatedNode;
        let art = NodeId::from_u128(40);
        let bone = NodeId::from_u128(41);
        let art_node = EvaluatedNode {
            id: art,
            parent: Some(bone),
            world_transform: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            z: 2.0,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity: 1.0,
            visible: true,
            asset: None,
        };
        let bone_node = EvaluatedNode {
            id: bone,
            parent: None,
            world_transform: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            z: 1.0,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity: 1.0,
            visible: true,
            asset: None,
        };
        let authored: std::collections::BTreeMap<NodeId, EvaluatedNode> =
            [(art, art_node), (bone, bone_node)].into_iter().collect();
        let bindings: std::collections::BTreeMap<NodeId, NodeId> =
            [(art, bone)].into_iter().collect();
        let solved: std::collections::BTreeMap<NodeId, Mat4> =
            [(bone, character_affine_to_mat4([0.0, 1.0, 1.0, 0.0, 0.0, 3.0]))]
                .into_iter()
                .collect();

        let mut perspective = frame_with(art, 1);
        perspective.items[0].current_transform.w_axis.z = -2.0;
        perspective.items[0].previous_transform.w_axis.z = -2.0;
        apply_character_attachments(&mut perspective, &solved, &authored, &bindings, 1.0)
            .unwrap();
        assert_eq!(perspective.items[0].current_transform.w_axis.z, -4.0);
        assert_eq!(perspective.items[0].previous_transform.w_axis.z, -4.0);

        let mut orthographic = frame_with(art, 1);
        apply_character_attachments(&mut orthographic, &solved, &authored, &bindings, 0.0)
            .unwrap();
        assert_eq!(orthographic.items[0].current_transform.w_axis.z, 0.0);
    }

    #[test]
    fn character_attachment_refuses_dual_ownership() {
        use anim_scene::snapshot::EvaluatedNode;
        let a = NodeId::from_u128(30);
        let b = NodeId::from_u128(31);
        let mut bindings = std::collections::BTreeMap::new();
        bindings.insert(a, b); // a is art bound to bone b
        bindings.insert(b, a); // b is ALSO art bound to bone a -> conflict
        let authored: std::collections::BTreeMap<NodeId, EvaluatedNode> =
            std::collections::BTreeMap::new();
        let solved = std::collections::BTreeMap::new();
        let mut frame = frame_with(a, 1);
        let before = frame.clone();
        assert!(apply_character_attachments(
            &mut frame, &solved, &authored, &bindings, 0.0
        )
        .is_err());
        assert_eq!(frame, before, "a refusal must leave the frame unchanged");
    }
}
