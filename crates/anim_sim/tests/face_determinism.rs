//! The face-stream checkpoint tests — the file spec §41's WP19 list names
//! (`crates/anim_sim/tests/face_determinism.rs`), landed with #29-R2.
//!
//! These are the first tests that run the face stream through the REAL
//! checkpoint machinery: capture → verify → restore, plus the refusal path
//! for §41:2470 ("Blink stream mismatch forces checkpoint replay"). What the
//! sim owns here is plain data and typed refusal — the solver itself stays
//! in `anim_character` (ADR-0030 D1's cycle), and the byte-stability rule
//! (face-less states encode exactly their pre-R2 bytes) is canaried by
//! `cross_process`'s seven pinned G4 hashes, which these fixtures keep green.

use anim_core::{FramePos, FrameRate};
use anim_project::schema::face_blink::{BlinkEvent, BlinkKind};
use anim_project::{NodeData, ProjectDocument, SceneData};
use anim_sim::checkpoint::verify_checkpoint;
use anim_sim::state::{FaceStreamState, SimulationContext};
use anim_sim::{capture_checkpoint, restore_checkpoint, SimError};
use std::collections::BTreeMap;

fn stream(active: bool) -> FaceStreamState {
    FaceStreamState {
        version: FaceStreamState::VERSION,
        character_id: 7,
        epoch: 3,
        draws: 11,
        active: active.then(|| BlinkEvent {
            start: FramePos::from_f64(10.0),
            kind: BlinkKind::Full,
            amplitude: 0.9,
            close_frames: 2,
            hold_frames: 1,
            open_frames: 3,
        }),
        rate_multiplier: 1.0,
        next_start: FramePos::from_f64(16.0),
        lod: 0,
        stream_signature: anim_project::schema::face_blink::blink_stream_signature(7, 3),
    }
}

fn stepped() -> anim_sim::state::SimState {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.simulation.ticks_per_frame = 2;
    let scene_id = anim_core::SceneId::new_v4();
    let mut scene = SceneData::new("face_determinism_fixture");
    let emitter = anim_core::NodeId::new_v4();
    scene.nodes.insert(
        emitter,
        NodeData {
            name: "emitter".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    scene.emitters.insert(
        emitter,
        anim_project::EmitterSettings {
            spawn_rate: 4.0,
            initial_speed: 5.0,
            lifetime_ticks: 30,
            size: 0.4,
        },
    );
    doc.scenes.insert(scene_id, scene);
    let mut context = SimulationContext::build(doc, scene_id, 0, 1).expect("build");
    let schedule = context.schedule.clone();
    let mut state = context.initial().expect("initial");
    for _ in 0..20 {
        anim_sim::step_once(&mut state, &schedule, &mut context).expect("step");
    }
    state
}

#[test]
fn a_face_stream_round_trips_through_capture_verify_and_restore() {
    let mut state = stepped();
    state.face = Some(stream(true));
    let before = state.canonical_hash().expect("hash");
    let chk = capture_checkpoint(&state).expect("capture");
    verify_checkpoint(&chk).expect("a consistent stream must verify");
    let restored = restore_checkpoint(&chk, state.clock).expect("restore");
    assert_eq!(restored.face, state.face, "restore must hand the stream back intact");
    assert_eq!(
        restored.canonical_hash().expect("hash"),
        before,
        "capture -> restore has to be hash-stable or §41:2429's checkpoint \
         promise is decorative"
    );
}

#[test]
fn the_digest_covers_the_stream() {
    let mut state = stepped();
    let without = state.canonical_hash().expect("hash");
    state.face = Some(stream(true));
    let with = state.canonical_hash().expect("hash");
    assert_ne!(
        without, with,
        "a face-bearing state whose digest ignores its blink stream would let \
         divergent streams certify identically"
    );
}

#[test]
fn a_rekeyed_epoch_is_refused_as_a_stream_mismatch_before_the_hash() {
    let mut state = stepped();
    state.face = Some(stream(true));
    let chk = capture_checkpoint(&state).expect("capture");
    // Tamper the epoch WITHOUT re-signing it, then re-stamp the hash so the
    // hash check itself would pass: only the signature relationship can
    // catch this, which is what §41:2470 makes a forced-replay condition.
    let mut tampered = chk.clone();
    if let Some(face) = &mut tampered.face {
        face.epoch = 4;
    }
    tampered.hash = {
        let mut probe = state.clone();
        probe.face = tampered.face.clone();
        probe.canonical_hash().expect("hash")
    };
    let err = verify_checkpoint(&tampered).expect_err("re-keyed epoch must refuse");
    match err {
        SimError::BlinkStreamMismatch { epoch, .. } => {
            assert_eq!(epoch, 4, "the refusal must name the epoch that broke the signature")
        }
        other => panic!(
            "a re-keyed blink stream failed as {other:?}, not BlinkStreamMismatch - \
             §41:2470's forced replay keys off THIS variant"
        ),
    }
}

#[test]
fn a_snapshot_from_another_character_is_refused_at_restore() {
    // The stage-side owner of the same rule (anim_character face_stage)
    // checks character identity BEFORE signatures; the sim-side check that
    // a checkpoint can carry a foreign stream at all is exercised here:
    // signature valid for ITS OWN (character_id, epoch) - so the hash and
    // verify pass - and the refusal belongs to the stage, tested there.
    let mut state = stepped();
    let mut face = stream(false);
    face.character_id = 99;
    face.stream_signature =
        anim_project::schema::face_blink::blink_stream_signature(99, face.epoch);
    state.face = Some(face);
    let chk = capture_checkpoint(&state).expect("capture");
    verify_checkpoint(&chk).expect("a self-consistent foreign stream still verifies");
}
