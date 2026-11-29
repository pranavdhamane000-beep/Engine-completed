use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::property::PROPERTY_CHARACTER_RIG;
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, SocketLocal, SocketSpec, WireJointLimit,
    WireSocketKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::combat::*;
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_sim::{
    advance, capture_checkpoint, restore_checkpoint, seek, SimState, SimTick,
    SimulationContext, SimulationMode,
};
use std::collections::BTreeMap;
use uuid::Uuid;

const SCENE: SceneId = SceneId(Uuid::from_u128(0xC100));
const OWNER: NodeId = NodeId(Uuid::from_u128(100));
const ROOT_A: NodeId = NodeId(Uuid::from_u128(110));
const ROOT_B: NodeId = NodeId(Uuid::from_u128(120));
const PROP: NodeId = NodeId(Uuid::from_u128(130));
const PARTICIPANT: Uuid = Uuid::from_u128(300);
const WEAPON: Uuid = Uuid::from_u128(301);
const ANCHOR: Uuid = Uuid::from_u128(302);
const GRIP: Uuid = Uuid::from_u128(303);
const SEQUENCE: Uuid = Uuid::from_u128(304);
const ACTION: Uuid = Uuid::from_u128(305);
const CONTACT: Uuid = Uuid::from_u128(306);
const LOGICAL_HAND: Uuid = Uuid::from_u128(200);
const HAND_A: Uuid = Uuid::from_u128(211);
const HAND_B: Uuid = Uuid::from_u128(221);
const LOGICAL_BONE: Uuid = Uuid::from_u128(201);
const RIG_A: Uuid = Uuid::from_u128(0xA100);
const RIG_B: Uuid = Uuid::from_u128(0xB200);

fn t(frames: i128) -> Rational {
    Rational::new(frames, 24).unwrap()
}

fn frame(value: i64) -> FramePos {
    FramePos::new(value, Rational::zero()).unwrap()
}

fn node(parent: Option<NodeId>, x: f64, y: f64) -> NodeData {
    NodeData {
        name: "fixture".into(),
        parent,
        asset: None,
        properties: [
            ("translation_x".into(), PropertyTrack::new(Some(PropertyValue::Float(x)))),
            ("translation_y".into(), PropertyTrack::new(Some(PropertyValue::Float(y)))),
        ]
        .into(),
    }
}

fn binding(root: NodeId, hand: Uuid, rig: Uuid, y: f64) -> CharacterBinding {
    CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: rig,
        root,
        bones: BTreeMap::from([(
            root,
            CharacterBone {
                parent: None,
                rest: BoneRest { x: 0.0, y, rotation: 0.0, depth: 0.0 },
                length: 1.0,
                limit: WireJointLimit::Free,
                deform: true,
            },
        )]),
        sockets: BTreeMap::from([(
            hand,
            SocketSpec {
                bone: root,
                local: SocketLocal {
                    x: 0.0,
                    y: 1.0,
                    rotation: 0.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    depth: 0.0,
                },
                kind: WireSocketKind::Hand { is_left: false },
            },
        )]),
        bindings: BTreeMap::new(),
        skins: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        mechanic: None,
        face: None,
    }
}

fn mapping(rig: Uuid, hand: Uuid, bone: NodeId) -> CombatRigBindingV1 {
    CombatRigBindingV1 {
        version: COMBAT_RIG_BINDING_VERSION,
        rig_id: rig,
        hand_sockets: BTreeMap::from([(LOGICAL_HAND, hand)]),
        bones: BTreeMap::from([(LOGICAL_BONE, bone)]),
    }
}

