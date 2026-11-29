//! Task 10 combat schema acceptance and refusal tests.

use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, SocketLocal, SocketSpec, WireJointLimit,
    WireSocketKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::combat::*;
use anim_project::{EventDefinition, EventKind, NodeData, ProjectDocument, SceneData};
use std::collections::BTreeMap;
use uuid::Uuid;

const OWNER: u128 = 0x9100;
const ROOT: u128 = 0x9101;
const PROP: u128 = 0x9102;
const PARTICIPANT: u128 = 0x9200;
const WEAPON: u128 = 0x9201;
const ANCHOR: u128 = 0x9202;
const HAND: u128 = 0x9203;
const GRIP: u128 = 0x9204;
const SEQUENCE: u128 = 0x9300;
const ACTION: u128 = 0x9301;
const CONTACT: u128 = 0x9302;

fn rat(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn node(name: &str, parent: Option<NodeId>) -> NodeData {
    NodeData { name: name.into(), parent, asset: None, properties: BTreeMap::new() }
}

fn combat_scene() -> SceneData {
    let mut scene = SceneData::new("combat");
    let owner = NodeId::from_u128(OWNER);
    let root = NodeId::from_u128(ROOT);
    let prop = NodeId::from_u128(PROP);
    scene.nodes.insert(owner, node("owner", None));
    scene.nodes.insert(root, node("root", Some(owner)));
    scene.nodes.insert(prop, node("prop", None));

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0x9400),
        root,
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
    binding.bones.insert(
        root,
        CharacterBone {
            parent: None,
            rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            length: 0.0,
            limit: WireJointLimit::Fixed,
            deform: false,
        },
    );
    binding.sockets.insert(
        Uuid::from_u128(HAND),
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
            kind: WireSocketKind::Hand { is_left: true },
        },
    );
    scene.characters.insert(owner, binding);
    scene.combat.participants.insert(
        Uuid::from_u128(PARTICIPANT),
        WireParticipant {
            id: Uuid::from_u128(PARTICIPANT),
            entity: owner,
            rig: Uuid::from_u128(0x9400),
            root_override: None,
        },
    );
    scene.combat.weapons.insert(
        Uuid::from_u128(WEAPON),
        WireWeapon {
            id: Uuid::from_u128(WEAPON),
            entity: prop,
            owner: Uuid::from_u128(PARTICIPANT),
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
            weapon: Uuid::from_u128(WEAPON),
            anchor: Uuid::from_u128(ANCHOR),
            hand: Uuid::from_u128(HAND),
            offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend: Rational::zero(),
        },
    );
    let action = WireActionRecord {
        id: Uuid::from_u128(ACTION),
        participant: Uuid::from_u128(PARTICIPANT),
        weapon: Uuid::from_u128(WEAPON),
        start: FramePos::zero(),
        duration: rat(1, 1),
        kind: WireWeaponAction::Ready,
    };
    let contact = WireContactMarker {
        id: Uuid::from_u128(CONTACT),
        at: FramePos::new(0, rat(1, 2)).unwrap(),
        attacker: WireAttackerPoint {
            weapon: Uuid::from_u128(WEAPON),
            bone: Uuid::from_u128(ROOT),
            position: [1.0, 0.0],
        },
        target: WireTargetPoint {
            participant: Uuid::from_u128(PARTICIPANT),
            bone: Uuid::from_u128(ROOT),
            position: [0.0, 0.0],
        },
        duration: rat(1, 2),
        reaction: None,
        effect_cue: None,
        audio_cue: None,
    };
    scene.combat.sequences.insert(
        Uuid::from_u128(SEQUENCE),
        WireCombatSequence {
            id: Uuid::from_u128(SEQUENCE),
            participants: vec![Uuid::from_u128(PARTICIPANT)],
            actions: [(Uuid::from_u128(ACTION), action)].into(),
            contacts: [(Uuid::from_u128(CONTACT), contact)].into(),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );
    scene.combat.weapon_tracks.insert(
        Uuid::from_u128(WEAPON),
        WireWeaponTrack {
            weapon: Uuid::from_u128(WEAPON),
            state: WireAttachState::Attached { grip: Uuid::from_u128(GRIP) },
            action: WireWeaponAction::Idle,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
        },
    );
    scene
}

