//! Task 10 combat command dispatch, validation and inverse tests.

use anim_commands::{registry, Command, CommandEnvelope, CommandProcessor};
use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, SocketLocal, SocketSpec, WireJointLimit,
    WireSocketKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::combat::*;
use anim_project::{EventDefinition, EventKind, NodeData, ProjectDocument, SceneData};
use std::collections::BTreeMap;
use uuid::Uuid;

const SCENE: u128 = 0xA100;
const OWNER: u128 = 0xA101;
const ROOT: u128 = 0xA102;
const PROP: u128 = 0xA103;
const PARTICIPANT: u128 = 0xA200;
const WEAPON: u128 = 0xA201;
const ANCHOR: u128 = 0xA202;
const HAND: u128 = 0xA203;
const GRIP: u128 = 0xA204;
const SEQUENCE: u128 = 0xA300;
const ACTION: u128 = 0xA301;
const CONTACT: u128 = 0xA302;

fn rat(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn node(name: &str, parent: Option<NodeId>) -> NodeData {
    NodeData { name: name.into(), parent, asset: None, properties: BTreeMap::new() }
}

fn combat_document() -> ProjectDocument {
    let mut document = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    let mut scene = SceneData::new("combat");
    let owner = NodeId::from_u128(OWNER);
    let root = NodeId::from_u128(ROOT);
    let prop = NodeId::from_u128(PROP);
    scene.nodes.insert(owner, node("owner", None));
    scene.nodes.insert(root, node("root", Some(owner)));
    scene.nodes.insert(prop, node("prop", None));
    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xA400),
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
            rig: Uuid::from_u128(0xA400),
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
    document.scenes.insert(SceneId::from_u128(SCENE), scene);
    document
}

fn apply(processor: &mut CommandProcessor, command: Command) {
    processor
        .apply(CommandEnvelope::new(&processor.document().clone(), "test", vec![command]))
        .expect("command applies");
}

fn roundtrip(document: ProjectDocument, command: Command) {
    let mut processor = CommandProcessor::new(document);
    let before = processor.document().scenes.clone();
    apply(&mut processor, command);
    let after = processor.document().scenes.clone();
    assert_ne!(before, after);
    processor.undo().expect("undo");
    assert_eq!(processor.document().scenes, before);
    processor.redo().expect("redo");
    assert_eq!(processor.document().scenes, after);
}

#[test]
fn all_eleven_combat_registry_tags_dispatch() {
    let document = combat_document();
    let scene = &document.scenes[&SceneId::from_u128(SCENE)];
    let data = scene.combat.clone();
    let sequence = data.sequences[&Uuid::from_u128(SEQUENCE)].clone();
    let weapon = data.weapons[&Uuid::from_u128(WEAPON)].clone();
    let grip = data.grips[&Uuid::from_u128(GRIP)].clone();
    let track = data.weapon_tracks[&Uuid::from_u128(WEAPON)].clone();
    let proposal = WireRootCorrectionProposal {
        contact: Uuid::from_u128(CONTACT),
        delta: [0.1, 0.0],
        window: rat(1, 1),
        accepted: false,
    };
    let payloads = [
        (
            "set_combat_data",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "data": data}),
        ),
        (
            "set_combat_sequence",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "sequence_id": Uuid::from_u128(SEQUENCE), "sequence": sequence}),
        ),
        (
            "remove_combat_sequence",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "sequence_id": Uuid::from_u128(SEQUENCE)}),
        ),
        (
            "upsert_weapon",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "weapon": weapon}),
        ),
        (
            "remove_weapon",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "weapon_id": Uuid::from_u128(WEAPON)}),
        ),
        (
            "upsert_grip",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "grip": grip}),
        ),
        (
            "remove_grip",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "grip_id": Uuid::from_u128(GRIP)}),
        ),
        (
            "upsert_weapon_track",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "track": track}),
        ),
        (
            "remove_weapon_track",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "weapon_id": Uuid::from_u128(WEAPON)}),
        ),
        (
            "upsert_correction_proposal",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "proposal": proposal}),
        ),
        (
            "remove_correction_proposal",
            serde_json::json!({"scene_id": SceneId::from_u128(SCENE), "proposal_id": Uuid::from_u128(CONTACT)}),
        ),
    ];
    for (tag, payload) in payloads {
        let mut payload = payload;
        payload["type"] = serde_json::json!(tag);
        let command = registry::command_from_value(&payload).expect(tag);
        assert_eq!(command.type_name(), tag);
    }
}

