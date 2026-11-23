//! Apply the face-deform draw packet to an extracted frame
//! (spec §15 names this file for bone-driven drawing; this module is its
//! face subset - BODY skinning remains absent, named as an open boundary in
//! ADR-0031 rather than implied by the file's existence).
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

use crate::draw_list::RenderFrame;
use crate::error::{RenderError, RenderResult};
use anim_core::NodeId;
use anim_scene::face_deform::FaceDeformPacket;
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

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
    if !solved_pivot.is_finite() || !authored_pivot.is_finite() || !authored_art.is_finite() {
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
            .filter(|(_, item)| item.entity == *node)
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
            revision: anim_core::Revision::FIRST,
            tick: anim_sim::SimTick(0),
            items: Vec::new(),
            camera,
            camera_id: None,
            cut: false,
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
        let art = Mat4::from_translation(Vec3::new(5.0, 1.0, 0.0))
            * Mat4::from_rotation_z(0.2);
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
        let authored_pivot = Mat4::from_rotation_z(0.3) * Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0));
        let solved_pivot = Mat4::from_rotation_z(0.8) * Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0));
        let art = Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)); // off-center marker
        let result = rigid_attachment(&solved_pivot, &authored_pivot, &art).unwrap();
        // The marker's world position must change with the pivot's rotation,
        // not merely translate — translation-only substitution would fail.
        let authored_result = rigid_attachment(&authored_pivot, &authored_pivot, &art).unwrap();
        assert!((result.w_axis - authored_result.w_axis).length() > 1e-3,
            "a rotated solved pivot must move an off-center marker");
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
}
