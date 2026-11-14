//! WP14 VFX command validation (spec §29).
//!
//! The VFX command set validates against the current state, mutates forward
//! and returns the EXACT inverse. An error leaves the document UNCHANGED.

use anim_commands::command::Command;
use anim_commands::envelope::CommandEnvelope;
use anim_commands::{CommandError, CommandProcessor};
use anim_core::{ChainId, FramePos, FrameRate, NodeId, SceneId};
use anim_project::schema::secondary::{
    ChainParams, ColliderId, ColliderShape, FollowDriverComponent, SecondaryChainComponent,
    WarmupSpec,
};
use anim_project::schema::vfx::{
    CinematicEffect, EmitterId, EmitterSpec, IntensityCurve, PostEffectId, PostEffectKind,
    PostEffectRequest, StylizedEffectId, StylizedEffectKind, StylizedEffectRequest,
};
use anim_project::{ProjectDocument, SceneData};

fn document() -> (ProjectDocument, SceneId) {
    let scene_id = SceneId::from_u128(1);
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.scenes.insert(scene_id, SceneData::new("arena"));
    (doc, scene_id)
}

fn apply(proc: &mut CommandProcessor, label: &str, cmd: Command) {
    let env = CommandEnvelope::new(proc.document(), label, vec![cmd]);
    proc.apply(env).unwrap();
}

fn chain() -> SecondaryChainComponent {
    SecondaryChainComponent {
        id: ChainId::from_u64(1),
        anchor: NodeId::from_u128(2),
        tip_marker: None,
        rest_lengths: vec![0.1, 0.1, 0.1],
        radius: 0.01,
        segments: 3,
        material: "hair".into(),
        params: ChainParams::default(),
        colliders: Vec::new(),
        warmup: WarmupSpec::default(),
    }
}

fn stylized() -> StylizedEffectRequest {
    StylizedEffectRequest {
        id: StylizedEffectId::from_u64(1),
        kind: StylizedEffectKind::ImpactFlash,
        span: (FramePos::from_f64(0.0), FramePos::from_f64(24.0)),
        parameters: vec![1.0],
        priority: 0,
    }
}

fn post() -> PostEffectRequest {
    PostEffectRequest {
        id: PostEffectId::from_u64(1),
        kind: PostEffectKind::Bloom,
        order: 1,
        span: (FramePos::from_f64(0.0), FramePos::from_f64(24.0)),
        parameters: vec![0.5],
    }
}

