//! Task 07 (blueprint): the character solve must be identical across cold
//! forward, warm-up, seek-from-zero, seek-to-checkpoint and seek-one-after.
//! Legacy no-rig payloads must keep their bytes (G4 oracles).

use anim_core::{FramePos, FrameRate, NodeId, SceneId};
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, IkChainSpec, IkTargetKey, WireJointLimit,
    WirePoleSource, WireSolverKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::{NodeData, ProjectDocument, PropertyTrack, PropertyValue, SceneData};
use anim_sim::checkpoint::{encode_state, verify_checkpoint};
use anim_sim::clock::SimTick;
use anim_sim::mode::SimulationMode;
use anim_sim::state::SimulationContext;
use anim_sim::step::{advance, step_once};
use std::collections::BTreeMap;
use uuid::Uuid;

const N: u32 = 4;
const SCENE: u128 = 0x7001;
const OWNER: u128 = 0x7100;
const ROOT: u128 = 0x7110;
const B1: u128 = 0x7120;
const B2: u128 = 0x7130;
const EFF: u128 = 0x7140;
const CHAIN: u128 = 0x7150;

fn pivot(id: u128, parent: Option<NodeId>) -> (NodeId, NodeData) {
    (
        NodeId::from_u128(id),
        NodeData {
            name: format!("n{id}"),
            parent,
            asset: None,
            properties: BTreeMap::new(),
        },
    )
}

fn test_document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.simulation.ticks_per_frame = N;
    doc.project_id = anim_core::ProjectId::from_u128(0x7000);
    let mut scene = SceneData::new("character_replay");
    for (id, p) in [
        pivot(OWNER, None),
        pivot(ROOT, Some(NodeId::from_u128(OWNER))),
        pivot(B1, Some(NodeId::from_u128(ROOT))),
        pivot(B2, Some(NodeId::from_u128(B1))),
        pivot(EFF, Some(NodeId::from_u128(B2))),
    ] {
        scene.nodes.insert(id, p);
    }

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0x7BEEF),
        root: NodeId::from_u128(ROOT),
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };
    let bone = |parent: Option<u128>, x, y, len| CharacterBone {
        parent: parent.map(NodeId::from_u128),
        rest: BoneRest { x, y, rotation: 0.0, depth: 0.0 },
        length: len,
        limit: WireJointLimit::Free,
        deform: true,
    };
    binding.bones.insert(NodeId::from_u128(ROOT), bone(None, 0.0, 0.0, 0.0));
    binding.bones.insert(NodeId::from_u128(B1), bone(Some(ROOT), 0.0, 0.0, 1.0));
    binding.bones.insert(NodeId::from_u128(B2), bone(Some(B1), 1.0, 0.0, 1.0));
    binding.bones.insert(NodeId::from_u128(EFF), bone(Some(B2), 1.0, 0.0, 0.5));
    let cid = Uuid::from_u128(CHAIN);
    binding.chains.insert(
        cid,
        IkChainSpec {
            bones: vec![NodeId::from_u128(B1), NodeId::from_u128(B2)],
            effector: NodeId::from_u128(EFF),
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );
    binding.targets.insert(
        cid,
        vec![
            IkTargetKey {
                at: FramePos::from_f64(0.0),
                x: 1.5,
                y: 0.5,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
            IkTargetKey {
                at: FramePos::from_f64(2.0),
                x: 0.5,
                y: 1.5,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
        ],
    );
    scene.characters.insert(NodeId::from_u128(OWNER), binding);
    doc.scenes.insert(SceneId::from_u128(SCENE), scene);
    doc
}

fn ctx() -> SimulationContext {
    SimulationContext::build(test_document(), SceneId::from_u128(SCENE), N as u64, 8)
        .unwrap()
}

#[test]
fn frame_zero_has_a_character_pose() {
    let mut c = ctx();
    let s = c.initial().unwrap();
    let frames = s.character.expect("character frames at tick 0");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].owner, NodeId::from_u128(OWNER));
    assert!(!frames[0].world_translations.is_empty());
}

#[test]
fn solved_character_depth_reconstructs_authored_layer_with_rest_offsets() {
    let mut doc = test_document();
    let scene = doc.scenes.get_mut(&SceneId::from_u128(SCENE)).unwrap();
    for (id, z) in [(OWNER, 1.0), (ROOT, 2.0), (B1, 3.0), (B2, 4.0), (EFF, 5.0)] {
        scene.nodes.get_mut(&NodeId::from_u128(id)).unwrap().properties.insert(
            anim_scene::hierarchy::PROPERTY_Z.into(),
            PropertyTrack::new(Some(PropertyValue::Float(z))),
        );
    }
    let binding = scene.characters.get_mut(&NodeId::from_u128(OWNER)).unwrap();
    for (id, depth) in [(ROOT, 0.25), (B1, 0.5), (B2, 0.75), (EFF, 1.0)] {
        binding.bones.get_mut(&NodeId::from_u128(id)).unwrap().rest.depth = depth;
    }
    let mut context =
        SimulationContext::build(doc, SceneId::from_u128(SCENE), N as u64, 8).unwrap();
    let state = context.initial().unwrap();
    let frame = &state.character.unwrap()[0];
    for (id, expected) in [(ROOT, 2.0), (B1, 3.0), (B2, 4.0), (EFF, 5.0)] {
        let affine = frame.world_affines.iter().find(|(bone, _)| *bone == id).unwrap().1;
        assert_eq!(affine[5], expected);
    }
}

