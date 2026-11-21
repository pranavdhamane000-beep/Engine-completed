//! WP19 face command validation (spec Â§41 Validation):
//! "Save/load, migration and undo/redo preserve timelines exactly."
//!
//! Every face command must validate against the current state, mutate
//! forward and return the EXACT inverse. An error leaves the document
//! UNCHANGED (spec Â§12.3).

use anim_commands::command::Command;
use anim_commands::envelope::CommandEnvelope;
use anim_commands::registry;
use anim_commands::{CommandError, CommandProcessor};
use anim_core::{FramePos, FrameRate, Rational};
use anim_project::property::Easing;
use anim_project::schema::dialogue::{
    DialogueLine, DialogueScript, StableId, VisemeCue, VisemeId,
};
use anim_project::schema::expression_library::{
    EmotionFamily, ExpressionLibrary, ExpressionPreset, ExpressionPresetId,
};
use anim_project::schema::face_blink::{
    regenerate_blinks, BlinkEvent, BlinkKind, BlinkProfile,
};
use anim_project::schema::face_gaze::{GazeFixation, GazeTarget};
use anim_project::schema::face_override::{
    CelRef, FaceCelBlend, FaceCelLayer, FaceCelLibrary, FaceCelOverride, FaceKey,
    OverrideId,
};
use anim_project::schema::face_rig::{
    FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
};
use anim_project::schema::face_timeline::{
    ActingLane, ActingLaneId, FaceKeyframe, FaceTimeline, FACE_TIMELINE_VERSION,
};
use anim_project::ProjectDocument;

fn document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.face.rig = Some(FaceRig {
        id: FaceRigId::from_u64(1),
        version: FACE_RIG_VERSION,
        channels: vec![anim_project::schema::face_rig::FaceChannel {
            id: FaceChannelId::from_u8(0),
            name: "jaw_open".into(),
            zone: FaceZone::Jaw,
            mirror: None,
        }],
        zones: vec![FaceZone::Jaw],
        mirrors: Vec::new(),
    });
    doc.face.expressions = ExpressionLibrary::new();
    doc.face.expressions.insert(ExpressionPreset {
        id: ExpressionPresetId::from_u64(1),
        family: EmotionFamily::Joy,
        weights: vec![(FaceChannelId::from_u8(0), 0.8)],
        asymmetry_cap: 0.15,
    });
    doc.face.timeline = FaceTimeline::new();
    doc.face.cels = FaceCelLibrary::new();
    doc.face.dialogue = DialogueScript::new();
    doc
}

fn apply(proc: &mut CommandProcessor, label: &str, cmd: Command) {
    let env = CommandEnvelope::new(proc.document(), label, vec![cmd]);
    proc.apply(env).unwrap();
}

fn face_key(tick: f64, value: f64) -> FaceKeyframe {
    FaceKeyframe {
        tick: FramePos::from_f64(tick),
        channel: FaceChannelId::from_u8(0),
        value,
        ease: Easing::Linear,
    }
}

fn lane(id: u64, priority: u8) -> ActingLane {
    ActingLane {
        id: ActingLaneId::from_u64(id),
        preset: Some(ExpressionPresetId::from_u64(1)),
        weight: 0.5,
        attack: Rational::new(1, 12).unwrap(),
        hold: Rational::new(1, 6).unwrap(),
        decay: Rational::new(1, 12).unwrap(),
        range: (FramePos::from_f64(0.0), FramePos::from_f64(48.0)),
        priority,
    }
}

fn viseme_cue(id: u64, start: f64, end: f64) -> VisemeCue {
    VisemeCue {
        id: StableId::from_u64(id),
        viseme: VisemeId::from_u8(1),
        start: FramePos::from_f64(start),
        end: FramePos::from_f64(end),
        strength: 1.0,
        source: anim_project::schema::dialogue::CueSource::Manual,
    }
}

