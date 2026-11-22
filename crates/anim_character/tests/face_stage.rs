//! #29-a: the face-solve stage — the solver's window into the production
//! frame loop. Pinned here:
//! (i) the stage refuses to exist when there is nothing to solve or no rig to
//!     solve with (the CLI turns the second into a strict refusal, never a
//!     silent pass);
//! (ii) a forward solve is reproducible across runs (the determinism property
//!     the strict gate's evidence rests on);
//! (iii) the pair of published facts the gate consumes — `solved_key` (what
//!     the face asked for) and `override_key` (what the library held) — differ
//!     exactly when the library lacks the key, and agree once it is authored.

use anim_character::face::stage::FaceSolveStage;
use anim_character::face::{eval_face, FaceContext, FaceSolverState};
use anim_core::FramePos;
use anim_core::FrameRate;
use anim_project::schema::face_override::{CelRef, FaceKey};
use anim_project::schema::face_rig::{
    FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
};
use anim_project::schema::face_timeline::FaceTimeline;
use anim_project::ProjectDocument;

fn rig() -> FaceRig {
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

fn face_document(with_rig: bool) -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).expect("rate"));
    if with_rig {
        doc.face.rig = Some(rig());
    }
    doc.face.timeline = FaceTimeline::new();
    doc
}

#[test]
fn the_stage_refuses_to_exist_without_face_or_without_rig() {
    assert!(
        FaceSolveStage::from_face_data(
            &ProjectDocument::new(FrameRate::new(24, 1).expect("rate")).face
        )
        .is_none(),
        "an empty face has no records to gate; a stage over it would be a \
         strict-mode flag that never refuses anything real"
    );
    assert!(
        FaceSolveStage::from_face_data(&face_document(false).face).is_none(),
        "face data without a rig cannot produce an L0 cel key; the CLI must \
         refuse --strict rather than quietly skip the gate"
    );
    assert!(FaceSolveStage::from_face_data(&face_document(true).face).is_some());
}

#[test]
fn a_forward_solve_is_reproducible_across_stages() {
    let doc = face_document(true);
    let mut a = FaceSolveStage::from_face_data(&doc.face).expect("stage a");
    let mut b = FaceSolveStage::from_face_data(&doc.face).expect("stage b");
    for frame in 0..10i64 {
        let at = FramePos::from_f64(frame as f64);
        let sa = a.solve_at(at).expect("solve a");
        let sb = b.solve_at(at).expect("solve b");
        assert_eq!(
            sa, sb,
            "frame {frame} diverged between two stages over \
                            the same document - the strict gate's evidence \
                            would not be reproducible"
        );
    }
}

/// The pair of facts the strict gate consumes, pinned WITHOUT recomputing
/// bucket math: ask the stage what it solved, author that exact key into the
/// library, and the same solve resolves. A stage whose `solved_key` and
/// `override_key` agreed even on an empty library would make the gate vacuous.
#[test]
fn solved_key_reports_the_want_and_override_key_reports_the_match() {
    let doc = face_document(true);
    let mut stage = FaceSolveStage::from_face_data(&doc.face).expect("stage");
    let at = FramePos::from_f64(0.0);
    let first = stage.solve_at(at).expect("solve");
    assert_eq!(
        first.override_key, None,
        "an empty cel library must not resolve - if this ever yields Some the \
         strict refusal has no case left to refuse"
    );
    let want: FaceKey = first.solved_key;

    let mut doc2 = face_document(true);
    doc2.face.cels.insert(want, CelRef("closeup".into()));
    let mut stage2 = FaceSolveStage::from_face_data(&doc2.face).expect("stage 2");
    let second = stage2.solve_at(at).expect("solve 2");
    assert_eq!(
        second.solved_key, want,
        "the built key drifted when only the \
                                         library changed - solved_key must be \
                                         a function of the solve, not of the \
                                         lookup"
    );
    assert_eq!(
        second.override_key,
        Some(want),
        "authoring the exact solved key must resolve - otherwise the strict \
         PASS case is unreachable and the gate only ever refuses"
    );
}

/// The stage must agree with the function it wraps - `eval_face` - frame for
/// frame, or the gate is testing a private re-implementation instead of the
/// solver (the same "test the mapping, not the label" lesson as #42).
#[test]
fn the_stage_delegates_to_eval_face_exactly() {
    let doc = face_document(true);
    let context = FaceContext::from_face_data(&doc.face);
    let timeline = doc.face.timeline.clone();
    let rig = rig();
    let mut direct_state = FaceSolverState::default();
    let mut stage = FaceSolveStage::from_face_data(&doc.face).expect("stage");
    for frame in 0..6i64 {
        let at = FramePos::from_f64(frame as f64);
        let direct =
            eval_face(at, &timeline, &rig, &context, &mut direct_state).expect("direct");
        assert_eq!(
            direct,
            stage.solve_at(at).expect("stage"),
            "frame {frame}: the stage's solution diverged from eval_face under \
             the same state progression"
        );
    }
}

