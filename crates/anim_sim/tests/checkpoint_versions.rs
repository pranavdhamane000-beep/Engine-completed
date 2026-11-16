//! WP22 Tier 3 (ADR-0023): the checkpoint envelope records two versions and
//! NOTHING reads them.
//!
//! Commit 85fea7b (WP22 T2.9) bumped `SIMULATION_INPUT_VERSION` 1 → 2 with
//! the stated justification: "checkpoints record the input version and old
//! captures must not masquerade as new-semantics ones". `capture_checkpoint`
//! does record both fields (`checkpoint.rs:172-173`), but `restore_checkpoint`
//! (`checkpoint.rs:226-230`) only calls `verify_checkpoint`, whose hash is
//! computed over the evolving STATE payload and DELIBERATELY EXCLUDES the
//! envelope (`checkpoint.rs:191-194`). So the field that was bumped to prevent
//! masquerading is unread, and the protection the bump claimed does not exist.
//!
//! Disclosed honestly: `Checkpoint` is never persisted in this repo (the only
//! store is the in-process `CheckpointCache`, and no other crate names
//! `Checkpoint`), so no production path can currently produce a mismatched
//! capture. This is the API boundary where one will arrive — charged as a
//! missing reader on a documented guarantee, not as live data loss.

use anim_core::{EmitterSettings, FrameRate, NodeId, SceneId, SpringEdge, SpringEdgeId};
use anim_project::{NodeData, ProjectDocument, SceneData};
use anim_sim::checkpoint::verify_checkpoint;
use anim_sim::state::SimulationContext;
use anim_sim::{
    capture_checkpoint, restore_checkpoint, Checkpoint, SimError, SimulationClock,
    SIMULATION_INPUT_VERSION, SIM_ALGORITHM_VERSION,
};
use std::collections::BTreeMap;