#[test]
fn invalid_combat_edits_leave_the_document_unchanged() {
    let document = combat_document();
    let mut processor = CommandProcessor::new(document.clone());
    let mut invalid = document.scenes[&SceneId::from_u128(SCENE)].combat.clone();
    invalid.version = COMBAT_SCHEMA_VERSION + 1;
    let command =
        Command::SetCombatData { scene_id: SceneId::from_u128(SCENE), data: invalid };
    assert!(processor
        .apply(CommandEnvelope::new(&document, "test", vec![command]))
        .is_err());
    assert_eq!(processor.document().scenes, document.scenes);

    let mut sequence = document.scenes[&SceneId::from_u128(SCENE)].combat.sequences
        [&Uuid::from_u128(SEQUENCE)]
        .clone();
    sequence.id = Uuid::from_u128(0xDEAD);
    let command = Command::SetCombatSequence {
        scene_id: SceneId::from_u128(SCENE),
        sequence_id: Uuid::from_u128(SEQUENCE),
        sequence,
    };
    assert!(processor
        .apply(CommandEnvelope::new(&document, "test", vec![command]))
        .is_err());
    assert_eq!(processor.document().scenes, document.scenes);

    for command in [
        Command::RemoveWeapon {
            scene_id: SceneId::from_u128(SCENE),
            weapon_id: Uuid::from_u128(WEAPON),
        },
        Command::RemoveGrip {
            scene_id: SceneId::from_u128(SCENE),
            grip_id: Uuid::from_u128(GRIP),
        },
    ] {
        assert!(processor
            .apply(CommandEnvelope::new(&document, "test", vec![command]))
            .is_err());
        assert_eq!(processor.document().scenes, document.scenes);
    }
}

#[test]
fn successful_upserts_and_sequence_replacement_have_exact_inverses() {
    let document = combat_document();
    let mut data = document.scenes[&SceneId::from_u128(SCENE)].combat.clone();
    data.sequences.get_mut(&Uuid::from_u128(SEQUENCE)).unwrap().auto_resolve = true;
    data.sequences.get_mut(&Uuid::from_u128(SEQUENCE)).unwrap().correction_limits =
        Some(WireCorrectionLimits { max_distance: 1.0, max_passes: 2 });
    roundtrip(
        document.clone(),
        Command::SetCombatSequence {
            scene_id: SceneId::from_u128(SCENE),
            sequence_id: Uuid::from_u128(SEQUENCE),
            sequence: data.sequences[&Uuid::from_u128(SEQUENCE)].clone(),
        },
    );

    let mut weapon = document.scenes[&SceneId::from_u128(SCENE)].combat.weapons
        [&Uuid::from_u128(WEAPON)]
        .clone();
    weapon.tip = [2.0, 0.0];
    roundtrip(
        document.clone(),
        Command::UpsertWeapon { scene_id: SceneId::from_u128(SCENE), weapon },
    );

    let mut grip = document.scenes[&SceneId::from_u128(SCENE)].combat.grips
        [&Uuid::from_u128(GRIP)]
        .clone();
    grip.blend = rat(1, 2);
    roundtrip(
        document.clone(),
        Command::UpsertGrip { scene_id: SceneId::from_u128(SCENE), grip },
    );

    let mut track = document.scenes[&SceneId::from_u128(SCENE)].combat.weapon_tracks
        [&Uuid::from_u128(WEAPON)]
        .clone();
    track.action = WireWeaponAction::Ready;
    roundtrip(
        document.clone(),
        Command::UpsertWeaponTrack { scene_id: SceneId::from_u128(SCENE), track },
    );

    roundtrip(
        document,
        Command::UpsertCorrectionProposal {
            scene_id: SceneId::from_u128(SCENE),
            proposal: WireRootCorrectionProposal {
                contact: Uuid::from_u128(CONTACT),
                delta: [0.1, 0.0],
                window: rat(1, 1),
                accepted: false,
            },
        },
    );
}

#[test]
fn unreferenced_removals_restore_the_removed_record() {
    let mut document = combat_document();
    let scene = document.scenes.get_mut(&SceneId::from_u128(SCENE)).unwrap();
    scene.combat.weapon_tracks.clear();
    scene.combat.grips.clear();
    scene.combat.sequences.clear();
    roundtrip(
        document.clone(),
        Command::RemoveWeapon {
            scene_id: SceneId::from_u128(SCENE),
            weapon_id: Uuid::from_u128(WEAPON),
        },
    );

    let mut document = combat_document();
    let scene = document.scenes.get_mut(&SceneId::from_u128(SCENE)).unwrap();
    scene.combat.weapon_tracks.clear();
    roundtrip(
        document.clone(),
        Command::RemoveGrip {
            scene_id: SceneId::from_u128(SCENE),
            grip_id: Uuid::from_u128(GRIP),
        },
    );
    roundtrip(
        combat_document(),
        Command::RemoveWeaponTrack {
            scene_id: SceneId::from_u128(SCENE),
            weapon_id: Uuid::from_u128(WEAPON),
        },
    );
    roundtrip(
        document,
        Command::RemoveCombatSequence {
            scene_id: SceneId::from_u128(SCENE),
            sequence_id: Uuid::from_u128(SEQUENCE),
        },
    );
}

