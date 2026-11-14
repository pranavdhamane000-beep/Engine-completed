//! WP19 face pipeline validation (spec §41 Validation).
//!
//! The command layer is the ONLY mutation route and the document is the
//! single source of truth. This suite closes the loop:
//!
//! `command -> document -> solver -> published solution`
//!
//! It proves that the saved face data actually drives the evaluation, and
//! that undo restores the evaluation exactly.

use anim_character::face::{
    canonical_rig, channel_id, eval_face, FaceContext, FaceSolverState,
};
use anim_commands::command::Command;
use anim_commands::envelope::CommandEnvelope;
use anim_commands::CommandProcessor;
use anim_core::{FramePos, FrameRate, Rational};
use anim_project::property::Easing;
use anim_project::schema::expression_library::{
    EmotionFamily, ExpressionLibrary, ExpressionPreset, ExpressionPresetId,
};
use anim_project::schema::face_rig::{
    FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone,
};
use anim_project::schema::face_timeline::{ActingLane, ActingLaneId, FaceKeyframe};
use anim_project::ProjectDocument;

fn document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    // The document carries the CANONICAL rig, so the saved channel ids are
    // the canonical ones the solver uses.
    doc.face.rig = Some(canonical_rig());
    doc.face.expressions = ExpressionLibrary::new();
    doc.face.expressions.insert(ExpressionPreset {
        id: ExpressionPresetId::from_u64(1),
        family: EmotionFamily::Joy,
        weights: vec![(channel_id("expression_smile").unwrap(), 0.8)],
        asymmetry_cap: 0.15,
    });
    doc
}

fn apply(proc: &mut CommandProcessor, label: &str, cmd: Command) {
    let env = CommandEnvelope::new(proc.document(), label, vec![cmd]);
    proc.apply(env).unwrap();
}

/// Evaluate the face from the processor's CURRENT document.
fn evaluate(proc: &mut CommandProcessor, tick: f64) -> anim_character::face::FaceSolution {
    let context = FaceContext::from_face_data(&proc.document().face);
    let mut state = FaceSolverState::default();
    let rig = canonical_rig();
    let timeline = proc.document().face.timeline.clone();
    eval_face(FramePos::from_f64(tick), &timeline, &rig, &context, &mut state).unwrap()
}

#[test]
fn an_applied_expression_drives_the_evaluation() {
    let mut proc = CommandProcessor::new(document());
    let before = evaluate(&mut proc, 0.0);
    assert!(before.weights.get(channel_id("expression_smile").unwrap()).abs() < 1e-12);

    apply(
        &mut proc,
        "joy",
        Command::ApplyExpression {
            preset: ExpressionPresetId::from_u64(1),
            intensity: 1.0,
        },
    );
    let after = evaluate(&mut proc, 0.0);
    assert!(
        (after.weights.get(channel_id("expression_smile").unwrap()) - 0.8).abs() < 1e-12
    );

    // The undo restores the evaluation exactly.
    proc.undo().unwrap();
    let restored = evaluate(&mut proc, 0.0);
    assert_eq!(restored.weights, before.weights);
}

#[test]
fn the_expression_intensity_scales_the_evaluation() {
    let mut proc = CommandProcessor::new(document());
    apply(
        &mut proc,
        "joy",
        Command::ApplyExpression {
            preset: ExpressionPresetId::from_u64(1),
            intensity: 0.25,
        },
    );
    let solution = evaluate(&mut proc, 0.0);
    assert!(
        (solution.weights.get(channel_id("expression_smile").unwrap()) - 0.2).abs() < 1e-12
    );
}

#[test]
fn an_authored_face_key_drives_the_evaluation() {
    let mut proc = CommandProcessor::new(document());
    apply(
        &mut proc,
        "key",
        Command::AddFaceKey {
            key: FaceKeyframe {
                tick: FramePos::from_f64(0.0),
                channel: channel_id("jaw_open").unwrap(),
                value: 0.65,
                ease: Easing::Linear,
            },
        },
    );
    let solution = evaluate(&mut proc, 0.0);
    assert!((solution.weights.get(channel_id("jaw_open").unwrap()) - 0.65).abs() < 1e-12);
}

#[test]
fn an_acting_lane_drives_the_evaluation() {
    let mut proc = CommandProcessor::new(document());
    apply(
        &mut proc,
        "lane",
        Command::SetActingLane {
            lane: ActingLane {
                id: ActingLaneId::from_u64(1),
                preset: Some(ExpressionPresetId::from_u64(1)),
                weight: 0.5,
                attack: Rational::new(0, 1).unwrap(),
                hold: Rational::new(1, 1).unwrap(),
                decay: Rational::new(0, 1).unwrap(),
                range: (FramePos::from_f64(0.0), FramePos::from_f64(48.0)),
                priority: 2,
            },
        },
    );
    let solution = evaluate(&mut proc, 0.0);
    // lane_weight * envelope(1) * preset_channel(0.8) = 0.4
    assert!(
        (solution.weights.get(channel_id("expression_smile").unwrap()) - 0.4).abs() < 1e-12
    );
}

#[test]
fn the_global_amplitude_scales_the_whole_evaluation() {
    let mut proc = CommandProcessor::new(document());
    apply(
        &mut proc,
        "key",
        Command::AddFaceKey {
            key: FaceKeyframe {
                tick: FramePos::from_f64(0.0),
                channel: channel_id("jaw_open").unwrap(),
                value: 1.0,
                ease: Easing::Linear,
            },
        },
    );
    apply(&mut proc, "amplitude", Command::SetFaceAmplitude { amplitude: 0.5 });
    let solution = evaluate(&mut proc, 0.0);
    assert!((solution.weights.get(channel_id("jaw_open").unwrap()) - 0.5).abs() < 1e-12);
}

#[test]
fn the_evaluation_is_deterministic_across_runs() {
    let mut proc = CommandProcessor::new(document());
    apply(
        &mut proc,
        "joy",
        Command::ApplyExpression {
            preset: ExpressionPresetId::from_u64(1),
            intensity: 0.8,
        },
    );
    let a = evaluate(&mut proc, 12.0);
    let b = evaluate(&mut proc, 12.0);
    assert_eq!(a.weights, b.weights);
    assert_eq!(a.viseme, b.viseme);
    assert_eq!(a.lod, b.lod);
}

#[test]
fn the_face_evaluates_against_the_canonical_rig() {
    // The canonical rig carries the same channel ids the document's rig
    // uses, so the saved keys resolve.
    let mut proc = CommandProcessor::new(document());
    apply(
        &mut proc,
        "key",
        Command::AddFaceKey {
            key: FaceKeyframe {
                tick: FramePos::from_f64(0.0),
                channel: channel_id("expression_smile").unwrap(),
                value: 0.3,
                ease: Easing::Linear,
            },
        },
    );
    let solution = evaluate(&mut proc, 0.0);
    assert!(solution.weights.is_normalized());
    assert!(
        (solution.weights.get(channel_id("expression_smile").unwrap()) - 0.3).abs() < 1e-12
    );
}
