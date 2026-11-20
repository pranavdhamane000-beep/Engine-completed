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
use anim_scene::face_deform::FaceDeformPacket;
use glam::{Mat4, Vec3};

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
}
