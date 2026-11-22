//! T2.e (ADR-0022): the combat cluster was "largely a facade" — entry
//! points returning Ok(empty)/hardcoded values while ignoring every
//! argument. The user's decision: IMPLEMENT the ones whose real inputs
//! exist (frame events, authored reactions, root alignment, capsule
//! queries, timing-link canonicalization) and return typed
//! Unsupported for the ones whose inputs do not (attachment
//! registries, weapon event ownership). These tests pin both halves.

use anim_combat::combat::{
    apply_timing_links, build_frame_events, detect_timing_cycle, step_combat,
};
use anim_combat::types::{
    ActionId, AttackerPoint, CombatSequence, CombatSequenceId, ContactMarker,
    ContactMarkerId, ParticipantId, TargetPoint, TimingLink,
};
use anim_combat::CombatError;
use anim_core::{FramePos, Rational};

fn fp(frame: i64) -> FramePos {
    FramePos::new(frame, Rational::zero()).expect("valid frame")
}

fn pid(n: u128) -> ParticipantId {
    ParticipantId::from_u128(n)
}

fn link(a: u128, b: u128) -> TimingLink {
    TimingLink {
        source: ActionId::from_u128(a),
        target: ActionId::from_u128(b),
        offset: Rational::zero(),
    }
}

fn resolved(n: u128) -> anim_character::ResolvedCharacter {
    anim_character::ResolvedCharacter {
        skeleton_id: anim_character::RigDefinitionId::from_u128(n),
        pose: anim_character::Pose::new(),
        world_pose: anim_character::WorldPose::new(),
        root_transform: anim_character::RootTransform::identity(),
        contacts: Default::default(),
        sockets: Default::default(),
        frame: fp(0),
        diagnostics: Vec::new(),
    }
}

fn sample_marker(id: u128, at: i64) -> ContactMarker {
    ContactMarker {
        id: ContactMarkerId::from_u128(id),
        at: fp(at),
        attacker: AttackerPoint {
            weapon: anim_combat::types::WeaponId::from_u128(0xF000),
            bone: anim_combat::types::BoneId::from_u128(0xB001),
            position: glam::DVec2::new(0.0, 0.0),
        },
        target: TargetPoint {
            participant: pid(0xD000_0000_0000_0000_0000_0000_0000_0001),
            bone: anim_combat::types::BoneId::from_u128(0xB002),
            position: glam::DVec2::new(2.0, 0.0),
        },
        duration: Rational::new(2, 1).expect("2 frames"),
        reaction: None,
        effect_cue: None,
        audio_cue: None,
    }
}

fn sequence_with(markers: Vec<ContactMarker>) -> CombatSequence {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0x5E70));
    for m in markers {
        seq.contacts.insert(m.id, m);
    }
    seq
}

// ---------------------------------------------------------------------
// Timing links: the cycle check must be REAL
// ---------------------------------------------------------------------

#[test]
fn legitimate_fan_in_is_not_a_cycle() {
    // One source driving two targets: the pre-fix "cycle check" was a
    // duplicate-source test, so this VALID graph was refused.
    let links = vec![link(1, 2), link(1, 3)];
    let result = apply_timing_links(&links);
    assert!(
        result.is_ok(),
        "fan-out (one source, two targets) is legitimate, got {result:?}"
    );
}

#[test]
fn a_real_cycle_without_duplicate_sources_is_caught() {
    // 1 -> 2 -> 3 -> 1: NO source repeats, so the pre-fix check sailed
    // through it while the correct DFS (already in the file) would have
    // caught it. apply_timing_links must refuse.
    let links = vec![link(1, 2), link(2, 3), link(3, 1)];
    assert!(detect_timing_cycle(&links), "the DFS sees the cycle");
    let result = apply_timing_links(&links);
    assert!(
        matches!(result, Err(CombatError::TimingLinkCycle(_))),
        "a true cycle must be refused with TimingLinkCycle, got {result:?}"
    );
}

#[test]
fn timing_link_output_is_canonical_regardless_of_input_order() {
    let a = vec![link(3, 1), link(1, 2)];
    let b = vec![link(1, 2), link(3, 1)];
    let out_a = apply_timing_links(&a).expect("acyclic");
    let out_b = apply_timing_links(&b).expect("acyclic");
    assert_eq!(
        out_a, out_b,
        "output order must be canonical (id-ordered), not insertion order"
    );
}