fn assert_invalid(scene: &SceneData, expected: &str) {
    let error = scene.combat.validate(scene).expect_err(expected);
    assert!(error.to_string().contains(expected), "{error}");
}

#[test]
fn complete_combat_section_validates() {
    let scene = combat_scene();
    scene.combat.validate(&scene).expect("valid combat data");
}

#[test]
fn weapon_owner_and_tip_are_required() {
    let mut scene = combat_scene();
    scene.combat.weapons.get_mut(&Uuid::from_u128(WEAPON)).unwrap().owner =
        Uuid::from_u128(0xDEAD);
    assert_invalid(&scene, "owner");

    let scene = combat_scene();
    let mut value =
        serde_json::to_value(scene.combat.weapons.get(&Uuid::from_u128(WEAPON)).unwrap())
            .unwrap();
    value.as_object_mut().unwrap().remove("tip");
    assert!(serde_json::from_value::<WireWeapon>(value).is_err());
}

#[test]
fn grip_hand_and_second_anchor_resolve_against_the_owner_rig() {
    let mut scene = combat_scene();
    scene.combat.grips.get_mut(&Uuid::from_u128(GRIP)).unwrap().hand =
        Uuid::from_u128(0xDEAD);
    assert_invalid(&scene, "hand socket");

    let mut scene = combat_scene();
    let grip = scene.combat.grips.get_mut(&Uuid::from_u128(GRIP)).unwrap();
    grip.second_hand = Some(Uuid::from_u128(0xDEAD));
    grip.second_anchor = Some(Uuid::from_u128(ANCHOR));
    assert_invalid(&scene, "hand socket");
}

#[test]
fn action_arcs_trajectories_and_contacts_must_exist() {
    let mut scene = combat_scene();
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .actions
        .get_mut(&Uuid::from_u128(ACTION))
        .unwrap()
        .kind = WireWeaponAction::Swing { arc: Uuid::from_u128(0xDEAD) };
    assert_invalid(&scene, "arc");

    let mut scene = combat_scene();
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .actions
        .get_mut(&Uuid::from_u128(ACTION))
        .unwrap()
        .kind = WireWeaponAction::Throw { trajectory: Uuid::from_u128(0xDEAD) };
    assert_invalid(&scene, "trajectory");

    let mut scene = combat_scene();
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .actions
        .get_mut(&Uuid::from_u128(ACTION))
        .unwrap()
        .kind = WireWeaponAction::Clash { contact: Uuid::from_u128(0xDEAD) };
    assert_invalid(&scene, "contact");
}

#[test]
fn draw_and_sheathe_need_positive_authored_durations() {
    let mut scene = combat_scene();
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .actions
        .get_mut(&Uuid::from_u128(ACTION))
        .unwrap()
        .kind = WireWeaponAction::Draw { duration: Rational::zero() };
    assert_invalid(&scene, "duration");
}

#[test]
fn overlapping_and_invalid_transition_actions_are_refused() {
    let mut scene = combat_scene();
    let mut second = scene.combat.sequences[&Uuid::from_u128(SEQUENCE)].actions
        [&Uuid::from_u128(ACTION)]
        .clone();
    second.id = Uuid::from_u128(0x9303);
    second.start = FramePos::new(0, rat(1, 2)).unwrap();
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .actions
        .insert(second.id, second);
    assert_invalid(&scene, "overlap");

    let mut scene = combat_scene();
    let mut second = scene.combat.sequences[&Uuid::from_u128(SEQUENCE)].actions
        [&Uuid::from_u128(ACTION)]
        .clone();
    second.id = Uuid::from_u128(0x9303);
    second.start = FramePos::new(1, Rational::zero()).unwrap();
    second.kind = WireWeaponAction::Idle;
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .actions
        .insert(second.id, second);
    assert_invalid(&scene, "transition");
}