/// #29-R2, spec §41:2429's promise in one test: a stream restored from a
/// mid-run snapshot continues EXACTLY as the uninterrupted run — blinks and
/// all. The dense profile is load-bearing: without an actual blink firing,
/// "continuity" would be a claim about a stream that never moved, which is
/// the vacuity the assert below refuses.
#[test]
fn a_restored_stream_continues_exactly_where_the_snapshot_left_it() {
    use anim_project::schema::face_blink::BlinkProfile;
    let mut doc = face_document(true);
    doc.face.blink_profile = BlinkProfile {
        base_interval_frames: 4.0,
        interval_jitter: 0.0,
        close_frames: 1,
        hold_frames: 0,
        open_frames: 1,
        first_delay_frames: 2,
    };
    let mut a = FaceSolveStage::from_face_data(&doc.face).expect("stage a");
    let mut continuous = Vec::new();
    let mut snapshot_at_five = None;
    for frame in 0..12i64 {
        let at = FramePos::from_f64(frame as f64);
        let s = a.solve_at(at).expect("solve a");
        if frame == 5 {
            snapshot_at_five = Some(a.snapshot());
        }
        continuous.push(s);
    }
    assert!(
        continuous.iter().any(|s| s.blink.active.is_some()),
        "the dense profile never blinked - the continuity claim below is vacuous"
    );
    let snap = snapshot_at_five.expect("snapshot at frame 5");
    assert!(
        snap.draws > 0,
        "the snapshot predates any blink draw - restore proves nothing"
    );

    let mut b = FaceSolveStage::from_face_data(&doc.face).expect("stage b");
    b.restore(&snap).expect("a self-consistent snapshot restores");
    assert_eq!(
        b.snapshot(),
        snap,
        "restore must actually SEED the stream - continuity alone cannot tell a \n         seeded stage from a regenerating one, because advance_blink replays \n         deterministically either way (§41:2429 checkpoints the position for a \n         reason)"
    );
    for frame in 6..12i64 {
        let at = FramePos::from_f64(frame as f64);
        let sb = b.solve_at(at).expect("solve b");
        assert_eq!(
            sb, continuous[frame as usize],
            "frame {frame} diverged after restore - a checkpointed stream must \
             replay tail-identical, that is the whole §41:2429 promise"
        );
    }
}

#[test]
fn restore_refuses_a_rekeyed_epoch_and_a_foreign_character() {
    let doc = face_document(true);
    let mut stage = FaceSolveStage::from_face_data(&doc.face).expect("stage");
    stage.solve_at(FramePos::from_f64(0.0)).expect("solve");
    let snap = stage.snapshot();

    let mut rekeyed = snap.clone();
    rekeyed.epoch = snap.epoch ^ 0b1010; // signature no longer describes the epoch
    let err = stage
        .restore(&rekeyed)
        .expect_err("a re-keyed epoch must refuse to seed the stream");
    assert!(
        err.to_string().contains("blink stream mismatch"),
        "the refusal must name the §41:2470 condition, got: {err}"
    );

    let mut foreign = snap.clone();
    foreign.character_id = 4242;
    // Re-signed for its OWN key material, so only the character check can
    // catch it - the stream is internally consistent but belongs elsewhere.
    foreign.stream_signature =
        anim_project::schema::face_blink::blink_stream_signature(4242, foreign.epoch);
    let err = stage
        .restore(&foreign)
        .expect_err("a foreign character's stream must refuse to seed");
    assert!(
        err.to_string().contains("different character"),
        "the character refusal must say so, got: {err}"
    );
}

#[test]
fn framing_controls_lod_history_and_the_selected_key_side() {
    use anim_character::face::FaceLod;
    let document = face_document(true);
    let mut stage = FaceSolveStage::from_face_data(&document.face).unwrap();
    let wide = stage.solve_with_framing(FramePos::zero(), 0.1, false, 0).unwrap();
    assert_eq!(wide.lod, FaceLod::L1);
    let band = stage.solve_with_framing(FramePos::from_f64(1.0), 0.195, false, 0).unwrap();
    assert_eq!(band.lod, FaceLod::L1);
    assert_eq!(stage.snapshot().lod, FaceLod::L1 as u8);
    let close = stage.solve_with_framing(FramePos::from_f64(2.0), 0.4, true, 1).unwrap();
    assert_eq!(close.lod, FaceLod::L0);
    assert_eq!(close.solved_key.camera_side, 1);
    let legacy = stage.solve_at(FramePos::from_f64(3.0)).unwrap();
    assert_eq!(legacy.lod, FaceLod::L0);
    assert_eq!(legacy.solved_key.camera_side, 0);
}

/// Task 02 of the production blueprint: the crate's NORMAL dependency graph
/// must not reach `anim_sim`. The checkpoint block it snapshots is now
/// `anim_project::schema::face_blink::FaceStreamState`, so the stage can name
/// it without the edge that used to make `anim_sim -> anim_character` a cycle
/// (ADR-0030 D1). A dev-dependency may still reach the sim; `cargo tree -e
/// normal` is the contract this pins.
///
/// `include_str!` embeds the manifest, so re-adding the dependency cannot
/// pass this test without also rebuilding it.
#[test]
fn the_normal_dependency_graph_does_not_reach_anim_sim() {
    let manifest = include_str!("../Cargo.toml");
    let keys = normal_dependency_keys(manifest);
    assert!(
        !keys.iter().any(|key| key == "anim_sim"),
        "anim_character lists anim_sim under [dependencies]; the face stage must \
         name anim_project::schema::face_blink::FaceStreamState directly instead \
         of routing the checkpoint type through the sim crate. Keys: {keys:?}"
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
