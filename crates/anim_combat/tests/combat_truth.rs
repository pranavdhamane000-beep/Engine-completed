//! T2.e (ADR-0022): the combat cluster was "largely a facade" — entry
//! points returning Ok(empty)/hardcoded values while ignoring every
//! argument. The user's decision: IMPLEMENT the ones whose real inputs
//! exist (frame events, authored reactions, root alignment, capsule
//! queries, timing-link canonicalization) and return typed
//! Unsupported for the ones whose inputs do not (attachment
//! registries, weapon event ownership). These tests pin both halves.

use anim_combat::combat::{
    apply_timing_links, build_frame_events, canonical_event_order, detect_timing_cycle,
    step_combat, CompiledTimeline, TriggerKind,
};
use anim_combat::types::{
    ActionId, ActionRecord, ArcId, AttackerPoint, CombatSequence, CombatSequenceId,
    ContactMarker, ContactMarkerId, EventDefinitionId, ParticipantId, TargetPoint,
    TimingLink, WeaponAction, WeaponId,
};
use anim_combat::weapon::actions::{step_weapon_state_recorded, WeaponStepState};
use anim_combat::CombatError;
use anim_core::{EventOccurrenceId, FramePos, NodeId, Rational};

fn fp(frame: i64) -> FramePos {
    FramePos::new(frame, Rational::zero()).expect("valid frame")
}

fn rat(n: i128, d: i128) -> Rational {
    Rational::new(n, d).expect("valid rational")
}

fn rec(
    id: u128,
    participant: u128,
    weapon: u128,
    start: FramePos,
    duration: Rational,
    kind: WeaponAction,
) -> (ActionId, ActionRecord) {
    let aid = ActionId::from_u128(id);
    (
        aid,
        ActionRecord::new(
            aid,
            ParticipantId::from_u128(participant),
            WeaponId::from_u128(weapon),
            start,
            duration,
            kind,
        ),
    )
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
    let entity = anim_core::NodeId::from_u128(0xE000_0000_0000_0000_0000_0000_0000_0001);
    let mut entities = std::collections::BTreeMap::new();
    entities.insert(marker.target.participant, entity);
    let events =
        build_frame_events(&seq, &participants, &entities, fp(10)).expect("frame events");
    assert_eq!(
        events.len(),
        1,
        "a contact active at the tick must produce its event (the pre-fix \
         facade returned Ok(empty) for every input)"
    );
    assert_eq!(events[0].time, fp(10), "the event carries the contact's real time");
    assert_eq!(
        events[0].source_id, entity,
        "source_id must be the scene entity bound to the participant, not the \
         participant's own UUID"
    );
    // Deterministic identity derived from authored data, not all-zeros.
    assert_ne!(
        events[0].occurrence_id,
        anim_core::EventOccurrenceId::from_u128(0),
        "occurrence ids must be derived, not the fabricated constant 0"
    );
    // And reproducible: same inputs, same ids, in any process order.
    let again =
        build_frame_events(&seq, &participants, &entities, fp(10)).expect("frame events");
    assert_eq!(events, again, "event construction must be pure");
}

#[test]
fn build_frame_events_refuses_contacts_with_missing_participants() {
    let marker = sample_marker(0xC002, 5);
    let seq = sequence_with(vec![marker.clone()]);
    let participants = std::collections::BTreeMap::new(); // target absent
    let entities = std::collections::BTreeMap::new();
    let result = build_frame_events(&seq, &participants, &entities, fp(5));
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
    let mut entities = std::collections::BTreeMap::new();
    entities.insert(
        marker.target.participant,
        anim_core::NodeId::from_u128(0xE000_0000_0000_0000_0000_0000_0000_0003),
    );
    let stepped = step_combat(&seq, &participants, &entities, fp(1)).expect("step");
    let built = build_frame_events(&seq, &participants, &entities, fp(1)).expect("build");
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
        motion: None,
        recovery: None,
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

// ---------------------------------------------------------------------
// Task 11: compiled timeline truth (frame units, exact IDs, ordering)
// ---------------------------------------------------------------------

#[test]
fn reverse_chain_acquires_exact_effective_starts_and_ignores_authoring_order() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0xA11CE));
    // Author in reverse id order: C, B, A. Effective order is C -> B -> A.
    for (id, kind) in [
        (0xCCu128, WeaponAction::Idle),
        (0xBBu128, WeaponAction::Ready),
        (0xAAu128, WeaponAction::Swing { arc: ArcId::from_u128(0xAA) }),
    ] {
        let (aid, record) = rec(id, 1, 1, fp(0), rat(1, 1), kind);
        seq.actions.insert(aid, record);
    }
    // Links authored target-first too: B -> A then C -> B.
    seq.timing_links.push(TimingLink {
        source: ActionId::from_u128(0xBB),
        target: ActionId::from_u128(0xAA),
        offset: rat(3, 1),
    });
    seq.timing_links.push(TimingLink {
        source: ActionId::from_u128(0xCC),
        target: ActionId::from_u128(0xBB),
        offset: rat(2, 1),
    });
    let timeline = CompiledTimeline::compile(&seq).expect("compile chain");
    assert_eq!(timeline.interval(ActionId::from_u128(0xCC)).unwrap().start, fp(0));
    assert_eq!(timeline.interval(ActionId::from_u128(0xBB)).unwrap().start, fp(2));
    assert_eq!(timeline.interval(ActionId::from_u128(0xAA)).unwrap().start, fp(5));

    let mut shuffled = seq.clone();
    shuffled.timing_links.reverse();
    let again = CompiledTimeline::compile(&shuffled).expect("compile shuffled");
    assert_eq!(
        timeline, again,
        "authoring/insertion order must not change the compiled timeline"
    );
}