/// Two emitters + a spring edge, stepped until particles exist: the
/// checkpoint under test comes from a real evolved state, and travels with
/// the clock that state ran on (a checkpoint never carries its clock).
fn evolved() -> (Checkpoint, SimulationClock) {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.simulation = anim_core::SimulationSettings {
        ticks_per_frame: 2,
        project_seed: [42u8; 32],
        gravity: [0.0, -9.0, 0.0],
        solver_iterations: 8,
    };
    let scene_id = SceneId::new_v4();
    let mut scene = SceneData::new("checkpoint_version_fixture");
    let a = NodeId::new_v4();
    let b = NodeId::new_v4();
    for (id, name) in [(a, "emitter_a"), (b, "emitter_b")] {
        scene.nodes.insert(
            id,
            NodeData {
                name: name.into(),
                parent: None,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
        scene.emitters.insert(
            id,
            EmitterSettings {
                spawn_rate: 4.0,
                initial_speed: 5.0,
                lifetime_ticks: 30,
                size: 0.4,
            },
        );
    }
    scene.springs.insert(
        SpringEdgeId::new_v4(),
        SpringEdge { a, b, rest_length: 2.0, stiffness: 30.0 },
    );
    doc.scenes.insert(scene_id, scene);

    let mut context = SimulationContext::build(doc, scene_id, 0, 1).expect("build");
    let schedule = context.schedule.clone();
    let mut state = context.initial().expect("initial");
    for _ in 0..60 {
        anim_sim::step_once(&mut state, &schedule, &mut context).expect("step");
    }
    assert!(
        !state.particles.is_empty(),
        "fixture produced no particles, so the checkpoint would be vacuous"
    );
    let clock = state.clock;
    let captured_tick = state.tick;
    let checkpoint = capture_checkpoint(&state).expect("capture");
    assert!(
        captured_tick.0 > 0 && checkpoint.tick.0 == captured_tick.0,
        "capture must record the stepped tick, got {:?} vs {:?}",
        checkpoint.tick,
        captured_tick
    );
    (checkpoint, clock)
}

/// The write side: a capture stamps BOTH current versions. If a future bump
/// forgets to stamp one, every guard below degrades silently — this pins it.
#[test]
fn capture_stamps_both_current_versions() {
    let (chk, _) = evolved();
    assert_eq!(chk.algorithm_version, SIM_ALGORITHM_VERSION);
    assert_eq!(chk.input_version, SIMULATION_INPUT_VERSION);
}

/// POSITIVE CONTROL: the guard must not become unconditional. A checkpoint
/// captured by this engine restores, and restores to the captured hash.
#[test]
fn current_version_checkpoint_restores() {
    let (chk, clock) = evolved();
    let restored =
        restore_checkpoint(&chk, clock).expect("a current-version checkpoint must restore");
    assert_eq!(restored.tick, chk.tick);
    assert_eq!(
        restored.canonical_hash().expect("hash"),
        chk.hash,
        "restore must reproduce the captured state exactly"
    );
}

/// The hash CANNOT see the envelope — measured, not assumed. This is why an
/// explicit version comparison is required rather than redundant, and it
/// proves the mutations below are not already caught by integrity.
#[test]
fn version_fields_are_invisible_to_the_checkpoint_hash() {
    let (chk, _) = evolved();
    verify_checkpoint(&chk).expect("baseline verify");

    let mut stale_algorithm = chk.clone();
    stale_algorithm.algorithm_version = SIM_ALGORITHM_VERSION.wrapping_sub(1);
    verify_checkpoint(&stale_algorithm)
        .expect("BUG CONFIRMED: a corrupted algorithm_version still verifies");

    let mut stale_input = chk.clone();
    stale_input.input_version = SIMULATION_INPUT_VERSION.wrapping_sub(1);
    verify_checkpoint(&stale_input)
        .expect("BUG CONFIRMED: a corrupted input_version still verifies");
}

/// The refusal must be TYPED and must name the axis: any other error variant
/// (or a bare `is_err()`) would let a blanket failure masquerade as version
/// detection, which is the same class of defect this file reports.
fn assert_refused_as(err: SimError, field: &str, found: u32, expected: u32) {
    match &err {
        SimError::CheckpointVersionMismatch { field: f, found: g, expected: e, tick } => {
            assert_eq!(*f, field, "refusal named the wrong axis: {err:?}");
            assert_eq!(*g, found, "refusal reported the wrong recorded version: {err:?}");
            assert_eq!(*e, expected, "refusal reported the wrong engine version: {err:?}");
            assert!(*tick > 0, "refusal should carry the stepped tick, got {tick}");
        }
        other => panic!(
            "expected SimError::CheckpointVersionMismatch for {field}, got {other:?}"
        ),
    }
}

/// RED AT HEAD: a capture from an OLDER sim algorithm restores as if it were
/// current, yielding state whose history used different step semantics.
#[test]
fn restore_refuses_a_checkpoint_from_an_older_algorithm() {
    let (mut chk, clock) = evolved();
    chk.algorithm_version = SIM_ALGORITHM_VERSION.wrapping_sub(1);
    let err = restore_checkpoint(&chk, clock).expect_err(
        "restore_checkpoint accepted a stale algorithm_version; the hash cannot \
         detect this (see version_fields_are_invisible_to_the_checkpoint_hash)",
    );
    assert_refused_as(
        err,
        "algorithm_version",
        SIM_ALGORITHM_VERSION - 1,
        SIM_ALGORITHM_VERSION,
    );
}

/// RED AT HEAD: the exact scenario the 1 → 2 input-version bump in 85fea7b
/// was performed to prevent — a v1-input capture under a v2 engine.
#[test]
fn restore_refuses_a_checkpoint_from_an_older_input_version() {
    let (mut chk, clock) = evolved();
    chk.input_version = SIMULATION_INPUT_VERSION.wrapping_sub(1);
    let err = restore_checkpoint(&chk, clock).expect_err(
        "restore_checkpoint accepted a v1-input capture: this is precisely the \
         masquerading 85fea7b bumped SIMULATION_INPUT_VERSION to prevent",
    );
    assert_refused_as(
        err,
        "input_version",
        SIMULATION_INPUT_VERSION - 1,
        SIMULATION_INPUT_VERSION,
    );
}

/// The two axes are independent: matching one must not excuse the other, and
/// a FUTURE version is refused too — guessing forward compatibility is the
/// same masquerading in the other direction.
#[test]
fn each_version_axis_is_checked_independently() {
    let (chk, clock) = evolved();

    let mut algorithm_only = chk.clone();
    algorithm_only.algorithm_version = SIM_ALGORITHM_VERSION.wrapping_sub(1);
    assert_refused_as(
        restore_checkpoint(&algorithm_only, clock).expect_err("algorithm axis unchecked"),
        "algorithm_version",
        SIM_ALGORITHM_VERSION - 1,
        SIM_ALGORITHM_VERSION,
    );

    let mut input_only = chk.clone();
    input_only.input_version = SIMULATION_INPUT_VERSION.wrapping_sub(1);
    assert_refused_as(
        restore_checkpoint(&input_only, clock).expect_err("input axis unchecked"),
        "input_version",
        SIMULATION_INPUT_VERSION - 1,
        SIMULATION_INPUT_VERSION,
    );

    let mut newer = chk.clone();
    newer.algorithm_version = SIM_ALGORITHM_VERSION + 1;
    assert_refused_as(
        restore_checkpoint(&newer, clock).expect_err("future version accepted"),
        "algorithm_version",
        SIM_ALGORITHM_VERSION + 1,
        SIM_ALGORITHM_VERSION,
    );
}