#[test]
fn cold_forward_matches_warmup_at_tick_six() {
    let mut c1 = ctx();
    let mut s1 = c1.initial().unwrap();
    let mut c2 = ctx();
    let s2 = c2.initial().unwrap();

    // Cold forward: step to tick 6.
    let sched = c1.schedule.clone();
    for _ in 0..6 {
        step_once(&mut s1, &sched, &mut c1).unwrap();
    }
    // Warm-up: prepare_export to tick 6.
    let sched2 = c2.schedule.clone();
    let s2w =
        anim_sim::step::prepare_export(&s2, &sched2, &mut c2, Some(SimTick(6))).unwrap();
    assert_eq!(s1.tick, s2w.tick);
    assert_eq!(
        s1.character, s2w.character,
        "cold forward and warm-up must agree at tick 6"
    );
}

#[test]
fn seek_to_checkpoint_and_one_after_match_cold() {
    let mut c = ctx();
    let mut s = c.initial().unwrap();
    let sched = c.schedule.clone();
    // Advance with checkpoint capture to tick 8.
    advance(&mut s, &sched, &mut c, 8, None, SimulationMode::Replay).unwrap();

    // Seek to tick 6 (checkpoint may be at cadence 4) and one-after 7.
    let at6 = anim_sim::seek::seek(&mut c, SimTick(6), None).unwrap();
    let at7 = anim_sim::seek::seek(&mut c, SimTick(7), None).unwrap();

    // Cold states at 6 and 7.
    let mut c2 = ctx();
    let mut cold = c2.initial().unwrap();
    let sched2 = c2.schedule.clone();
    for _ in 0..6 {
        step_once(&mut cold, &sched2, &mut c2).unwrap();
    }
    let cold6 = cold.character.clone();
    step_once(&mut cold, &sched2, &mut c2).unwrap();
    let cold7 = cold.character.clone();

    assert_eq!(at6.character, cold6, "seek-to-checkpoint must match cold at tick 6");
    assert_eq!(at7.character, cold7, "seek-one-after must match cold at tick 7");
}

#[test]
fn checkpoint_character_block_round_trips_and_corruption_refused() {
    let mut c = ctx();
    let mut s = c.initial().unwrap();
    let sched = c.schedule.clone();
    for _ in 0..6 {
        step_once(&mut s, &sched, &mut c).unwrap();
    }
    let chk = anim_sim::checkpoint::capture_checkpoint(&s).unwrap();
    assert!(chk.character.is_some());
    verify_checkpoint(&chk).unwrap();
    let restored = anim_sim::checkpoint::restore_checkpoint(&chk, s.clock).unwrap();
    assert_eq!(restored.character, s.character);

    // Corrupt one local rotation: verification must refuse.
    let mut bad = chk.clone();
    if let Some(frames) = bad.character.as_mut() {
        if let Some(rot) = frames[0].local_rotations.first_mut() {
            rot.1 += 1.0;
        }
    }
    assert!(verify_checkpoint(&bad).is_err(), "rotation corruption must be detected");
}

#[test]
fn legacy_no_rig_payload_ends_after_gravity() {
    // A document without characters produces NO character block.
    let mut doc = test_document();
    let sid = SceneId::from_u128(SCENE);
    doc.scenes.get_mut(&sid).unwrap().characters.clear();
    let mut c = SimulationContext::build(doc, sid, N as u64, 8).unwrap();
    let s = c.initial().unwrap();
    let bytes = encode_state(&s);
    // No 0xF2 marker should appear after the gravity block.
    assert!(!bytes.contains(&0xF2), "no-rig payload must not contain the character marker");
}

#[test]
fn perturbed_target_changes_character_hash() {
    let mut c = ctx();
    let mut s = c.initial().unwrap();
    let sched = c.schedule.clone();
    for _ in 0..4 {
        step_once(&mut s, &sched, &mut c).unwrap();
    }
    let h1 = s.canonical_hash().unwrap();

    // Perturb the authored target key in the compiled runtime and solve again.
    let mut c2 = ctx();
    if let Some(ch) = c2.compiled_characters.first_mut() {
        for keys in ch.target_keys.values_mut() {
            if let Some(key) = keys.first_mut() {
                key.x += 0.5;
            }
        }
    }
    let mut s2 = c2.initial().unwrap();
    let sched2 = c2.schedule.clone();
    for _ in 0..4 {
        step_once(&mut s2, &sched2, &mut c2).unwrap();
    }
    let h2 = s2.canonical_hash().unwrap();
    assert_ne!(h1, h2, "perturbing a target must change the character hash");
}
