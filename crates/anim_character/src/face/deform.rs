//! The zone-deform plan: solved channel weights -> per-part draw-packet
//! entries (ADR-0031 D2/D3).
//!
//! The spec names the RULE ("the renderer knows exactly which deformed face
//! parts to omit", extract 2461) but not the NUMBERS - what jaw_open = 0.75
//! looks like is art direction, and this repo's own clause licenses the
//! placeholder: "Orthographic or stylized projection modes use authored
//! simplifications" (spec §41). So the table below IS the authored
//! simplification: versioned, exact-pinned by unit test, and located here -
//! beside the solver that produced the weights - because spec §47 prohibits
//! `anim_render` from owning solve semantics. A real art system replaces the
//! numbers; the packet type, the zone contract on the binding, and the
//! refusal discipline do not change.
//!
//! The per-zone sum uses ONLY rig channels (weights are in rig declaration
//! order - `channels.rs` pins that dense order), and the plan is a pure
//! function of (solution, rig, bindings): no state, no clocks, no audio.

use super::FaceSolution;
use anim_project::schema::face_data::FacePartBinding;
use anim_project::schema::face_rig::{FaceRig, FaceZone};
use anim_scene::face_deform::{FaceDeformPacket, PartDeform, FACE_DEFORM_PACKET_VERSION};
use std::collections::BTreeMap;

/// The v1 authored simplification: world-space XY offset and isotropic scale
/// delta, PER UNIT of summed zone weight, clamped weights in [0, 1].
///
/// The magnitudes are deliberately visible (jaw drops 0.5 normalized units
/// at full weight - a few pixels on every certified export resolution) so a
/// pixel test can tell deformed from still, and deliberately NOT physical:
/// nothing here claims anatomical correctness, and the naming keeps that
/// honest (ADR-0031, residual R4-1).
pub fn zone_deform_vector(zone: FaceZone) -> (f32, f32, f32) {
    match zone {
        FaceZone::Jaw => (0.0, -0.5, 0.0),
        FaceZone::Mouth => (0.0, -0.10, 0.02),
        FaceZone::Lips => (0.0, -0.05, 0.04),
        FaceZone::Cheeks => (0.03, -0.03, 0.02),
        FaceZone::Tongue => (0.0, -0.15, 0.0),
        FaceZone::Brows => (0.0, 0.12, 0.0),
        FaceZone::Eyelids => (0.0, -0.04, 0.0),
        FaceZone::Eyes => (0.0, 0.0, 0.0),
        FaceZone::Gaze => (0.0, 0.0, 0.0),
        FaceZone::Nostrils => (0.0, -0.02, 0.02),
        FaceZone::Nasolabial => (0.0, -0.03, 0.01),
        FaceZone::Chin => (0.0, -0.08, 0.0),
        FaceZone::Expression => (0.0, 0.0, 0.0),
    }
}

/// Build this frame's deform packet: for every bound part, the summed weight
/// of the rig channels in its zone, pushed through the versioned table.
///
/// Parts whose zone holds no weight are OMITTED rather than carried as
/// identity entries, so `FaceDeformPacket::is_identity` for a still face is
/// an empty map - the cheapest possible statement that applying this cannot
/// move a pixel. A node bound twice (rejected by `FaceData::validate`,
/// re-checked by draw_bones) is folded to the LAST binding's zone here, which
/// is a documented non-outcome, not a policy.
pub fn face_deform_plan(
    solution: &FaceSolution,
    rig: &FaceRig,
    bindings: &[FacePartBinding],
) -> FaceDeformPacket {
    let mut zone_weight: BTreeMap<FaceZone, f32> = BTreeMap::new();
    for (index, channel) in rig.channels.iter().enumerate() {
        // Weights are clamped to [0,1] by the solver already (eval step 8);
        // clamping again here keeps the plan honest against a hand-built
        // solution in tests without inventing a second clamp rule.
        let raw =
            solution.weights.values.get(index).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        *zone_weight.entry(channel.zone).or_default() += raw as f32;
    }
    let mut parts: BTreeMap<anim_core::NodeId, PartDeform> = BTreeMap::new();
    for binding in bindings {
        let weight = zone_weight.get(&binding.zone).copied().unwrap_or(0.0);
        if weight == 0.0 {
            continue;
        }
        let (dx, dy, s) = zone_deform_vector(binding.zone);
        parts.insert(
            binding.node,
            PartDeform {
                translation: [dx * weight, dy * weight],
                scale: [1.0 + s * weight; 2],
            },
        );
    }
    FaceDeformPacket { version: FACE_DEFORM_PACKET_VERSION, parts }
}