fn document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.simulation.ticks_per_frame = 4;
    let mut scene = SceneData::new("multi-rig combat");
    scene.nodes.insert(OWNER, node(None, 10.0, 0.0));
    scene.nodes.insert(ROOT_A, node(Some(OWNER), 0.0, 0.0));
    scene.nodes.insert(ROOT_B, node(Some(OWNER), 0.0, 2.0));
    scene.nodes.insert(PROP, node(None, 30.0, 8.0));
    scene.nodes.get_mut(&OWNER).unwrap().properties.insert(
        PROPERTY_CHARACTER_RIG.into(),
        PropertyTrack {
            default: Some(PropertyValue::Text(RIG_A.to_string())),
            keys: vec![PropertyKey {
                time: t(1),
                value: PropertyValue::Text(RIG_B.to_string()),
                easing: Easing::Step,
            }],
        },
    );
    scene.characters.insert(OWNER, binding(ROOT_A, HAND_A, RIG_A, 0.0));
    scene
        .character_variants
        .insert(OWNER, BTreeMap::from([(RIG_B, binding(ROOT_B, HAND_B, RIG_B, 0.0))]));
    scene.combat.participants.insert(
        PARTICIPANT,
        WireParticipant { id: PARTICIPANT, entity: OWNER, rig: RIG_A, root_override: None },
    );
    let collision = WireCapsule2 { point1: [0.0, 0.0], point2: [1.0, 0.0], radius: 0.5 };
    scene.combat.weapons.insert(
        WEAPON,
        WireWeapon {
            id: WEAPON,
            entity: PROP,
            owner: PARTICIPANT,
            anchors: vec![WireWeaponAnchor {
                socket: ANCHOR,
                offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            }],
            collision: vec![collision],
            trail: WireTrailSpec::default(),
            tip: [1.0, 0.0],
        },
    );
    scene.combat.grips.insert(
        GRIP,
        WireGripDefinition {
            id: GRIP,
            weapon: WEAPON,
            anchor: ANCHOR,
            hand: LOGICAL_HAND,
            offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend: Rational::zero(),
        },
    );
    scene
        .combat
        .body_capsules
        .insert(ROOT_B, vec![WireCapsule2 { radius: 1.0, ..collision }]);
    scene.combat.sequences.insert(
        SEQUENCE,
        WireCombatSequence {
            id: SEQUENCE,
            participants: vec![PARTICIPANT],
            actions: BTreeMap::from([(
                ACTION,
                WireActionRecord {
                    id: ACTION,
                    participant: PARTICIPANT,
                    weapon: WEAPON,
                    start: frame(0),
                    duration: Rational::new(4, 1).unwrap(),
                    kind: WireWeaponAction::Ready,
                },
            )]),
            contacts: BTreeMap::from([(
                CONTACT,
                WireContactMarker {
                    id: CONTACT,
                    at: frame(1),
                    duration: Rational::new(1, 1).unwrap(),
                    attacker: WireAttackerPoint {
                        weapon: WEAPON,
                        bone: LOGICAL_BONE,
                        position: [0.0, 0.0],
                    },
                    target: WireTargetPoint {
                        participant: PARTICIPANT,
                        bone: LOGICAL_BONE,
                        position: [0.0, 0.0],
                    },
                    reaction: Some(WireReactionEvent {
                        target: LOGICAL_BONE,
                        kind: WireReactionKind::Hit,
                        intensity: 0.5,
                        frame: frame(1),
                        motion: Some(WireReactionMotion::BoneAngles {
                            offsets: BTreeMap::from([(LOGICAL_BONE, 0.5)]),
                        }),
                        recovery: Some(t(2)),
                    }),
                    effect_cue: None,
                    audio_cue: None,
                },
            )]),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );
    scene.combat.weapon_tracks.insert(
        WEAPON,
        WireWeaponTrack {
            weapon: WEAPON,
            state: WireAttachState::Attached { grip: GRIP },
            action: WireWeaponAction::Idle,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
        },
    );
    scene.combat.rig_bindings.insert(
        PARTICIPANT,
        BTreeMap::from([
            (RIG_A, mapping(RIG_A, HAND_A, ROOT_A)),
            (RIG_B, mapping(RIG_B, HAND_B, ROOT_B)),
        ]),
    );
    doc.scenes.insert(SCENE, scene);
    doc
}

fn context(doc: ProjectDocument) -> SimulationContext {
    SimulationContext::build(doc, SCENE, 4, 32).unwrap()
}

fn run(ctx: &mut SimulationContext, tick: i64) -> SimState {
    let schedule = ctx.schedule.clone();
    let mut state = ctx.initial().unwrap();
    advance(
        &mut state,
        &schedule,
        ctx,
        tick as u64,
        Some(SimTick(tick)),
        SimulationMode::Replay,
    )
    .unwrap();
    state
}

fn bone(state: &SimState, id: NodeId) -> [f64; 6] {
    state
        .character
        .as_ref()
        .unwrap()
        .iter()
        .find(|frame| frame.owner == OWNER)
        .unwrap()
        .world_affines
        .iter()
        .find(|(bone, _)| *bone == id.0.as_u128())
        .unwrap()
        .1
}

fn close(value: f64, expected: f64) {
    assert!((value - expected).abs() < 1e-9, "{value} != {expected}");
}

#[test]
fn active_rig_maps_grip_reaction_and_contact_without_resetting_timeline() {
    let doc = document();
    anim_project::validate_document(&doc).unwrap();
    let mut ctx = context(doc.clone());
    let before = run(&mut ctx, 3);
    let before_combat = before.combat.as_ref().unwrap();
    assert_eq!(before_combat.actions, [ACTION]);
    close(before_combat.props[0].affine[4], 1.0);
    close(bone(&before, ROOT_A)[0], 0.0);

    let after = run(&mut ctx, 4);
    let after_combat = after.combat.as_ref().unwrap();
    assert_eq!(after_combat.actions, [ACTION]);
    assert_eq!(after_combat.contacts, [CONTACT]);
    assert_eq!(after_combat.reactions[0].participant, PARTICIPANT);
    assert!(
        (after_combat.props[0].affine[4] - 3.0).abs() < 0.1,
        "variant grip must follow the raised hand: {}",
        after_combat.props[0].affine[4]
    );
    close(bone(&after, ROOT_B)[0], 0.25);
    assert!(!after_combat.penetrations.is_empty());
    assert_eq!(
        after
            .character
            .as_ref()
            .unwrap()
            .iter()
            .find(|frame| frame.owner == OWNER)
            .unwrap()
            .rig_id,
        Some(RIG_B)
    );

    let mut replay_context = context(doc.clone());
    let hit = seek(&mut replay_context, SimTick(3), None).unwrap();
    let replay = seek(&mut replay_context, SimTick(4), None).unwrap();
    assert_eq!(after, replay);
    let mut checkpoint = capture_checkpoint(&hit).unwrap();
    assert_eq!(restore_checkpoint(&checkpoint, hit.clock).unwrap(), hit);
    checkpoint.combat.as_mut().unwrap().props[0].affine[4] += 1.0;
    assert!(restore_checkpoint(&checkpoint, hit.clock).is_err());

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("combat.anim.json");
    anim_project::save_atomic(&doc, &path).unwrap();
    let reopened = anim_project::load_document(&path).unwrap();
    assert_eq!(reopened.scenes[&SCENE].combat, doc.scenes[&SCENE].combat);
    assert_eq!(run(&mut context(reopened), 4), after);
}

