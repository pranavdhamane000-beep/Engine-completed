//! WP19 face persistence validation (spec §41 Validation):
//! "Save/load, migration and undo/redo preserve timelines exactly."
//!
//! The face data is SAVED PROJECT DATA — imported viseme cue lists, the
//! expression library, the face timeline and the cel library must survive a
//! save/load cycle byte-exactly, and the document hash must be stable.

use anim_core::{FramePos, FrameRate, ProjectId, Rational};
use anim_project::import::import_animvis;
use anim_project::property::Easing;
use anim_project::schema::dialogue::{CueSource, DialogueLine, DialogueScript, StableId};
use anim_project::schema::expression_library::{
    EmotionFamily, ExpressionLibrary, ExpressionPreset, ExpressionPresetId,
};
use anim_project::schema::face_override::{CelRef, FaceCelLibrary, FaceKey};
use anim_project::schema::face_rig::{
    FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
};
use anim_project::schema::face_timeline::{
    ActingLane, ActingLaneId, FaceKeyframe, FaceTimeline, FACE_TIMELINE_VERSION,
};
use anim_project::{
    canonical_json, document_hash, load_document, parse_document, save_atomic,
    ProjectDocument,
};

fn frame_rate() -> FrameRate {
    FrameRate::new(24, 1).unwrap()
}

fn face_rig() -> FaceRig {
    FaceRig {
        id: FaceRigId::from_u64(1),
        version: FACE_RIG_VERSION,
        channels: vec![
            FaceChannel {
                id: FaceChannelId::from_u8(0),
                name: "jaw_open".into(),
                zone: FaceZone::Jaw,
                mirror: None,
            },
            FaceChannel {
                id: FaceChannelId::from_u8(1),
                name: "lip_upper".into(),
                zone: FaceZone::Lips,
                mirror: None,
            },
        ],
        zones: vec![FaceZone::Jaw, FaceZone::Lips],
        mirrors: Vec::new(),
    }
}

fn expression_library() -> ExpressionLibrary {
    let mut lib = ExpressionLibrary::new();
    lib.insert(ExpressionPreset {
        id: ExpressionPresetId::from_u64(1),
        family: EmotionFamily::Joy,
        weights: vec![(FaceChannelId::from_u8(0), 0.75)],
        asymmetry_cap: 0.15,
    });
    lib
}

fn face_timeline() -> FaceTimeline {
    let mut timeline = FaceTimeline::new();
    for (frame, value) in [(0.0, 0.0), (12.0, 0.8), (24.0, 0.0)] {
        timeline.insert_key(FaceKeyframe {
            tick: FramePos::from_f64(frame),
            channel: FaceChannelId::from_u8(0),
            value,
            ease: Easing::Smooth,
        });
    }
    timeline.insert_lane(ActingLane {
        id: ActingLaneId::from_u64(1),
        preset: Some(ExpressionPresetId::from_u64(1)),
        weight: 0.6,
        attack: Rational::new(1, 12).unwrap(),
        hold: Rational::new(1, 6).unwrap(),
        decay: Rational::new(1, 12).unwrap(),
        range: (FramePos::from_f64(0.0), FramePos::from_f64(48.0)),
        priority: 2,
    });
    timeline
}

fn cel_library() -> FaceCelLibrary {
    let mut lib = FaceCelLibrary::new();
    lib.insert(FaceKey::simple(1, 2, 0), CelRef("closeup_joy".into()));
    lib
}

fn dialogue_script() -> DialogueScript {
    let mut script = DialogueScript::new();
    // The cue list is IMPORTED — it must be saved like any other project data.
    let cues = import_animvis(b"AH,0,6\nEE,6,12\n").unwrap();
    script.push(DialogueLine {
        text: "Hello".into(),
        phonetic: Some("HH AH L OW".into()),
        start: FramePos::from_f64(0.0),
        end: FramePos::from_f64(24.0),
        mood: Some(ExpressionPresetId::from_u64(1)),
        cues,
    });
    script
}

