//! G4 cross-process gate (spec §14.12): spawn the `g4_probe` binary in
//! TWO fresh processes against the SAME saved document; their stdout
//! (state hashes through seek + checkpoint + restore paths) must be
//! byte-identical. Mirrors the g3_probe pattern (WP04).
//!
//! SINCE WP22 TIER 3 (ADR-0023) the fixture ALSO has a pinned expected
//! output. Two processes agreeing only proves determinism; 85fea7b is the
//! proof that is not enough — it records that the inverted event-tick formula
//! left "G4 green" because "wrong-but-identical is still deterministic". The
//! pin is what makes that class of defect fail this gate.

use std::process::Command;

/// Fixed identities for the same reason as the G3 fixture: `new_v4` makes a
/// pinned digest unreproducible from run to run.
const PROJECT: u128 = 0x4D_4001;
const SCENE: u128 = 1;
const NODE_A: u128 = 10;
const NODE_B: u128 = 11;
const SPRING_EDGE: u128 = 20;

/// Pinned `g4_probe` stdout for the fixture above (ADR-0023).
///
/// RE-PINNING RITUAL (ADR-0010): a change here means simulation evolution
/// changed. Re-verify on device, confirm the determinism matrix and G5
/// goldens still pass, then change this constant deliberately.
const EXPECTED_G4_OUTPUT: &str = concat!(
    "tick 0 hash 6b15c75807eddae33125b5475c6d6be14c6eb317e2c1670254ab751f8268936f\n",
    "tick 20000 hash 494c8cae33d58e2b28ddca40b1d1f5fe074232c503b9f31498e6876f687d8a7d\n",
    "tick 1 hash 9099e1e2786522d0ba53d4d5a653d51f49b0863d0b63e3d33673fee60034ef19\n",
    "tick 137 hash 65431ce1037e2093791caa7c147788ab1c5ae824335e9eb70857b7e1274e0a26\n",
    "tick 10001 hash 7708c49057b34568e019fefbd17357fc569e2606280873284a5fa6c0c1c1c17d\n",
    "tick 15977 hash ce9a828adf5575431c1d3c61e10ea2744da6f71eb54fbf7d8a5240ac20d46fb6\n",
    "tick 20000 hash 494c8cae33d58e2b28ddca40b1d1f5fe074232c503b9f31498e6876f687d8a7d\n",
);

fn fixture_document() -> (anim_project::ProjectDocument, anim_core::SceneId) {
    let mut doc = anim_project::ProjectDocument::with_id(
        anim_core::ProjectId::from_u128(PROJECT),
        anim_core::FrameRate::new(24, 1).unwrap(),
    );
    doc.simulation = anim_core::SimulationSettings {
        ticks_per_frame: 2,
        project_seed: [42u8; 32],
        gravity: [0.0, -9.0, 0.0],
        solver_iterations: 8,
    };
    let scene_id = anim_core::SceneId::from_u128(SCENE);
    let mut scene = anim_project::SceneData::new("g4_fixture");
    let a = anim_core::NodeId::from_u128(NODE_A);
    let b = anim_core::NodeId::from_u128(NODE_B);
    scene.nodes.insert(
        a,
        anim_project::NodeData {
            name: "e0".into(),
            parent: None,
            asset: None,
            properties: Default::default(),
        },
    );
    scene.nodes.insert(
        b,
        anim_project::NodeData {
            name: "e1".into(),
            parent: None,
            asset: None,
            properties: Default::default(),
        },
    );
    scene.emitters.insert(
        a,
        anim_core::EmitterSettings {
            spawn_rate: 40.0,
            initial_speed: 5.0,
            lifetime_ticks: 30,
            size: 0.4,
        },
    );
    scene.emitters.insert(
        b,
        anim_core::EmitterSettings {
            spawn_rate: 15.0,
            initial_speed: 7.0,
            lifetime_ticks: 24,
            size: 0.25,
        },
    );
    scene.springs.insert(
        anim_core::SpringEdgeId::from_u128(SPRING_EDGE),
        anim_core::SpringEdge { a, b, rest_length: 2.0, stiffness: 30.0 },
    );
    doc.scenes.insert(scene_id, scene);
    (doc, scene_id)
}

#[test]
fn two_fresh_processes_seeking_agree_byte_for_byte() {
    let (doc, scene_id) = fixture_document();
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("g4_fixture.json");
    anim_project::save_atomic(&doc, &path).expect("save document");

    let exe = env!("CARGO_BIN_EXE_g4_probe");
    let first = Command::new(exe)
        .arg(&path)
        .arg(scene_id.to_string())
        .output()
        .expect("spawn probe once");
    let second = Command::new(exe)
        .arg(&path)
        .arg(scene_id.to_string())
        .output()
        .expect("spawn probe twice");

    assert!(
        first.status.success(),
        "probe 1 failed: {:?}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(
        second.status.success(),
        "probe 2 failed: {:?}",
        String::from_utf8_lossy(&second.stderr)
    );

    let out1 = String::from_utf8(first.stdout.clone()).unwrap();
    let out2 = String::from_utf8(second.stdout.clone()).unwrap();

    assert_eq!(out1.lines().count(), 7, "plan prints 7 lines; got:\n{out1}");
    assert_eq!(out1, out2, "two fresh processes diverged");

    // THE PIN (WP22 Tier 3, ADR-0023): A/B equality proves the process is
    // deterministic. It cannot prove the state is the CERTIFIED state, which
    // is the whole lesson of 85fea7b — its inverted tick formula kept G4 green
    // precisely because every process agreed on the wrong numbers.
    assert_eq!(
        out1.trim_end(),
        EXPECTED_G4_OUTPUT.trim_end(),
        "G4 probe output moved for the pinned fixture: simulation semantics \
         changed. Observed, paste-ready into the concat! block (re-verify on \
         device and confirm the determinism matrix + G5 goldens pass BEFORE \
         re-pinning, per ADR-0010):\n{}",
        out1.trim_end()
            .lines()
            .map(|line| format!("    \"{line}\\n\","))
            .collect::<Vec<_>>()
            .join("\n")
    );

    // sanity: the prints reference the pinned targets, and tick 1 vs 0
    // differ (state actually evolves)
    let line_at =
        |tick: i64| out1.lines().find(|l| l.starts_with(&format!("tick {tick} "))).unwrap();
    assert_ne!(line_at(0), line_at(1), "tick 1 must evolve past tick 0");
}
