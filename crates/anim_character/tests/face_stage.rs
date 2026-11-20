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
