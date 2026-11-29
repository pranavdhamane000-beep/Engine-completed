use anim_core::{FramePos, NodeId, Rational};
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, SocketLocal, SocketSpec, WireJointLimit,
    WireSocketKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::combat::*;
use anim_project::{NodeData, SceneData};
use std::collections::BTreeMap;
use uuid::Uuid;

const OWNER: u128 = 100;
const ROOT_A: u128 = 110;
const ROOT_B: u128 = 120;
const PROP: u128 = 130;
const PARTICIPANT: u128 = 300;
const WEAPON: u128 = 301;
const ANCHOR: u128 = 302;
const GRIP: u128 = 303;
const SEQUENCE: u128 = 304;
const ACTION: u128 = 305;
const CONTACT: u128 = 306;
const LOGICAL_HAND: u128 = 200;
const HAND_A: u128 = 211;
const HAND_B: u128 = 221;
const LOGICAL_BONE: u128 = 201;

fn node(parent: Option<NodeId>) -> NodeData {
    NodeData { name: "fixture".into(), parent, asset: None, properties: BTreeMap::new() }
}

fn binding(root: u128, hand: u128, rig: u128) -> CharacterBinding {
    let root = NodeId::from_u128(root);
    CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(rig),
        root,
        bones: BTreeMap::from([(
            root,
            CharacterBone {
                parent: None,
                rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                length: 1.0,
                limit: WireJointLimit::Free,
                deform: true,
            },
        )]),
        sockets: BTreeMap::from([(
            Uuid::from_u128(hand),
            SocketSpec {
                bone: root,
                local: SocketLocal {
                    x: 0.0,
                    y: 0.0,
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

fn mapping(rig: u128, hand: u128, bone: u128) -> CombatRigBindingV1 {
    CombatRigBindingV1 {
        version: COMBAT_RIG_BINDING_VERSION,
        rig_id: Uuid::from_u128(rig),
        hand_sockets: BTreeMap::from([(
            Uuid::from_u128(LOGICAL_HAND),
            Uuid::from_u128(hand),
        )]),
        bones: BTreeMap::from([(Uuid::from_u128(LOGICAL_BONE), NodeId::from_u128(bone))]),
    }
}

fn configured_scene() -> SceneData {
    let mut scene = SceneData::new("multi-rig combat");
    let owner = NodeId::from_u128(OWNER);
    scene.nodes.insert(owner, node(None));
    scene.nodes.insert(NodeId::from_u128(ROOT_A), node(Some(owner)));
    scene.nodes.insert(NodeId::from_u128(ROOT_B), node(Some(owner)));
    scene.nodes.insert(NodeId::from_u128(PROP), node(None));
    let rig_a = Uuid::from_u128(0xA100);
    let rig_b = Uuid::from_u128(0xB200);
    scene.characters.insert(owner, binding(ROOT_A, HAND_A, 0xA100));
    scene
        .character_variants
        .insert(owner, BTreeMap::from([(rig_b, binding(ROOT_B, HAND_B, 0xB200))]));
    let participant = Uuid::from_u128(PARTICIPANT);
    let weapon = Uuid::from_u128(WEAPON);
    scene.combat.participants.insert(
        participant,
        WireParticipant { id: participant, entity: owner, rig: rig_a, root_override: None },
    );
    scene.combat.weapons.insert(
        weapon,
        WireWeapon {
            id: weapon,
            entity: NodeId::from_u128(PROP),
            owner: participant,
            anchors: vec![WireWeaponAnchor {
                socket: Uuid::from_u128(ANCHOR),
                offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            }],
            collision: Vec::new(),
            trail: WireTrailSpec::default(),
            tip: [1.0, 0.0],
        },
    );
    scene.combat.grips.insert(
        Uuid::from_u128(GRIP),
        WireGripDefinition {
            id: Uuid::from_u128(GRIP),
            weapon,
            anchor: Uuid::from_u128(ANCHOR),
            hand: Uuid::from_u128(LOGICAL_HAND),
            offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend: Rational::zero(),
        },
    );
    let action = WireActionRecord {
        id: Uuid::from_u128(ACTION),
        participant,
        weapon,
        start: FramePos::zero(),
        duration: Rational::new(4, 1).unwrap(),
        kind: WireWeaponAction::Ready,
    };
    let contact = WireContactMarker {
        id: Uuid::from_u128(CONTACT),
        at: FramePos::new(1, Rational::zero()).unwrap(),
        attacker: WireAttackerPoint {
            weapon,
            bone: Uuid::from_u128(LOGICAL_BONE),
            position: [1.0, 0.0],
        },
        target: WireTargetPoint {
            participant,
            bone: Uuid::from_u128(LOGICAL_BONE),
            position: [0.0, 0.0],
        },
        duration: Rational::new(1, 1).unwrap(),
        reaction: Some(WireReactionEvent {
            target: Uuid::from_u128(LOGICAL_BONE),
            kind: WireReactionKind::Hit,
            intensity: 0.5,
            frame: FramePos::new(1, Rational::zero()).unwrap(),
            motion: Some(WireReactionMotion::BoneAngles {
                offsets: BTreeMap::from([(Uuid::from_u128(LOGICAL_BONE), 0.25)]),
            }),
            recovery: Some(Rational::new(1, 24).unwrap()),
        }),
        effect_cue: None,
        audio_cue: None,
    };
    scene.combat.sequences.insert(
        Uuid::from_u128(SEQUENCE),
        WireCombatSequence {
            id: Uuid::from_u128(SEQUENCE),
            participants: vec![participant],
            actions: BTreeMap::from([(Uuid::from_u128(ACTION), action)]),
            contacts: BTreeMap::from([(Uuid::from_u128(CONTACT), contact)]),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );
    scene.combat.weapon_tracks.insert(
        weapon,
        WireWeaponTrack {
            weapon,
            state: WireAttachState::Attached { grip: Uuid::from_u128(GRIP) },
            action: WireWeaponAction::Idle,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
        },
    );
    scene.combat.rig_bindings.insert(
        participant,
        BTreeMap::from([
            (rig_a, mapping(0xA100, HAND_A, ROOT_A)),
            (rig_b, mapping(0xB200, HAND_B, ROOT_B)),
        ]),
    );
    scene
}

#[test]
fn complete_multi_rig_combat_mapping_validates_and_round_trips() {
    let scene = configured_scene();
    scene.combat.validate(&scene).expect("valid multi-rig combat");
    let json = serde_json::to_string(&scene).unwrap();
    assert!(json.contains("rig_bindings"));
    let restored: SceneData = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.combat, scene.combat);
}

#[test]
fn every_rig_and_logical_combat_socket_or_bone_is_required() {
    let mut missing_rig = configured_scene();
    missing_rig
        .combat
        .rig_bindings
        .get_mut(&Uuid::from_u128(PARTICIPANT))
        .unwrap()
        .remove(&Uuid::from_u128(0xB200));
    assert!(missing_rig
        .combat
        .validate(&missing_rig)
        .unwrap_err()
        .to_string()
        .contains("every rig"));

    let mut missing_hand = configured_scene();
    missing_hand
        .combat
        .rig_bindings
        .get_mut(&Uuid::from_u128(PARTICIPANT))
        .unwrap()
        .get_mut(&Uuid::from_u128(0xB200))
        .unwrap()
        .hand_sockets
        .clear();
    assert!(missing_hand
        .combat
        .validate(&missing_hand)
        .unwrap_err()
        .to_string()
        .contains("grip hand"));

    let mut missing_bone = configured_scene();
    missing_bone
        .combat
        .rig_bindings
        .get_mut(&Uuid::from_u128(PARTICIPANT))
        .unwrap()
        .get_mut(&Uuid::from_u128(0xB200))
        .unwrap()
        .bones
        .clear();
    assert!(missing_bone.combat.validate(&missing_bone).is_err());
}

#[test]
fn mappings_must_resolve_to_the_selected_rig_without_ambiguous_targets() {
    let mut wrong_socket = configured_scene();
    wrong_socket
        .combat
        .rig_bindings
        .get_mut(&Uuid::from_u128(PARTICIPANT))
        .unwrap()
        .get_mut(&Uuid::from_u128(0xB200))
        .unwrap()
        .hand_sockets
        .insert(Uuid::from_u128(LOGICAL_HAND), Uuid::from_u128(HAND_A));
    assert!(wrong_socket.combat.validate(&wrong_socket).is_err());

    let mut wrong_bone = configured_scene();
    wrong_bone
        .combat
        .rig_bindings
        .get_mut(&Uuid::from_u128(PARTICIPANT))
        .unwrap()
        .get_mut(&Uuid::from_u128(0xB200))
        .unwrap()
        .bones
        .insert(Uuid::from_u128(LOGICAL_BONE), NodeId::from_u128(ROOT_A));
    assert!(wrong_bone.combat.validate(&wrong_bone).is_err());
}

#[test]
fn single_rig_combat_omits_mappings_and_rejects_unnecessary_ones() {
    let mut scene = configured_scene();
    scene.character_variants.clear();
    scene.combat.rig_bindings.clear();
    scene.combat.grips.get_mut(&Uuid::from_u128(GRIP)).unwrap().hand =
        Uuid::from_u128(HAND_A);
    let contact = scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .contacts
        .get_mut(&Uuid::from_u128(CONTACT))
        .unwrap();
    contact.attacker.bone = Uuid::from_u128(ROOT_A);
    contact.target.bone = Uuid::from_u128(ROOT_A);
    let reaction = contact.reaction.as_mut().unwrap();
    reaction.target = Uuid::from_u128(ROOT_A);
    if let Some(WireReactionMotion::BoneAngles { offsets }) = &mut reaction.motion {
        offsets.clear();
        offsets.insert(Uuid::from_u128(ROOT_A), 0.25);
    }
    scene.combat.validate(&scene).expect("legacy single-rig combat");
    let json = serde_json::to_string(&scene).unwrap();
    assert!(!json.contains("rig_bindings"));

    scene.combat.rig_bindings.insert(
        Uuid::from_u128(PARTICIPANT),
        BTreeMap::from([(Uuid::from_u128(0xA100), mapping(0xA100, HAND_A, ROOT_A))]),
    );
    assert!(scene
        .combat
        .validate(&scene)
        .unwrap_err()
        .to_string()
        .contains("no rig variants"));
}