#[cfg(test)]
mod tests {
    use super::super::channels::ChannelWeights;
    use super::*;
    use anim_core::NodeId;
    use anim_project::schema::face_override::FaceKey;
    use anim_project::schema::face_rig::{
        FaceChannel, FaceChannelId, FaceRigId, FACE_RIG_VERSION,
    };

    fn jaw_rig() -> FaceRig {
        FaceRig {
            id: FaceRigId::from_u64(1),
            version: FACE_RIG_VERSION,
            channels: vec![FaceChannel {
                id: FaceChannelId::from_u8(0),
                name: "jaw_open".into(),
                zone: FaceZone::Jaw,
                mirror: None,
            }],
            zones: vec![FaceZone::Jaw],
            mirrors: Vec::new(),
        }
    }

    fn solution_with(values: Vec<f64>) -> FaceSolution {
        let idle = super::super::FaceSolverState::default();
        FaceSolution {
            tick: anim_core::FramePos::from_f64(0.0),
            weights: ChannelWeights { values },
            blink: idle.blink,
            gaze: idle.gaze,
            viseme: None,
            lod: super::super::FaceLod::L0,
            override_key: None,
            solved_key: FaceKey::simple(0, 0, 0),
            diagnostics: super::super::FaceDiagnostics::default(),
        }
    }

    /// The table is the art contract. Exact pins, like the post-pass p-values
    /// and the MAIN_PASS_SEQUENCE: a silent change to a magnitude must break
    /// a test, because the pixel tests and any future digest comparison are
    /// written against THESE numbers.
    #[test]
    fn the_v1_zone_table_is_pinned_exactly() {
        assert_eq!(zone_deform_vector(FaceZone::Jaw), (0.0, -0.5, 0.0));
        assert_eq!(zone_deform_vector(FaceZone::Brows), (0.0, 0.12, 0.0));
        assert_eq!(zone_deform_vector(FaceZone::Mouth), (0.0, -0.10, 0.02));
        assert_eq!(zone_deform_vector(FaceZone::Eyes), (0.0, 0.0, 0.0));
        assert_eq!(zone_deform_vector(FaceZone::Expression), (0.0, 0.0, 0.0));
    }

    #[test]
    fn a_still_face_plans_to_an_empty_packet() {
        let plan = face_deform_plan(
            &solution_with(vec![0.0]),
            &jaw_rig(),
            &[FacePartBinding {
                node: NodeId::from_u128(8),
                mask_bit: 0,
                zone: FaceZone::Jaw,
            }],
        );
        assert!(
            plan.parts.is_empty() && plan.is_identity(),
            "zero weight must plan to nothing at all - an identity entry per \
             part would make 'cannot move a pixel' a claim instead of a shape"
        );
    }

    #[test]
    fn full_jaw_weight_offsets_the_bound_part_by_exactly_the_table() {
        let plan = face_deform_plan(
            &solution_with(vec![1.0]),
            &jaw_rig(),
            &[FacePartBinding {
                node: NodeId::from_u128(8),
                mask_bit: 0,
                zone: FaceZone::Jaw,
            }],
        );
        assert_eq!(
            plan.parts.get(&NodeId::from_u128(8)),
            Some(&PartDeform { translation: [0.0, -0.5], scale: [1.0, 1.0] }),
            "the plan is the table times the weight, with no hidden factors"
        );
    }

    #[test]
    fn zone_sums_and_zone_isolation_are_both_exact() {
        // Two Jaw channels: 0.5 + 0.25 -> 0.75 * table. An unbound zone's
        // weight must not leak into any part.
        let mut rig = jaw_rig();
        rig.channels.push(FaceChannel {
            id: FaceChannelId::from_u8(1),
            name: "jaw_forward".into(),
            zone: FaceZone::Jaw,
            mirror: None,
        });
        rig.channels.push(FaceChannel {
            id: FaceChannelId::from_u8(2),
            name: "brow_raise".into(),
            zone: FaceZone::Brows,
            mirror: None,
        });
        rig.zones.push(FaceZone::Brows);
        let solution = solution_with(vec![0.5, 0.25, 1.0]);
        let plan = face_deform_plan(
            &solution,
            &rig,
            &[FacePartBinding {
                node: NodeId::from_u128(8),
                mask_bit: 0,
                zone: FaceZone::Jaw,
            }],
        );
        assert_eq!(
            plan.parts.get(&NodeId::from_u128(8)).map(|d| d.translation),
            Some([0.0, -0.375]),
            "0.75 summed Jaw weight times -0.5 must be -0.375, and the fully \
             raised unbound brow must contribute nothing"
        );
    }
}