fn document_with_face() -> ProjectDocument {
    let mut doc = ProjectDocument::new(frame_rate());
    doc.face.rig = Some(face_rig());
    doc.face.expressions = expression_library();
    doc.face.timeline = face_timeline();
    doc.face.cels = cel_library();
    doc.face.dialogue = dialogue_script();
    doc
}

#[test]
fn the_face_timeline_survives_a_save_load_cycle_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let doc = document_with_face();

    save_atomic(&doc, &dest).unwrap();
    let reopened = load_document(&dest).unwrap();

    assert_eq!(reopened.face, doc.face);
    assert_eq!(reopened.face.timeline.keys, doc.face.timeline.keys);
    assert_eq!(reopened.face.timeline.lanes, doc.face.timeline.lanes);
    assert_eq!(reopened.face.dialogue.lines[0].cues, doc.face.dialogue.lines[0].cues);
    assert_eq!(reopened.face.expressions, doc.face.expressions);
    assert_eq!(reopened.face.cels, doc.face.cels);
    assert_eq!(reopened.face.rig, doc.face.rig);
}

#[test]
fn an_imported_cue_list_is_saved_in_the_project_data() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let doc = document_with_face();

    save_atomic(&doc, &dest).unwrap();
    let reopened = load_document(&dest).unwrap();

    let cues = &reopened.face.dialogue.lines[0].cues;
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].source, CueSource::Table);
    assert_eq!(cues[0].id, StableId::from_u64(0));
    // The evaluation path never re-runs the importer — the cues are data.
    assert_eq!(cues[0].start, FramePos::from_f64(0.0));
    assert_eq!(cues[0].end, FramePos::from_f64(6.0));
}

#[test]
fn the_document_hash_is_stable_across_a_face_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let doc = document_with_face();

    save_atomic(&doc, &dest).unwrap();
    let reopened = load_document(&dest).unwrap();

    assert_eq!(document_hash(&doc).unwrap(), document_hash(&reopened).unwrap());

    // Save → reopen → save is byte identical.
    let second = dir.path().join("project2.anim.json");
    save_atomic(&reopened, &second).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), std::fs::read(&second).unwrap());
}

#[test]
fn a_face_timeline_change_changes_the_document_hash() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let doc = document_with_face();
    save_atomic(&doc, &dest).unwrap();
    let before = document_hash(&doc).unwrap();

    let mut changed = doc.clone();
    changed.face.timeline.keys[0].value = 0.42;
    assert_ne!(before, document_hash(&changed).unwrap());
}

#[test]
fn an_invalid_face_never_reaches_disk() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let mut doc = document_with_face();
    // Break the rig's canonical order.
    if let Some(rig) = doc.face.rig.as_mut() {
        rig.channels[1].id = FaceChannelId::from_u8(9);
    }
    let result = save_atomic(&doc, &dest);
    assert!(result.is_err());
    assert!(!dest.exists(), "must not fabricate the destination");
}

#[test]
fn a_v1_document_with_face_data_migrates_and_keeps_the_face() {
    // A hand-edited v1 document that already carries face data keeps it.
    let doc = document_with_face();
    let mut value: serde_json::Value =
        serde_json::from_slice(&canonical_json(&doc).unwrap()).unwrap();
    value["schema_version"] = serde_json::json!(1);
    let bytes = serde_json::to_vec(&value).unwrap();
    let migrated = anim_project::migrate_document(&bytes).unwrap();
    assert_eq!(migrated.schema_version, 2);
    assert_eq!(migrated.face, doc.face);
}

#[test]
fn the_canonical_bytes_are_stable_for_a_face_document() {
    let doc = document_with_face();
    let a = canonical_json(&doc).unwrap();
    let b = canonical_json(&doc).unwrap();
    assert_eq!(a, b);
    // The parsed document equals the original.
    assert_eq!(parse_document(&a).unwrap(), doc);
}

#[test]
fn a_document_without_a_face_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let mut doc = ProjectDocument::with_id(ProjectId::from_u128(77), frame_rate());
    doc.face = anim_project::schema::face_data::FaceData::new();
    save_atomic(&doc, &dest).unwrap();
    let reopened = load_document(&dest).unwrap();
    assert!(reopened.face.is_empty());
}