#[test]
fn diamond_conflict_refuses_contradictory_effective_start() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0xD1A));
    for id in [0xA0u128, 0xB0, 0xC0, 0xD0] {
        let (aid, record) = rec(id, 1, id, fp(0), rat(1, 1), WeaponAction::Idle);
        seq.actions.insert(aid, record);
    }
    seq.timing_links = vec![
        TimingLink {
            source: ActionId::from_u128(0xA0),
            target: ActionId::from_u128(0xC0),
            offset: rat(1, 1),
        },
        TimingLink {
            source: ActionId::from_u128(0xB0),
            target: ActionId::from_u128(0xC0),
            offset: rat(2, 1),
        },
        TimingLink {
            source: ActionId::from_u128(0xA0),
            target: ActionId::from_u128(0xD0),
            offset: rat(2, 1),
        },
        TimingLink {
            source: ActionId::from_u128(0xB0),
            target: ActionId::from_u128(0xD0),
            offset: rat(2, 1),
        },
    ];
    match CompiledTimeline::compile(&seq).expect_err("diamond conflict") {
        CombatError::ConflictingEffectiveStart { action, existing, incoming } => {
            assert_eq!(action, ActionId::from_u128(0xC0));
            assert_eq!(existing, fp(1));
            assert_eq!(incoming, fp(2));
        }
        other => panic!("expected ConflictingEffectiveStart, got {other:?}"),
    }
}

#[test]
fn simultaneous_block_and_clash_order_canonically() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0xB10C));
    let (block, record) = rec(0xB1, 1, 1, fp(0), rat(1, 1), WeaponAction::Block);
    seq.actions.insert(block, record);
    let (clash, record) = rec(
        0xC1,
        1,
        2,
        fp(0),
        rat(1, 1),
        WeaponAction::Clash { contact: ContactMarkerId::from_u128(0xE1) },
    );
    seq.actions.insert(clash, record);
    let timeline = CompiledTimeline::compile(&seq).expect("compile simultaneous");
    let entries: Vec<_> = timeline
        .triggers_at(fp(0))
        .into_iter()
        .filter(|trigger| trigger.trigger == TriggerKind::Entry)
        .collect();
    assert_eq!(entries.len(), 2, "both actions enter on the same frame");
    assert_eq!(entries[0].action, block);
    assert_eq!(entries[0].kind, WeaponAction::Block);
    assert_eq!(entries[1].action, clash);
    assert_eq!(
        entries[1].kind,
        WeaponAction::Clash { contact: ContactMarkerId::from_u128(0xE1) }
    );
}

#[test]
fn three_active_ticks_emit_exactly_one_entry_trigger() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0x3));
    let (aid, record) = rec(0x31, 1, 1, fp(0), rat(3, 1), WeaponAction::Ready);
    seq.actions.insert(aid, record);
    let timeline = CompiledTimeline::compile(&seq).expect("compile three ticks");
    for frame in 0..3 {
        assert_eq!(timeline.active_at(fp(frame)).len(), 1, "frame {frame} is active");
        let entries = timeline
            .triggers_at(fp(frame))
            .into_iter()
            .filter(|trigger| trigger.trigger == TriggerKind::Entry)
            .count();
        assert_eq!(
            entries,
            if frame == 0 { 1 } else { 0 },
            "the entry cue fires once, not per active frame ({frame})"
        );
    }
    assert!(timeline.active_at(fp(3)).is_empty(), "half-open end excludes frame 3");
}