#[test]
fn attaching_a_chain_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "attach chain",
        Command::AttachSecondaryChain { scene_id: scene, chain: chain() },
    );
    assert_eq!(proc.document().scenes.get(&scene).unwrap().chains.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn a_chain_with_mismatched_rest_lengths_is_rejected_without_mutation() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    let mut bad = chain();
    bad.rest_lengths.pop();
    let env = CommandEnvelope::new(
        proc.document(),
        "bad chain",
        vec![Command::AttachSecondaryChain { scene_id: scene, chain: bad }],
    );
    assert!(matches!(proc.apply(env).unwrap_err(), CommandError::Validation(_)));
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn setting_the_chain_params_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    apply(
        &mut proc,
        "attach chain",
        Command::AttachSecondaryChain { scene_id: scene, chain: chain() },
    );
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "params",
        Command::SetChainParams {
            scene_id: scene,
            chain: ChainId::from_u64(1),
            params: ChainParams { stiffness_hz: 12.0, ..ChainParams::default() },
        },
    );
    assert_eq!(
        proc.document()
            .scenes
            .get(&scene)
            .unwrap()
            .chains
            .get(&ChainId::from_u64(1))
            .unwrap()
            .params
            .stiffness_hz,
        12.0
    );

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn the_collider_filter_rejects_an_unknown_collider() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    apply(
        &mut proc,
        "attach chain",
        Command::AttachSecondaryChain { scene_id: scene, chain: chain() },
    );
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    let env = CommandEnvelope::new(
        proc.document(),
        "bad filter",
        vec![Command::SetChainColliderFilter {
            scene_id: scene,
            chain: ChainId::from_u64(1),
            colliders: vec![ColliderId::from_u64(404)],
        }],
    );
    assert!(matches!(proc.apply(env).unwrap_err(), CommandError::Validation(_)));
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn the_collider_filter_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    apply(
        &mut proc,
        "attach chain",
        Command::AttachSecondaryChain { scene_id: scene, chain: chain() },
    );
    apply(
        &mut proc,
        "collider",
        Command::RegisterCollider {
            scene_id: scene,
            id: ColliderId::from_u64(1),
            shape: ColliderShape::Sphere { center: [0.0, 0.0], radius: 1.0 },
        },
    );
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "filter",
        Command::SetChainColliderFilter {
            scene_id: scene,
            chain: ChainId::from_u64(1),
            colliders: vec![ColliderId::from_u64(1)],
        },
    );
    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn queueing_and_removing_a_stylized_effect_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(&mut proc, "queue", Command::QueueVfx { scene_id: scene, request: stylized() });
    assert_eq!(proc.document().scenes.get(&scene).unwrap().stylized.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn the_intensity_curve_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    apply(&mut proc, "queue", Command::QueueVfx { scene_id: scene, request: stylized() });
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    let mut curve = IntensityCurve::default();
    curve.insert(FramePos::from_f64(0.0), 0.0);
    curve.insert(FramePos::from_f64(10.0), 1.0);
    apply(
        &mut proc,
        "curve",
        Command::SetVfxIntensityCurve {
            scene_id: scene,
            id: StylizedEffectId::from_u64(1),
            curve,
        },
    );
    assert_eq!(proc.document().scenes.get(&scene).unwrap().intensity_curves.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn pushing_and_replacing_a_post_effect_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    apply(&mut proc, "push", Command::PushPostEffect { scene_id: scene, request: post() });
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "replace",
        Command::ReplacePostEffect {
            scene_id: scene,
            id: PostEffectId::from_u64(1),
            request: PostEffectRequest { order: 2, parameters: vec![0.9], ..post() },
        },
    );
    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn the_emitter_preset_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    let emitter = EmitterSpec { id: EmitterId::from_u64(1), ..EmitterSpec::default() };
    apply(&mut proc, "emitter", Command::AttachEmitter { scene_id: scene, emitter });
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "preset",
        Command::SetEmitterPreset {
            scene_id: scene,
            id: EmitterId::from_u64(1),
            preset: "spark".into(),
        },
    );
    assert_eq!(
        proc.document()
            .scenes
            .get(&scene)
            .unwrap()
            .vfx_emitters
            .get(&EmitterId::from_u64(1))
            .unwrap()
            .preset,
        "spark"
    );

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn registering_a_cinematic_effect_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "register",
        Command::RegisterCinematicEffect {
            scene_id: scene,
            effect: CinematicEffect {
                name: "impact_ring".into(),
                kind: StylizedEffectKind::Shockwave,
                parameters: vec![1.0],
                duration_frames: 12,
            },
        },
    );
    assert_eq!(proc.document().scenes.get(&scene).unwrap().cinematic_effects.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn clearing_the_vfx_at_a_frame_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    apply(&mut proc, "queue", Command::QueueVfx { scene_id: scene, request: stylized() });
    apply(&mut proc, "push", Command::PushPostEffect { scene_id: scene, request: post() });
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "clear",
        Command::ClearVfxAt { scene_id: scene, at: FramePos::from_f64(12.0) },
    );
    assert!(proc.document().scenes.get(&scene).unwrap().stylized.is_empty());
    assert!(proc.document().scenes.get(&scene).unwrap().post_effects.is_empty());

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}

#[test]
fn a_follow_driver_is_undone_exactly() {
    let (doc, scene) = document();
    let mut proc = CommandProcessor::new(doc);
    let before = proc.document().scenes.get(&scene).unwrap().clone();

    apply(
        &mut proc,
        "driver",
        Command::SetFollowDriver {
            scene_id: scene,
            bone: NodeId::from_u128(3),
            driver: FollowDriverComponent::default(),
        },
    );
    assert_eq!(proc.document().scenes.get(&scene).unwrap().follow_drivers.len(), 1);

    proc.undo().unwrap();
    assert_eq!(proc.document().scenes.get(&scene).unwrap(), &before);
}
