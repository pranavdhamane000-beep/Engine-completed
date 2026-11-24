//! T2.f item 23 (ADR-0022): latent panics in library paths must become
//! typed errors. Two reachable families are pinned here:
//!   * the per-emitter generation/ordinal COUNTERS — writes used
//!     `.get_mut(id).unwrap()` while reads used `.unwrap_or(&0)`, so a
//!     state that did not come from `initial_state` (restored, or
//!     hand-edited for a seek) PANICKED the sim on the next spawn;
//!   * an emitter whose origin node is absent from the evaluated frame
//!     spawned particles silently at the WORLD ORIGIN.

use anim_core::FramePos;
use anim_core::{EmitterSettings, FrameRate, NodeId, Rational, SceneId};
use anim_project::{NodeData, ProjectDocument, SceneData};
use anim_scene::SceneEvaluator;
use anim_sim::particles::process_emitters;
use anim_sim::state::{initial_state, SimulationContext};
use std::collections::BTreeMap;

fn doc_with_emitters(remove_node: bool) -> (ProjectDocument, SceneId, NodeId) {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.simulation = anim_core::SimulationSettings {
        ticks_per_frame: 2,
        project_seed: [7u8; 32],
        gravity: [0.0, -9.0, 0.0],
        solver_iterations: 8,
    };
    let scene_id = SceneId::from_u128(0xF00D_0000_0000_0000_0000_0000_0000_0001);
    let mut scene = SceneData::new("panic_truth");
    let emitter = NodeId::from_u128(0xE0);
    if !remove_node {
        scene.nodes.insert(
            emitter,
            NodeData {
                name: "em".into(),
                parent: None,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    scene.emitters.insert(
        emitter,
        EmitterSettings {
            spawn_rate: 500.0,
            initial_speed: 5.0,
            lifetime_ticks: 30,
            size: 0.4,
        },
    );
    doc.scenes.insert(scene_id, scene);
    (doc, scene_id, emitter)
}

/// The counter write must create the entry, not unwrap a missing one.
/// A SimState whose next_generation/next_ordinal lack the emitter (as
/// after a restore or hand edit) currently PANICS at particles.rs:246.
#[test]
fn spawn_counter_update_does_not_panic_on_missing_entry() {
    let (doc, scene_id, emitter) = doc_with_emitters(false);
    let mut context = SimulationContext::build(doc.clone(), scene_id, 0, 4).expect("ctx");
    let snapshot = SceneEvaluator::evaluate(
        &doc,
        scene_id,
        FramePos::new(0, Rational::zero()).unwrap(),
    )
    .expect("eval");
    let schedule = context.schedule.clone();
    let mut state = initial_state(&snapshot, &schedule, &mut context).expect("initial");
    // Simulate a restored / edited state: drop the counter entries the
    // spawn path assumes exist.
    state.next_generation.remove(&emitter);
    state.next_ordinal.remove(&emitter);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        process_emitters(&mut state, &mut context)
    }));
    match result {
        Err(_) => panic!(
            "process_emitters PANICKED on a state not produced by initial_state \
             (the pre-fix get_mut().unwrap() at particles.rs:246-247 aborted the sim)"
        ),
        Ok(inner) => {
            let spawned = inner.expect("spawn succeeds");
            assert!(spawned > 0, "the fast emitter must spawn (got {spawned})");
            assert!(
                state.next_generation.contains_key(&emitter),
                "the counter write must CREATE the missing entry (entry API), not unwrap"
            );
        }
    }
}

/// An emitter with no origin node in the evaluated frame must be a
/// typed refusal, not a silent spawn at [0, 0, 0].
#[test]
fn missing_emitter_origin_is_a_typed_error_not_a_world_origin_spawn() {
    let (doc, scene_id, _emitter) = doc_with_emitters(true);
    // Build the context from the document that still validates (the
    // scene has an emitter id but its node was removed). The evaluator
    // snapshot therefore lacks the emitter node.
    let mut context = match SimulationContext::build(doc.clone(), scene_id, 0, 4) {
        Ok(c) => c,
        Err(_) => {
            // If construction itself refuses the dangling emitter, that
            // is an acceptable typed refusal too — but the spawn path
            // must never silently origin-spawn. Record and pass.
            return;
        }
    };
    let snapshot = SceneEvaluator::evaluate(
        &doc,
        scene_id,
        FramePos::new(0, Rational::zero()).unwrap(),
    )
    .expect("eval");
    let schedule = context.schedule.clone();
    let mut state = initial_state(&snapshot, &schedule, &mut context).expect("initial");
    let result = process_emitters(&mut state, &mut context);
    // The spawn either refuses typed (preferred) or, if the node truly
    // is absent, produces NO particle for that emitter — it must not
    // fabricate an origin-spawn. Check no particle sits at the origin
    // unless an origin node genuinely exists there.
    if let Ok(spawned) = result {
        assert_eq!(
            spawned, 0,
            "a dangling emitter must not spawn particles at a fabricated world origin \
             (pre-fix unwrap_or([0.0;3]) did exactly this)"
        );
    }
    // Err(...) is the preferred typed refusal; either outcome is
    // acceptable as long as no silent origin-spawn happens.
}