#[test]
fn tick_zero_zero_duration_marker_fires_once() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0x0));
    let (aid, record) = rec(0x01, 1, 1, fp(0), Rational::zero(), WeaponAction::Ready);
    seq.actions.insert(aid, record);
    let mut marker = sample_marker(0xE0, 0);
    marker.duration = Rational::zero();
    marker.attacker.weapon = WeaponId::from_u128(1);
    marker.audio_cue = Some(EventDefinitionId::from_u128(0xEE));
    seq.contacts.insert(marker.id, marker);
    let timeline = CompiledTimeline::compile(&seq).expect("compile tick zero");
    let contacts: Vec<_> = timeline
        .triggers_at(fp(0))
        .into_iter()
        .filter(|trigger| trigger.trigger == TriggerKind::Contact)
        .collect();
    assert_eq!(contacts.len(), 1, "a zero-duration marker at the action start fires once");
    assert_eq!(contacts[0].at, fp(0));
    assert_eq!(contacts[0].audio_cue, Some(EventDefinitionId::from_u128(0xEE)));
}

#[test]
fn very_close_rational_onsets_stay_distinct_and_ordered() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0x5));
    let (aid, record) = rec(0x51, 1, 1, fp(0), rat(1, 1), WeaponAction::Ready);
    seq.actions.insert(aid, record);
    let p = rat(1, 3);
    // (2^60 + 1) / (3 * 2^60) differs from 1/3 by ~2.9e-19, far below the
    // f64 spacing at 1/3, so both round to the same f64.
    let two60: i128 = 1 << 60;
    let q = rat(two60 + 1, 3 * two60);
    assert_eq!(p.to_f64(), q.to_f64(), "the onsets are indistinguishable as f64");
    assert_ne!(p, q, "but they are distinct rationals");
    let onset_p = FramePos::new(0, p).expect("p");
    let onset_q = FramePos::new(0, q).expect("q");
    assert_eq!(onset_p.to_f64(), onset_q.to_f64());
    for (id, at) in [(0xE1u128, onset_p), (0xE2u128, onset_q)] {
        let mut marker = sample_marker(id, 0);
        marker.at = at;
        marker.attacker.weapon = WeaponId::from_u128(1);
        marker.audio_cue = Some(EventDefinitionId::from_u128(0xEE));
        seq.contacts.insert(marker.id, marker);
    }
    let timeline = CompiledTimeline::compile(&seq).expect("compile close onsets");
    let contacts_at = |at| {
        timeline
            .triggers_at(at)
            .into_iter()
            .filter(|trigger| trigger.trigger == TriggerKind::Contact)
            .collect::<Vec<_>>()
    };
    let at_p = contacts_at(onset_p);
    let at_q = contacts_at(onset_q);
    assert_eq!(at_p.len(), 1, "exact membership keeps the close onsets apart");
    assert_eq!(at_q.len(), 1);
    assert_ne!(at_p[0].occurrence_id, at_q[0].occurrence_id);
    assert!(at_p[0].at < at_q[0].at);
}

#[test]
fn compiler_refuses_an_invalid_weapon_transition() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0xBAD));
    let (idle, record) = rec(0x71, 1, 1, fp(0), rat(1, 1), WeaponAction::Idle);
    seq.actions.insert(idle, record);
    let (swing, record) =
        rec(0x72, 1, 1, fp(2), rat(1, 1), WeaponAction::Swing { arc: ArcId::from_u128(1) });
    seq.actions.insert(swing, record);
    match CompiledTimeline::compile(&seq).expect_err("invalid transition") {
        CombatError::InvalidWeaponActionTransition { weapon, .. } => {
            assert_eq!(weapon, WeaponId::from_u128(1));
        }
        other => panic!("expected InvalidWeaponActionTransition, got {other:?}"),
    }
}

#[test]
fn frame_event_source_is_the_bound_entity_not_the_participant_uuid() {
    let marker = sample_marker(0xC004, 3);
    let seq = sequence_with(vec![marker.clone()]);
    let mut participants = std::collections::BTreeMap::new();
    participants.insert(marker.target.participant, resolved(4));
    let entity = NodeId::from_u128(0xE000_0000_0000_0000_0000_0000_0000_0042);
    assert_ne!(entity.0, marker.target.participant.0);
    let mut entities = std::collections::BTreeMap::new();
    entities.insert(marker.target.participant, entity);
    let events =
        build_frame_events(&seq, &participants, &entities, fp(3)).expect("frame events");
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].source_id, entity,
        "the event must address the bound scene entity, not the participant UUID"
    );
}

#[test]
fn contact_occurrence_id_is_stable_across_the_active_window() {
    let marker = sample_marker(0xC005, 10); // two-frame window [10, 12)
    let seq = sequence_with(vec![marker.clone()]);
    let mut participants = std::collections::BTreeMap::new();
    participants.insert(marker.target.participant, resolved(5));
    let mut entities = std::collections::BTreeMap::new();
    entities.insert(marker.target.participant, NodeId::from_u128(0xE5));
    let first = build_frame_events(&seq, &participants, &entities, fp(10)).expect("f10");
    let second = build_frame_events(&seq, &participants, &entities, fp(11)).expect("f11");
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_eq!(
        first[0].occurrence_id, second[0].occurrence_id,
        "identity comes from the authored onset, not the query frame"
    );
    assert_eq!(first[0].time, second[0].time);
}