// ---------------------------------------------------------------------
// Frame events: real authored data drives real events
// ---------------------------------------------------------------------

#[test]
fn build_frame_events_emits_events_for_active_contacts() {
    let marker = sample_marker(0xC001, 10);
    let seq = sequence_with(vec![marker.clone()]);
    let mut participants = std::collections::BTreeMap::new();
    participants.insert(marker.target.participant, resolved(1));
    let events = build_frame_events(&seq, &participants, fp(10)).expect("frame events");
    assert_eq!(
        events.len(),
        1,
        "a contact active at the tick must produce its event (the pre-fix \
         facade returned Ok(empty) for every input)"
    );
    assert_eq!(events[0].time, fp(10), "the event carries the contact's real time");
    // Deterministic identity derived from authored data, not all-zeros.
    assert_ne!(
        events[0].occurrence_id,
        anim_core::EventOccurrenceId::from_u128(0),
        "occurrence ids must be derived, not the fabricated constant 0"
    );
    // And reproducible: same inputs, same ids, in any process order.
    let again = build_frame_events(&seq, &participants, fp(10)).expect("frame events");
    assert_eq!(events, again, "event construction must be pure");
}

#[test]
fn build_frame_events_refuses_contacts_with_missing_participants() {
    let marker = sample_marker(0xC002, 5);
    let seq = sequence_with(vec![marker.clone()]);
    let participants = std::collections::BTreeMap::new(); // target absent
    let result = build_frame_events(&seq, &participants, fp(5));
    assert!(
        matches!(result, Err(CombatError::ContactParticipantMissing { .. })),
        "the authored ContactParticipantMissing refusal must fire, got {result:?}"
    );
}

#[test]
fn step_combat_is_the_same_pure_evaluator() {
    // No hidden state machine exists; step_combat was Ok(empty).
    let marker = sample_marker(0xC003, 0);
    let seq = sequence_with(vec![marker.clone()]);
    let mut participants = std::collections::BTreeMap::new();
    participants.insert(marker.target.participant, resolved(2));
    let stepped = step_combat(&seq, &participants, fp(1)).expect("step");
    let built = build_frame_events(&seq, &participants, fp(1)).expect("build");
    assert_eq!(stepped, built, "step_combat IS build_frame_events (documented)");
    assert_eq!(built.len(), 1);
}

// ---------------------------------------------------------------------
// Reactions / root alignment / anti-penetration / honest Unsupported
// ---------------------------------------------------------------------

#[test]
fn authored_reaction_passthrough_and_state_mapping() {
    use anim_combat::combat::reactions::{apply_reaction, evaluate_reaction};
    use anim_combat::types::{ReactionKind, ReactionState};

    let mut marker = sample_marker(0xC010, 4);
    marker.reaction = Some(anim_combat::types::ReactionEvent {
        target: marker.target.bone,
        kind: ReactionKind::Block,
        intensity: 0.7,
        frame: fp(4),
    });
    // evaluate_reaction reads the AUTHORED reaction from the marker.
    let event = evaluate_reaction(&marker).expect("authored reaction").expect("some");
    assert_eq!(event.kind, ReactionKind::Block);
    assert!((event.intensity - 0.7).abs() < 1e-12);
    // A marker without an authored reaction is None, not a fabricated
    // Block-at-zero.
    let bare = sample_marker(0xC011, 4);
    assert_eq!(evaluate_reaction(&bare).expect("no reaction"), None);
    // apply_reaction maps by KIND, not blindly to Hit (the pre-fix bug).
    let mut state = ReactionState::None;
    apply_reaction(&mut state, event).expect("apply");
    assert_eq!(state, ReactionState::Block, "a Block reaction must land in Block state");
}

#[test]
fn root_alignment_uses_the_authored_contact_points() {
    use anim_combat::combat::root_align::propose_root_alignment;
    let mut marker = sample_marker(0xC020, 6);
    marker.attacker.position = glam::DVec2::new(0.0, 0.0);
    marker.target.position = glam::DVec2::new(2.0, 0.0);
    let proposal = propose_root_alignment(&marker).expect("proposal");
    // The delta is derived from the REAL points, not the zero default.
    assert!(
        proposal.delta.x.abs() > 1e-9 || proposal.delta.y.abs() > 1e-9,
        "delta must reflect the authored A/D separation, got {:?}",
        proposal.delta
    );
    assert_eq!(proposal.delta, marker.attacker.position - marker.target.position);
    assert_eq!(proposal.window, marker.duration);
}