#[test]
fn replacing_combat_data_preserves_unrelated_explicit_event_times() {
    let mut document = combat_document();
    let event_id = anim_core::EventDefinitionId::from_u128(0xB000);
    document.scenes.get_mut(&SceneId::from_u128(SCENE)).unwrap().events.insert(
        event_id,
        EventDefinition {
            name: "authored".into(),
            kind: EventKind::Note,
            priority: 0,
            source: NodeId::from_u128(PROP),
            asset: None,
            times: vec![rat(7, 2)],
            params: BTreeMap::new(),
        },
    );
    let before = document.scenes[&SceneId::from_u128(SCENE)].events.clone();
    roundtrip(
        document.clone(),
        Command::SetCombatData {
            scene_id: SceneId::from_u128(SCENE),
            data: CombatData::new(),
        },
    );
    assert_eq!(document.scenes[&SceneId::from_u128(SCENE)].events, before);
}

#[test]
fn combat_rig_bindings_dispatch_and_undo_as_one_catalog_transaction() {
    let mut document = combat_document();
    let scene_id = SceneId::from_u128(SCENE);
    let owner = NodeId::from_u128(OWNER);
    let root_b = NodeId::from_u128(0xA104);
    let hand_b = Uuid::from_u128(0xA204);
    let hand_c = Uuid::from_u128(0xA205);
    let rig_a = Uuid::from_u128(0xA400);
    let rig_b = Uuid::from_u128(0xA500);
    {
        let scene = document.scenes.get_mut(&scene_id).unwrap();
        scene.nodes.insert(root_b, node("root_b", Some(owner)));
        let mut variant = scene.characters[&owner].clone();
        variant.rig_id = rig_b;
        variant.root = root_b;
        variant.bones.clear();
        variant.bones.insert(
            root_b,
            CharacterBone {
                parent: None,
                rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                length: 0.0,
                limit: WireJointLimit::Fixed,
                deform: false,
            },
        );
        variant.sockets.clear();
        variant.sockets.insert(
            hand_b,
            SocketSpec {
                bone: root_b,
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
        );
        variant.sockets.insert(hand_c, variant.sockets[&hand_b].clone());
        scene.character_variants.insert(owner, BTreeMap::from([(rig_b, variant)]));
    }
    let participant = Uuid::from_u128(PARTICIPANT);
    let mapping = |rig, hand, bone| CombatRigBindingV1 {
        version: COMBAT_RIG_BINDING_VERSION,
        rig_id: rig,
        hand_sockets: BTreeMap::from([(Uuid::from_u128(HAND), hand)]),
        bones: BTreeMap::from([(NodeId::from_u128(ROOT).0, bone)]),
    };
    let command = |bindings| {
        let value = serde_json::json!({
            "type": "set_combat_rig_bindings",
            "scene_id": scene_id,
            "participant": participant,
            "bindings": bindings,
        });
        registry::command_from_value(&value).unwrap()
    };
    let bindings = BTreeMap::from([
        (rig_a, mapping(rig_a, Uuid::from_u128(HAND), NodeId::from_u128(ROOT))),
        (rig_b, mapping(rig_b, hand_b, root_b)),
    ]);
    document
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .combat
        .rig_bindings
        .insert(participant, bindings.clone());
    let mut replacement = bindings.clone();
    replacement.get_mut(&rig_b).unwrap().hand_sockets.insert(Uuid::from_u128(HAND), hand_c);
    let mut processor = CommandProcessor::new(document);
    let envelope = CommandEnvelope::new(
        &processor.document().clone(),
        "set combat rigs",
        vec![command(replacement)],
    );
    processor.apply(envelope).unwrap();
    let saved = processor.document().scenes[&scene_id].combat.clone();
    assert_eq!(saved.rig_bindings[&participant].len(), 2);
    processor.undo().unwrap();
    assert_eq!(
        processor.document().scenes[&scene_id].combat.rig_bindings[&participant],
        bindings
    );
    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id].combat, saved);

    let revision = processor.document().revision;
    let invalid = CommandEnvelope::new(
        &processor.document().clone(),
        "invalid combat rig",
        vec![command(BTreeMap::from([(
            Uuid::from_u128(0xDEAD),
            mapping(Uuid::from_u128(0xDEAD), hand_b, root_b),
        )]))],
    );
    assert!(processor.apply(invalid).is_err());
    assert_eq!(processor.document().revision, revision);
}