#[test]
fn adding_a_face_key_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();

    apply(&mut proc, "add key", Command::AddFaceKey { key: face_key(12.0, 0.75) });
    assert_eq!(proc.document().face.timeline.keys.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
    assert!(proc.document().face.timeline.keys.is_empty());
}

#[test]
fn replacing_a_face_key_restores_the_previous_value() {
    let mut proc = CommandProcessor::new(document());
    apply(&mut proc, "add key", Command::AddFaceKey { key: face_key(12.0, 0.25) });
    let before = proc.document().face.clone();

    apply(&mut proc, "replace key", Command::AddFaceKey { key: face_key(12.0, 0.9) });
    assert_eq!(proc.document().face.timeline.keys.len(), 1);
    assert!((proc.document().face.timeline.keys[0].value - 0.9).abs() < 1e-12);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn removing_face_keys_restores_them_verbatim() {
    let mut proc = CommandProcessor::new(document());
    apply(&mut proc, "add key", Command::AddFaceKey { key: face_key(12.0, 0.25) });
    apply(&mut proc, "add key", Command::AddFaceKey { key: face_key(24.0, 0.5) });
    let before = proc.document().face.clone();

    apply(
        &mut proc,
        "remove keys",
        Command::RemoveFaceKeys {
            channel: FaceChannelId::from_u8(0),
            ticks: vec![FramePos::from_f64(12.0)],
        },
    );
    assert_eq!(proc.document().face.timeline.keys.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn setting_an_acting_lane_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();

    apply(&mut proc, "set lane", Command::SetActingLane { lane: lane(1, 2) });
    assert_eq!(proc.document().face.timeline.lanes.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn replacing_an_acting_lane_restores_the_previous_lane() {
    let mut proc = CommandProcessor::new(document());
    apply(&mut proc, "set lane", Command::SetActingLane { lane: lane(1, 2) });
    let before = proc.document().face.clone();

    apply(
        &mut proc,
        "replace lane",
        Command::SetActingLane { lane: ActingLane { weight: 0.9, ..lane(1, 1) } },
    );
    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn applying_an_expression_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();

    apply(
        &mut proc,
        "apply expression",
        Command::ApplyExpression {
            preset: ExpressionPresetId::from_u64(1),
            intensity: 0.6,
        },
    );
    assert_eq!(proc.document().face.baseline_preset, Some(ExpressionPresetId::from_u64(1)));

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn an_unknown_expression_preset_is_rejected_without_mutation() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();

    let env = CommandEnvelope::new(
        proc.document(),
        "bad expression",
        vec![Command::ApplyExpression {
            preset: ExpressionPresetId::from_u64(99),
            intensity: 0.6,
        }],
    );
    let err = proc.apply(env).unwrap_err();
    assert!(matches!(err, CommandError::Validation(_)));
    // The document is UNCHANGED.
    assert_eq!(proc.document().face, before);
}

#[test]
fn an_out_of_range_amplitude_is_rejected_without_mutation() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();

    let env = CommandEnvelope::new(
        proc.document(),
        "bad amplitude",
        vec![Command::SetFaceAmplitude { amplitude: 1.5 }],
    );
    assert!(matches!(proc.apply(env).unwrap_err(), CommandError::Validation(_)));
    assert_eq!(proc.document().face, before);
}

#[test]
fn setting_the_face_amplitude_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();
    apply(&mut proc, "amplitude", Command::SetFaceAmplitude { amplitude: 0.4 });
    assert!((proc.document().face.amplitude - 0.4).abs() < 1e-12);
    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn attaching_a_dialogue_line_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();

    apply(
        &mut proc,
        "attach dialogue",
        Command::AttachDialogue {
            line: DialogueLine {
                text: "Hello".into(),
                phonetic: None,
                start: FramePos::from_f64(0.0),
                end: FramePos::from_f64(24.0),
                mood: Some(ExpressionPresetId::from_u64(1)),
                cues: vec![viseme_cue(0, 0.0, 6.0)],
            },
        },
    );
    assert_eq!(proc.document().face.dialogue.lines.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn replacing_the_viseme_cues_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    apply(
        &mut proc,
        "attach dialogue",
        Command::AttachDialogue {
            line: DialogueLine {
                text: "Hello".into(),
                phonetic: None,
                start: FramePos::from_f64(0.0),
                end: FramePos::from_f64(24.0),
                mood: None,
                cues: vec![viseme_cue(0, 0.0, 6.0)],
            },
        },
    );
    let before = proc.document().face.clone();

    apply(
        &mut proc,
        "replace cues",
        Command::ReplaceVisemeCues {
            line: 0,
            cues: vec![viseme_cue(0, 0.0, 3.0), viseme_cue(1, 3.0, 6.0)],
        },
    );
    assert_eq!(proc.document().face.dialogue.lines[0].cues.len(), 2);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn the_blink_schedule_is_stored_and_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();
    let profile = BlinkProfile::default();
    let blinks = regenerate_blinks(5, 1, &profile, 12);

    apply(
        &mut proc,
        "regenerate blinks",
        Command::RegenerateBlinks { profile, blinks: blinks.clone() },
    );
    assert_eq!(proc.document().face.blinks, blinks);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn a_redo_does_not_re_run_the_generator() {
    let mut proc = CommandProcessor::new(document());
    let profile = BlinkProfile::default();
    let blinks = regenerate_blinks(5, 1, &profile, 8);

    apply(
        &mut proc,
        "regenerate blinks",
        Command::RegenerateBlinks { profile, blinks: blinks.clone() },
    );
    proc.undo().unwrap();
    proc.redo().unwrap();
    // The stored schedule is replayed VERBATIM.
    assert_eq!(proc.document().face.blinks, blinks);
}

#[test]
fn adding_a_gaze_fixation_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();

    apply(
        &mut proc,
        "gaze",
        Command::AddGazeFixation {
            fixation: GazeFixation::new(
                GazeTarget::new([0.0, 0.0, 1000.0], true),
                FramePos::from_f64(0.0),
                48,
            ),
        },
    );
    assert_eq!(proc.document().face.fixations.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn adding_a_cel_override_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();
    let key = FaceKey::simple(1, 2, 0);

    apply(
        &mut proc,
        "cel",
        Command::AddFaceCelOverride {
            record: FaceCelOverride {
                id: OverrideId::from_u64(1),
                range: (FramePos::from_f64(0.0), FramePos::from_f64(24.0)),
                key,
                cel: CelRef("closeup".into()),
                layer: FaceCelLayer::Mouth,
                blend: FaceCelBlend::Replace,
                cull_mask: anim_project::schema::face_override::DeformMask::ALL,
                priority: 1,
            },
        },
    );
    assert!(proc.document().face.cels.get(&key).is_some());

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

/// The authored record carries SIX things besides the cel name â€” `id`, `range`,
/// `layer`, `blend`, `cull_mask`, `priority` â€” and spec WP19 makes the mask
/// load-bearing: "Close-up cel overrides publish cull masks so the renderer knows
/// exactly which deformed face parts to omit. Export reproduces those masks", with
/// ambiguity resolved "by priority and stable ID, then reports".
///
/// `adding_a_cel_override_is_undone_exactly` above asserts only that
/// `cels.get(&key)` is non-empty, so it stays green while the command drops all
/// five. This test is the one that cannot.
#[test]
fn an_authored_cel_override_survives_with_the_mask_and_priority_it_was_given() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();
    let record = FaceCelOverride {
        id: OverrideId::from_u64(77),
        range: (FramePos::from_f64(12.0), FramePos::from_f64(30.0)),
        key: FaceKey::simple(3, 1, 0),
        cel: CelRef("closeup_mouth".into()),
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        cull_mask: anim_project::schema::face_override::DeformMask::ALL,
        priority: -4,
    };

    apply(
        &mut proc,
        "cel override",
        Command::AddFaceCelOverride { record: record.clone() },
    );

    let stored = proc
        .document()
        .face
        .overrides
        .iter()
        .find(|o| o.id == record.id)
        .unwrap_or_else(|| {
            panic!(
                "the authored override {:?} is not in the document: face.overrides holds {:?}",
                record.id,
                proc.document().face.overrides
            )
        });
    assert_eq!(
        stored, &record,
        "the stored record differs from the authored one - a dropped cull_mask, \
         range, layer, blend or priority means the renderer is told nothing about \
         which parts to omit and the author's intent is gone"
    );
    // The cel library stays the lookup the solver uses, so the name must remain
    // reachable by key as well.
    assert_eq!(
        proc.document().face.cels.get(&record.key),
        Some(&record.cel),
        "storing the rich record must not break the key -> CelRef lookup eval_face uses"
    );

    proc.undo().unwrap();
    assert_eq!(
        proc.document().face,
        before,
        "undo must restore BOTH the cel library and the override list"
    );
}

#[test]
fn the_json_route_dispatches_the_face_commands() {
    let mut proc = CommandProcessor::new(document());
    let key = face_key(12.0, 0.5);
    let mut payload = serde_json::json!({ "type": "add_face_key" });
    payload["key"] = serde_json::to_value(&key).unwrap();
    let command = registry::command_from_value(&payload).unwrap();
    assert_eq!(command.type_name(), "add_face_key");
    let env = CommandEnvelope::new(proc.document(), "json", vec![command]);
    proc.apply(env).unwrap();
    assert_eq!(proc.document().face.timeline.keys.len(), 1);
    assert_eq!(proc.document().face.timeline.keys[0], key);

    // The registry arm for set_face_parts is exercised HERE, not by the typed
    // tests: a dispatch table entry nobody sends JSON through is exactly the
    // inert-flag defect this file's gate history is about.
    use anim_project::schema::face_data::FacePartBinding;
    let mut parts_payload = serde_json::json!({ "type": "set_face_parts" });
    parts_payload["parts"] = serde_json::to_value(vec![
        FacePartBinding {
            node: anim_core::NodeId::from_u128(9),
            mask_bit: 1,
            zone: Default::default(),
        },
        FacePartBinding {
            node: anim_core::NodeId::from_u128(8),
            mask_bit: 0,
            zone: Default::default(),
        },
    ])
    .unwrap();
    let command = registry::command_from_value(&parts_payload).unwrap();
    assert_eq!(command.type_name(), "set_face_parts");
    apply(&mut proc, "json parts", command);
    assert_eq!(
        proc.document().face.parts.iter().map(|p| p.mask_bit).collect::<Vec<_>>(),
        vec![0, 1],
        "the JSON route must reach the same canonicalising command"
    );
}

#[test]
fn the_whole_face_survives_an_undo_redo_round_trip() {
    let mut proc = CommandProcessor::new(document());
    let start = proc.document().face.clone();

    apply(&mut proc, "key", Command::AddFaceKey { key: face_key(0.0, 0.4) });
    apply(&mut proc, "lane", Command::SetActingLane { lane: lane(1, 1) });
    apply(
        &mut proc,
        "expression",
        Command::ApplyExpression {
            preset: ExpressionPresetId::from_u64(1),
            intensity: 0.7,
        },
    );
    let after = proc.document().face.clone();
    assert_ne!(after, start);

    proc.undo().unwrap();
    proc.undo().unwrap();
    proc.undo().unwrap();
    assert_eq!(proc.document().face, start);

    proc.redo().unwrap();
    proc.redo().unwrap();
    proc.redo().unwrap();
    assert_eq!(proc.document().face, after);
}

#[test]
fn a_blink_event_can_be_added_and_removed() {
    let mut proc = CommandProcessor::new(document());
    let event = BlinkEvent {
        start: FramePos::from_f64(48.0),
        kind: BlinkKind::Full,
        amplitude: 0.9,
        close_frames: 2,
        hold_frames: 1,
        open_frames: 3,
    };
    apply(&mut proc, "blink", Command::AddBlink { blink: event.clone() });
    assert_eq!(proc.document().face.blinks.len(), 1);

    apply(&mut proc, "unblink", Command::RemoveBlink { start: event.start });
    assert!(proc.document().face.blinks.is_empty());

    proc.undo().unwrap();
    assert_eq!(proc.document().face.blinks, vec![event]);
}

/// `SetFaceParts` exists because the cull mask means nothing WITHOUT these
/// bindings (`apply_face_cel` resolves a mask bit to a node only through them),
/// and until this command the only writer of `FaceData.parts` was a document-
/// editing test calling `fs::write` directly â€” the partial-cel route was
/// reachable only by bypassing the single mutation boundary (spec Â§19).
/// Order-normalisation is pinned for the same reason `insert_override` sorts
/// by `id`: the saved bytes must not depend on argument order.
#[test]
fn face_parts_are_stored_canonically_and_undone_exactly() {
    use anim_project::schema::face_data::FacePartBinding;
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();
    let a = anim_core::NodeId::from_u128(8);
    let b = anim_core::NodeId::from_u128(9);

    apply(
        &mut proc,
        "parts",
        Command::SetFaceParts {
            parts: vec![
                FacePartBinding { node: b, mask_bit: 1, zone: Default::default() },
                FacePartBinding { node: a, mask_bit: 0, zone: Default::default() },
            ],
        },
    );
    assert_eq!(
        proc.document().face.parts,
        vec![
            FacePartBinding { node: a, mask_bit: 0, zone: Default::default() },
            FacePartBinding { node: b, mask_bit: 1, zone: Default::default() },
        ],
        "the stored list must be sorted by (mask_bit, node) regardless of argument order"
    );

    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
    proc.redo().unwrap();
    assert_eq!(proc.document().face.parts.len(), 2);
}

#[test]
fn face_parts_refusals_leave_the_document_unchanged() {
    use anim_project::schema::face_data::FacePartBinding;
    let a = anim_core::NodeId::from_u128(8);
    let b = anim_core::NodeId::from_u128(9);
    let cases: Vec<(&str, Vec<FacePartBinding>)> = vec![
        (
            "mask bit outside 0..32",
            vec![FacePartBinding { node: a, mask_bit: 32, zone: Default::default() }],
        ),
        (
            "same node bound twice",
            vec![
                FacePartBinding { node: a, mask_bit: 0, zone: Default::default() },
                FacePartBinding { node: a, mask_bit: 1, zone: Default::default() },
            ],
        ),
        (
            "same bit bound twice",
            vec![
                FacePartBinding { node: a, mask_bit: 0, zone: Default::default() },
                FacePartBinding { node: b, mask_bit: 0, zone: Default::default() },
            ],
        ),
    ];
    for (label, parts) in cases {
        let mut proc = CommandProcessor::new(document());
        let before = proc.document().face.clone();
        let env = CommandEnvelope::new(
            proc.document(),
            "t",
            vec![Command::SetFaceParts { parts }],
        );
        let err = match proc.apply(env) {
            Ok(_) => {
                panic!("face parts refusal missed: {label} was accepted");
            }
            Err(e) => e,
        };
        assert!(
            matches!(err, CommandError::Validation(_)),
            "{label}: expected a Validation refusal, got {err:?}"
        );
        assert_eq!(proc.document().face, before, "{label} must not mutate");
        assert_eq!(proc.undo_depth(), 0, "{label} must not enter history");
    }
}

#[test]
fn setting_the_blink_epoch_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();
    apply(&mut proc, "epoch 1", Command::SetBlinkEpoch { epoch: 1 });
    assert_eq!(proc.document().face.blink_epoch, 1);
    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}

#[test]
fn setting_the_blink_epoch_to_zero_is_undone_exactly() {
    let mut proc = CommandProcessor::new(document());
    let before = proc.document().face.clone();
    apply(&mut proc, "epoch 0", Command::SetBlinkEpoch { epoch: 0 });
    assert_eq!(proc.document().face.blink_epoch, 0);
    proc.undo().unwrap();
    assert_eq!(proc.document().face, before);
}