#[test]
fn anti_penetration_reports_real_capsule_depth() {
    use anim_combat::combat::anti_penetration::check_anti_penetration;
    use anim_combat::types::Capsule2;
    let overlapping = (
        Capsule2::new(glam::DVec2::new(0.0, 0.0), glam::DVec2::new(1.0, 0.0), 0.5),
        Capsule2::new(glam::DVec2::new(0.9, 0.0), glam::DVec2::new(2.0, 0.0), 0.5),
    );
    let depth = check_anti_penetration(&overlapping.0, &overlapping.1)
        .expect("query")
        .expect("some");
    // The collinear axes INTERSECT (0.9..1.0), so the axis distance is
    // exactly 0 and the penetration is the full radius sum, 1.0.
    assert!((depth - 1.0).abs() < 1e-9, "expected 1.0 penetration, got {depth}");
    let apart = (
        Capsule2::new(glam::DVec2::new(0.0, 0.0), glam::DVec2::new(1.0, 0.0), 0.25),
        Capsule2::new(glam::DVec2::new(5.0, 0.0), glam::DVec2::new(6.0, 0.0), 0.25),
    );
    assert_eq!(
        check_anti_penetration(&apart.0, &apart.1).expect("query"),
        None,
        "separated capsules must report no penetration (by real distance, not a default)"
    );
}

#[test]
fn registries_without_inputs_refuse_instead_of_fabricating() {
    // resolve_attachment_sequence cannot know grips/sockets: the real
    // resolver (resolve_weapon_attachment) takes them explicitly.
    let seq = sequence_with(vec![]);
    let world = anim_character::WorldPose::new();
    let r = anim_combat::combat::resolve_attachment_sequence(&seq, &world);
    assert!(
        matches!(r, Err(CombatError::Unsupported(_))),
        "attachment resolution without registries must be Unsupported, got {r:?}"
    );
    // step_weapon_state cannot know the owning scene node.
    let mut track = anim_combat::types::WeaponTrack::new(
        anim_combat::types::WeaponId::from_u128(1),
        anim_combat::types::WeaponAction::Idle,
    );
    let mut doc =
        anim_project::ProjectDocument::new(anim_core::FrameRate::new(24, 1).unwrap());
    let scene_id = anim_core::SceneId::from_u128(0xC0FF_EE00_0000_0000_0000_0000_0000_0001);
    doc.scenes.insert(scene_id, anim_project::SceneData::new("combat_snapshot"));
    let snapshot =
        anim_scene::SceneEvaluator::evaluate(&doc, scene_id, fp(0)).expect("snapshot");
    let r2 = anim_combat::weapon::actions::step_weapon_state(&mut track, fp(0), &snapshot);
    assert!(
        matches!(r2, Err(CombatError::Unsupported(_))),
        "weapon event emission without an owning node must be Unsupported, not a fabricated all-zero Note, got {r2:?}"
    );
}

/// Task 02 of the production blueprint: combat's NORMAL dependency graph must
/// not reach `anim_sim`. The face checkpoint block it does not use moved to
/// `anim_project`, so the old manifest edge is dead weight that would put the
/// sim crate back under this library (ADR-0030 D1).
#[test]
fn the_normal_dependency_graph_does_not_reach_anim_sim() {
    let manifest = include_str!("../Cargo.toml");
    let keys = normal_dependency_keys(manifest);
    assert!(
        !keys.iter().any(|key| key == "anim_sim"),
        "anim_combat lists anim_sim under [dependencies] and uses none of it; \
         remove the edge so the normal graph is combat -> character -> project. \
         Keys: {keys:?}"
    );
}

fn normal_dependency_keys(manifest: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_dependencies = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if let Some(rest) = line.strip_prefix("[dependencies.") {
                keys.push(rest.trim_end_matches(']').trim().to_string());
            }
            in_dependencies = line == "[dependencies]";
            continue;
        }
        if !in_dependencies || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = line.split_once('=') {
            keys.push(key.trim().to_string());
        }
    }
    keys
}