#[test]
fn canonical_order_tie_breaks_on_occurrence_id() {
    let time = fp(7);
    let source = NodeId::from_u128(0x77);
    let make = |id: u128, sequence: u32| anim_scene::SceneEvent {
        occurrence_id: EventOccurrenceId::from_u128(id),
        time,
        priority: 0,
        source_id: source,
        local_sequence: sequence,
        kind: anim_project::EventKind::Note,
    };
    let ordered = canonical_event_order(vec![make(3, 0), make(1, 0), make(2, 0)]);
    let ids: Vec<u128> =
        ordered.iter().map(|event| event.occurrence_id.0.as_u128()).collect();
    assert_eq!(ids, vec![1, 2, 3], "the stable occurrence id breaks the tie");
}

#[test]
fn record_aware_weapon_state_emits_entity_events_and_enforces_transitions() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0x5A));
    let idle = ActionId::from_u128(0x81);
    let ready = ActionId::from_u128(0x82);
    let swing = ActionId::from_u128(0x83);
    seq.actions.insert(
        idle,
        ActionRecord::new(
            idle,
            ParticipantId::from_u128(1),
            WeaponId::from_u128(1),
            fp(0),
            rat(1, 1),
            WeaponAction::Idle,
        ),
    );
    seq.actions.insert(
        ready,
        ActionRecord::new(
            ready,
            ParticipantId::from_u128(1),
            WeaponId::from_u128(1),
            fp(2),
            rat(1, 1),
            WeaponAction::Ready,
        ),
    );
    seq.actions.insert(
        swing,
        ActionRecord::new(
            swing,
            ParticipantId::from_u128(1),
            WeaponId::from_u128(1),
            fp(4),
            rat(1, 1),
            WeaponAction::Swing { arc: ArcId::from_u128(1) },
        ),
    );
    let timeline = CompiledTimeline::compile(&seq).expect("compile weapon chain");
    let entity = NodeId::from_u128(0xE000_0000_0000_0000_0000_0000_0000_0081);
    let mut state = WeaponStepState::new(entity);

    // Feeding the swing entry first is Idle -> Swing: not a valid transition.
    let swing_entry = timeline
        .triggers(swing)
        .into_iter()
        .find(|trigger| trigger.trigger == TriggerKind::Entry)
        .expect("swing entry")
        .clone();
    let err = step_weapon_state_recorded(&mut state, &swing_entry)
        .expect_err("invalid transition must refuse");
    assert!(matches!(err, CombatError::InvalidWeaponActionTransition { .. }));

    // In order, each entry emits one event with the entity as source.
    let mut emitted_sequences = Vec::new();
    for action in [idle, ready, swing] {
        let entry = timeline
            .triggers(action)
            .into_iter()
            .find(|trigger| trigger.trigger == TriggerKind::Entry)
            .expect("entry")
            .clone();
        let event = step_weapon_state_recorded(&mut state, &entry)
            .expect("valid transition")
            .expect("entry emits");
        assert_eq!(event.source_id, entity);
        assert_eq!(event.occurrence_id, entry.occurrence_id);
        emitted_sequences.push(event.local_sequence);
    }
    assert_eq!(emitted_sequences, vec![0, 1, 2]);
    assert_eq!(state.action, WeaponAction::Swing { arc: ArcId::from_u128(1) });
}

#[test]
fn record_aware_weapon_state_does_not_emit_for_contact_triggers() {
    let mut seq = CombatSequence::new(CombatSequenceId::from_u128(0x5B));
    let (aid, record) = rec(0x91, 1, 1, fp(0), rat(2, 1), WeaponAction::Ready);
    seq.actions.insert(aid, record);
    let mut marker = sample_marker(0xE9, 0);
    marker.attacker.weapon = WeaponId::from_u128(1);
    marker.audio_cue = Some(EventDefinitionId::from_u128(0xEE));
    seq.contacts.insert(marker.id, marker);
    let timeline = CompiledTimeline::compile(&seq).expect("compile cue");
    let contact = timeline
        .triggers_at(fp(0))
        .into_iter()
        .find(|trigger| trigger.trigger == TriggerKind::Contact)
        .expect("contact trigger");
    let mut state = WeaponStepState::new(NodeId::from_u128(1));
    assert!(
        step_weapon_state_recorded(&mut state, contact)
            .expect("contact is not a weapon transition")
            .is_none(),
        "contact cues belong to the cue subsystem, not the weapon state machine"
    );
}
