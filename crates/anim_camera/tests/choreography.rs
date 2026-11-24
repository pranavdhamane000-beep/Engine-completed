//! T2 item 11 (ADR-0022): exported library APIs must return typed
//! `Err(Unsupported)` — a `todo!()` in a library aborts the CALLER'S
//! process, which for an export run means the whole job dies.

use anim_camera::choreography::{
    ActionAwareCameraPlanner, ChoreographyConfig, ReplanToken,
};
use anim_camera::{CameraError, CameraId, CameraResult};
use anim_commands::CommandProcessor;
use anim_core::{FramePos, NodeId, Rational, SceneId};
use anim_project::{NodeData, ProjectDocument, SceneData};
use anim_scene::SceneEvaluator;
use anim_sim::state::{initial_state, SimulationContext};

fn fixture() -> (ProjectDocument, SceneId) {
    let mut doc = ProjectDocument::new(anim_core::FrameRate::new(24, 1).unwrap());
    let scene_id = SceneId::from_u128(0xCAFE_0000_0000_0000_0000_0000_0000_0001);
    let mut scene = SceneData::new("choreo_fixture");
    scene.nodes.insert(
        NodeId::from_u128(0xCAFE_0000_0000_0000_0000_0000_0000_0002),
        NodeData {
            name: "cam_a".into(),
            parent: None,
            asset: None,
            properties: Default::default(),
        },
    );
    doc.scenes.insert(scene_id, scene);
    (doc, scene_id)
}

fn planner() -> ActionAwareCameraPlanner {
    ActionAwareCameraPlanner::new(CameraId::from_u64(1), ChoreographyConfig::default())
}

fn token() -> ReplanToken {
    let f = FramePos::new(0, Rational::zero()).unwrap();
    ReplanToken {
        id: Default::default(),
        affected_start: f,
        affected_end: f,
        reason: "probe".into(),
    }
}

#[test]
fn planner_apis_return_typed_unsupported_never_panic() {
    let (doc, scene_id) = fixture();
    let position = FramePos::new(0, Rational::zero()).unwrap();
    let snapshot = SceneEvaluator::evaluate(&doc, scene_id, position).unwrap();
    let mut context = SimulationContext::build(doc.clone(), scene_id, 0, 4).unwrap();
    let schedule = context.schedule.clone();
    let sim = initial_state(&snapshot, &schedule, &mut context).unwrap();
    let events: Vec<anim_camera::SceneEvent> = Vec::new();
    let mut processor = CommandProcessor::new(doc.clone());

    // Pre-fix these four calls PANIC (todo! inside a library). Catching
    // makes the evidence explicit instead of aborting the whole suite.
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut p = planner();
        let dry = p.dry_run(position, &snapshot, &sim, &events);
        assert!(
            matches!(dry, Err(CameraError::Unsupported(_))),
            "dry_run must return Unsupported, got {dry:?}"
        );
        assert!(
            matches!(
                p.run(position, &snapshot, &sim, &events, &mut processor),
                Err(CameraError::Unsupported(_))
            ),
            "run must return Unsupported"
        );
        assert!(
            matches!(
                p.replan_all(&snapshot, &sim, &events, &mut processor),
                Err(CameraError::Unsupported(_))
            ),
            "replan_all must return Unsupported"
        );
        assert!(
            matches!(
                p.replan_from(token(), &snapshot, &sim, &events, &mut processor),
                Err(CameraError::Unsupported(_))
            ),
            "replan_from must return Unsupported"
        );
    }));
    assert!(
        caught.is_ok(),
        "a choreography API still PANICS — a library must return Err, not abort the process"
    );
}

#[test]
fn dry_run_signature_is_fallible() {
    // The repaired signature is CameraResult<DryRunResult>, forcing every
    // caller to handle the unsupported case — the pre-fix bare
    // DryRunResult return made the panic unavoidable and invisible.
    let (doc, scene_id) = fixture();
    let position = FramePos::new(0, Rational::zero()).unwrap();
    let snapshot = SceneEvaluator::evaluate(&doc, scene_id, position).unwrap();
    let mut context = SimulationContext::build(doc.clone(), scene_id, 0, 4).unwrap();
    let schedule = context.schedule.clone();
    let sim = initial_state(&snapshot, &schedule, &mut context).unwrap();
    let out: CameraResult<anim_camera::choreography::DryRunResult> =
        planner().dry_run(position, &snapshot, &sim, &[]);
    assert!(matches!(out, Err(CameraError::Unsupported(_))));
}