#[test]
fn contradictory_timing_offsets_and_cycles_are_refused() {
    let mut scene = combat_scene();
    let sequence = scene.combat.sequences.get_mut(&Uuid::from_u128(SEQUENCE)).unwrap();
    let source_id = Uuid::from_u128(0x9304);
    let target_id = Uuid::from_u128(0x9305);
    let mut source = sequence.actions[&Uuid::from_u128(ACTION)].clone();
    source.id = source_id;
    source.kind = WireWeaponAction::Idle;
    sequence.actions.insert(source_id, source);
    let mut target = sequence.actions[&Uuid::from_u128(ACTION)].clone();
    target.id = target_id;
    target.start = FramePos::new(5, Rational::zero()).unwrap();
    sequence.actions.insert(target_id, target);
    sequence.timing_links = vec![
        WireTimingLink {
            source: Uuid::from_u128(ACTION),
            target: target_id,
            offset: rat(1, 1),
        },
        WireTimingLink { source: source_id, target: target_id, offset: rat(2, 1) },
    ];
    assert_invalid(&scene, "contradictory");

    let mut scene = combat_scene();
    let sequence = scene.combat.sequences.get_mut(&Uuid::from_u128(SEQUENCE)).unwrap();
    let second_id = Uuid::from_u128(0x9306);
    let mut second = sequence.actions[&Uuid::from_u128(ACTION)].clone();
    second.id = second_id;
    second.start = FramePos::new(2, Rational::zero()).unwrap();
    sequence.actions.insert(second_id, second);
    sequence.timing_links = vec![
        WireTimingLink {
            source: Uuid::from_u128(ACTION),
            target: second_id,
            offset: Rational::zero(),
        },
        WireTimingLink {
            source: second_id,
            target: Uuid::from_u128(ACTION),
            offset: Rational::zero(),
        },
    ];
    assert_invalid(&scene, "cycle");
}

#[test]
fn attacker_bones_and_cue_definitions_must_resolve() {
    let mut scene = combat_scene();
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .contacts
        .get_mut(&Uuid::from_u128(CONTACT))
        .unwrap()
        .attacker
        .bone = Uuid::from_u128(0xDEAD);
    assert_invalid(&scene, "attacker bone");

    let mut scene = combat_scene();
    scene
        .combat
        .sequences
        .get_mut(&Uuid::from_u128(SEQUENCE))
        .unwrap()
        .contacts
        .get_mut(&Uuid::from_u128(CONTACT))
        .unwrap()
        .effect_cue = Some(Uuid::from_u128(0xDEAD));
    assert_invalid(&scene, "cue");

    let mut scene = combat_scene();
    scene.events.insert(
        anim_core::EventDefinitionId::from_u128(0xDEAD),
        EventDefinition {
            name: "impact".into(),
            kind: EventKind::Spawn,
            priority: 0,
            source: NodeId::from_u128(PROP),
            asset: None,
            times: Vec::new(),
            params: BTreeMap::new(),
        },
    );
    scene.combat.validate(&scene).expect("resolved cue");
}

#[test]
fn unsupported_empty_versions_are_not_silently_dropped() {
    let mut scene = combat_scene();
    scene.combat = CombatData { version: COMBAT_SCHEMA_VERSION + 1, ..CombatData::new() };
    assert!(!scene.combat.is_empty());
    let mut document = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    document.scenes.insert(SceneId::from_u128(1), scene);
    let error = anim_project::validate_document(&document).expect_err("version");
    assert!(error.to_string().contains("unsupported combat schema version"));
}

#[test]
fn arcs_trajectories_and_correction_limits_are_validated() {
    let mut scene = combat_scene();
    scene.combat.arcs.insert(
        Uuid::from_u128(0x9500),
        vec![
            WireArcKey { at: FramePos::from_f64(1.0), angle: 0.0 },
            WireArcKey { at: FramePos::zero(), angle: 1.0 },
        ],
    );
    assert_invalid(&scene, "arc");

    let mut scene = combat_scene();
    let sequence = scene.combat.sequences.get_mut(&Uuid::from_u128(SEQUENCE)).unwrap();
    sequence.auto_resolve = true;
    sequence.correction_limits =
        Some(WireCorrectionLimits { max_distance: 0.0, max_passes: 1 });
    assert_invalid(&scene, "correction limits");
}