#[test]
fn nonparticipant_characters_do_not_require_combat_mappings() {
    let mut doc = document();
    let owner = NodeId(Uuid::from_u128(0xD100));
    let root = NodeId(Uuid::from_u128(0xD110));
    let scene = doc.scenes.get_mut(&SCENE).unwrap();
    scene.nodes.insert(owner, node(None, 40.0, 0.0));
    scene.nodes.insert(root, node(Some(owner), 0.0, 0.0));
    scene.characters.insert(
        owner,
        binding(root, Uuid::from_u128(0xD120), Uuid::from_u128(0xD130), 0.0),
    );
    anim_project::validate_document(&doc).unwrap();

    let mut ctx = context(doc.clone());
    let state = run(&mut ctx, 3);
    let characters = state.character.as_ref().unwrap();
    assert_eq!(characters.len(), 2);
    assert!(characters.iter().any(|frame| frame.owner == owner));
    assert_eq!(state, seek(&mut context(doc), SimTick(3), None).unwrap());
}

#[test]
fn logical_hand_ids_are_scoped_to_their_participant() {
    let mut doc = document();
    let owner = NodeId(Uuid::from_u128(0xD200));
    let root = NodeId(Uuid::from_u128(0xD210));
    let prop = NodeId(Uuid::from_u128(0xD220));
    let participant = Uuid::from_u128(0xD300);
    let weapon = Uuid::from_u128(0xD301);
    let grip = Uuid::from_u128(0xD302);
    let action = Uuid::from_u128(0xD303);
    let rig = Uuid::from_u128(0xD304);
    {
        let scene = doc.scenes.get_mut(&SCENE).unwrap();
        scene.nodes.insert(owner, node(None, 40.0, 0.0));
        scene.nodes.insert(root, node(Some(owner), 0.0, 5.0));
        scene.nodes.insert(prop, node(None, 50.0, 9.0));
        scene.characters.insert(owner, binding(root, LOGICAL_HAND, rig, 0.0));
        scene.combat.participants.insert(
            participant,
            WireParticipant { id: participant, entity: owner, rig, root_override: None },
        );
        scene.combat.weapons.insert(
            weapon,
            WireWeapon {
                id: weapon,
                entity: prop,
                owner: participant,
                anchors: vec![WireWeaponAnchor {
                    socket: LOGICAL_HAND,
                    offset: WireLocalTransform {
                        x: 0.0,
                        y: 0.0,
                        rotation: 0.0,
                        depth: 0.0,
                    },
                }],
                collision: Vec::new(),
                trail: WireTrailSpec::default(),
                tip: [1.0, 0.0],
            },
        );
        scene.combat.grips.insert(
            grip,
            WireGripDefinition {
                id: grip,
                weapon,
                anchor: LOGICAL_HAND,
                hand: LOGICAL_HAND,
                offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                hand_pose: None,
                second_hand: None,
                second_anchor: None,
                blend: Rational::zero(),
            },
        );
        let sequence = scene.combat.sequences.get_mut(&SEQUENCE).unwrap();
        sequence.participants.push(participant);
        sequence.actions.insert(
            action,
            WireActionRecord {
                id: action,
                participant,
                weapon,
                start: frame(0),
                duration: Rational::new(4, 1).unwrap(),
                kind: WireWeaponAction::Ready,
            },
        );
        scene.combat.weapon_tracks.insert(
            weapon,
            WireWeaponTrack {
                weapon,
                state: WireAttachState::Attached { grip },
                action: WireWeaponAction::Idle,
                override_pose: None,
                blend_start: None,
                blend_trajectory: None,
            },
        );
    }
    anim_project::validate_document(&doc).unwrap();

    let state = run(&mut context(doc), 3);
    let props = &state.combat.as_ref().unwrap().props;
    assert_eq!(props.len(), 2);
    let first = props.iter().find(|prop| prop.weapon == WEAPON).unwrap();
    let second = props.iter().find(|prop| prop.weapon == weapon).unwrap();
    assert!(first.attached);
    assert!(second.attached);
    close(first.affine[4], 1.0);
    close(second.affine[4], 6.0);
}
