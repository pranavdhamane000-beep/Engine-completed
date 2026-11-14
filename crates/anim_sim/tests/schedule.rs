//! T2 item 9 (ADR-0022): the compiled schedule must place events at
//! ceil(t × rate) TICKS. This asserts tick VALUES for known times —
//! hash-only determinism tests cannot see a wrong-but-identical schedule.

use anim_core::{EventDefinitionId, FrameRate, NodeId, Rational, SceneId};
use anim_project::{EventDefinition, EventKind, NodeData, ProjectDocument, SceneData};
use anim_sim::SimulationClock;
use anim_sim::TickSchedule;
use std::collections::BTreeMap;

fn fixture(times: Vec<Rational>, ticks_per_frame: u32) -> (ProjectDocument, SceneId) {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).expect("24fps"));
    doc.simulation.ticks_per_frame = ticks_per_frame;
    let scene_id = SceneId::from_u128(0x0FE0_0000_0000_0000_0000_0000_0000_0001);
    let mut scene = SceneData::new("tick_fixture");
    let node = NodeId::from_u128(0x0FE1_0000_0000_0000_0000_0000_0000_0001);
    scene.nodes.insert(
        node,
        NodeData {
            name: "tick_source".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    scene.events.insert(
        EventDefinitionId::from_u128(0x0FE2_0000_0000_0000_0000_0000_0000_0001),
        EventDefinition {
            name: "tick_probe".into(),
            kind: EventKind::Note,
            priority: 0,
            source: node,
            asset: None,
            times,
            params: BTreeMap::new(),
        },
    );
    doc.scenes.insert(scene_id, scene);
    (doc, scene_id)
}

fn ticks_of(doc: &ProjectDocument, scene: SceneId, ticks_per_frame: u32) -> Vec<i64> {
    let clock =
        SimulationClock::new(FrameRate::new(24, 1).unwrap(), ticks_per_frame).unwrap();
    let schedule = TickSchedule::compile(doc, scene, clock).expect("compiles");
    schedule.events.iter().map(|e| e.tick.0).collect()
}

#[test]
fn event_ticks_are_ceil_of_time_times_rate() {
    // rate = 24 fps × 1 tick/frame = 24 ticks/s.
    // t = 0 s -> 0; t = 1/24 s -> 1; t = 1 s -> 24;
    // t = 599/576 s (= 24.96 ticks) -> ceil -> 25.
    let times = vec![
        Rational::new(0, 1).unwrap(),
        Rational::new(1, 24).unwrap(),
        Rational::new(1, 1).unwrap(),
        Rational::new(599, 576).unwrap(),
    ];
    let (doc, scene) = fixture(times.clone(), 1);
    assert_eq!(ticks_of(&doc, scene, 1), vec![0, 1, 24, 25]);

    // rate = 48 ticks/s (24 fps, N=2): t = 1/2 s -> 24 exactly,
    // matching the determinism.rs fixture comment ("tick 24 at rate 48").
    let half = vec![Rational::new(1, 2).unwrap(), Rational::new(1, 1).unwrap()];
    let (doc2, scene2) = fixture(half, 2);
    assert_eq!(ticks_of(&doc2, scene2, 2), vec![24, 48]);
}

#[test]
fn subtick_times_never_collapse_to_zero_by_division() {
    // The pre-fix formula computed ceil(t ÷ rate): t = 1 s at 24 fps gave
    // tick 1, and every event earlier than ~2 s gave tick 0 — the whole
    // schedule collapsed toward the start. One second must be 24 ticks.
    let times = vec![Rational::new(1, 1).unwrap()];
    let (doc, scene) = fixture(times, 1);
    let t = ticks_of(&doc, scene, 1);
    assert_eq!(t, vec![24], "1 s at 24 fps × 1 is tick 24, not {:?}", t);
}
