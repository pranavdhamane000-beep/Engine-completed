use std::collections::BTreeMap;

use anim_core::{FramePos, FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::property::{PROPERTY_CHARACTER_RIG, PROPERTY_TRANSLATION_X};
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, ContactSpan, SocketLocal, SocketSpec,
    WireSocketKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_sim::checkpoint::{
    capture_checkpoint, encode_state, restore_checkpoint, verify_checkpoint,
};
use anim_sim::stages::character::solve_frame;
use anim_sim::SimulationContext;
use uuid::Uuid;

const OWNER: u128 = 100;
const ROOT_A: u128 = 110;
const ROOT_B: u128 = 120;
const SCENE: u128 = 0x5CE0;
const RIG_A: u128 = 0xA100;
const RIG_B: u128 = 0xB200;
const SOCKET: u128 = 0x500;

fn node(_id: u128, name: &str, parent: Option<u128>) -> NodeData {
    NodeData {
        name: name.into(),
        parent: parent.map(NodeId::from_u128),
        asset: None,
        properties: BTreeMap::new(),
    }
}

fn binding(root: u128, rig: u128) -> CharacterBinding {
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
                length: 0.0,
                limit: anim_project::schema::character::WireJointLimit::Fixed,
                deform: false,
            },
        )]),
        sockets: BTreeMap::from([(
            Uuid::from_u128(SOCKET),
            SocketSpec {
                bone: root,
                local: SocketLocal {
                    x: 0.5,
                    y: 0.0,
                    rotation: 0.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    depth: 0.0,
                },
                kind: WireSocketKind::Foot { is_left: true },
            },
        )]),
        bindings: BTreeMap::new(),
        skins: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::from([(
            root,
            vec![ContactSpan {
                start: FramePos::zero(),
                end: FramePos::new(20, Rational::zero()).unwrap(),
                normal_x: 0.0,
                normal_y: -1.0,
                plane_distance: 0.0,
                pin: None,
            }],
        )]),
        pelvis_correction_limit_world: 0.0,
        mechanic: None,
        face: None,
    }
}

fn document() -> ProjectDocument {
    let rate = FrameRate::new(24, 1).unwrap();
    let mut doc = ProjectDocument::with_id(ProjectId::from_u128(0xC100), rate);
    let mut scene = SceneData::new("multi-rig");
    let mut owner = node(OWNER, "actor", None);
    owner.properties.insert(
        PROPERTY_TRANSLATION_X.into(),
        PropertyTrack {
            default: Some(PropertyValue::Float(0.0)),
            keys: vec![
                PropertyKey {
                    time: Rational::zero(),
                    value: PropertyValue::Float(0.0),
                    easing: Easing::Step,
                },
                PropertyKey {
                    time: Rational::new(10, 24).unwrap(),
                    value: PropertyValue::Float(10.0),
                    easing: Easing::Step,
                },
            ],
        },
    );
    owner.properties.insert(
        PROPERTY_CHARACTER_RIG.into(),
        PropertyTrack {
            default: Some(PropertyValue::Text(Uuid::from_u128(RIG_A).to_string())),
            keys: vec![PropertyKey {
                time: Rational::new(10, 24).unwrap(),
                value: PropertyValue::Text(Uuid::from_u128(RIG_B).to_string()),
                easing: Easing::Step,
            }],
        },
    );
    scene.nodes.insert(NodeId::from_u128(OWNER), owner);
    scene.nodes.insert(NodeId::from_u128(ROOT_A), node(ROOT_A, "front_root", Some(OWNER)));
    scene.nodes.insert(NodeId::from_u128(ROOT_B), node(ROOT_B, "side_root", Some(OWNER)));
    scene.characters.insert(NodeId::from_u128(OWNER), binding(ROOT_A, RIG_A));
    scene.character_variants.insert(
        NodeId::from_u128(OWNER),
        BTreeMap::from([(Uuid::from_u128(RIG_B), binding(ROOT_B, RIG_B))]),
    );
    doc.scenes.insert(SceneId::from_u128(SCENE), scene);
    doc
}

#[test]
fn only_the_selected_rig_is_solved_and_identified() {
    let doc = document();
    let context =
        SimulationContext::build(doc.clone(), SceneId::from_u128(SCENE), 0, 4).unwrap();
    let compiled = &context.compiled_characters;
    assert_eq!(compiled.len(), 1);
    assert_eq!(compiled[0].variants.len(), 1);
    let front =
        anim_scene::SceneEvaluator::evaluate_frame(&doc, SceneId::from_u128(SCENE), 0)
            .unwrap();
    let side =
        anim_scene::SceneEvaluator::evaluate_frame(&doc, SceneId::from_u128(SCENE), 10)
            .unwrap();
    let front_frame = solve_frame(&compiled[0], FramePos::zero(), &front).unwrap();
    let side_frame =
        solve_frame(&compiled[0], FramePos::new(10, Rational::zero()).unwrap(), &side)
            .unwrap();
    assert_eq!(front_frame.rig_id, Some(Uuid::from_u128(RIG_A)));
    assert_eq!(side_frame.rig_id, Some(Uuid::from_u128(RIG_B)));
    assert_eq!(front_frame.world_affines.len(), 1);
    assert_eq!(side_frame.world_affines.len(), 1);
    assert_eq!(front_frame.world_affines[0].0, ROOT_A);
    assert_eq!(side_frame.world_affines[0].0, ROOT_B);
}

#[test]
fn contacts_are_clipped_and_reacquired_at_each_active_rig_interval() {
    let doc = document();
    let mut context =
        SimulationContext::build(doc, SceneId::from_u128(SCENE), 0, 4).unwrap();
    let initial = context.initial().unwrap();
    assert_eq!(initial.character.as_ref().unwrap()[0].rig_id, Some(Uuid::from_u128(RIG_A)));
    let compiled = &context.compiled_characters[0];
    let default_contacts =
        &compiled.contacts[&anim_character::BoneId(NodeId::from_u128(ROOT_A))];
    let variant = &compiled.variants[&Uuid::from_u128(RIG_B)];
    let variant_contacts =
        &variant.contacts[&anim_character::BoneId(NodeId::from_u128(ROOT_B))];
    assert_eq!(default_contacts.len(), 1);
    assert_eq!(variant_contacts.len(), 1);
    assert_eq!(default_contacts[0].start, FramePos::zero());
    assert_eq!(default_contacts[0].end, FramePos::new(10, Rational::zero()).unwrap());
    assert_eq!(variant_contacts[0].start, FramePos::new(10, Rational::zero()).unwrap());
    assert_eq!(variant_contacts[0].end, FramePos::new(20, Rational::zero()).unwrap());
    assert!(default_contacts[0].pin.is_some());
    assert!(variant_contacts[0].pin.is_some());
    assert_ne!(default_contacts[0].pin, variant_contacts[0].pin);
}

#[test]
fn checkpoint_rig_identity_is_gated_and_round_trips() {
    let doc = document();
    let mut context =
        SimulationContext::build(doc, SceneId::from_u128(SCENE), 0, 4).unwrap();
    let mut state = context.initial().unwrap();
    let checkpoint = capture_checkpoint(&state).unwrap();
    verify_checkpoint(&checkpoint).unwrap();
    let restored = restore_checkpoint(&checkpoint, state.clock).unwrap();
    assert_eq!(restored.character, state.character);
    assert!(encode_state(&state).contains(&0xF4));

    state.character.as_mut().unwrap()[0].rig_id = None;
    assert!(!encode_state(&state).contains(&0xF4));
}
