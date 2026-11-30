//! Character command round-trip and rejection tests (blueprint task 04).
//!
//! These tests mirror the camera command tests: dispatch each command
//! through the registry, apply, undo, redo, and verify the inverse
//! restores the exact previous state. Invalid operations must leave the
//! document unchanged.

use anim_commands::envelope::CommandEnvelope;
use anim_commands::{registry, CommandProcessor};
use anim_core::{AssetId, FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::character::{
    CharacterBinding, CharacterBone, ContactPin, ContactSpan, IkChainSpec, IkTargetKey,
    SocketLocal, SocketSpec, WireJointLimit, WirePoleSource, WireSocketKind,
    WireSolverKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::deformation::{
    MorphTargetV1, SkinDeformationV1, SKIN_DEFORMATION_VERSION,
};
use anim_project::schema::face_data::{
    CharacterFaceBindingV1, FacePartBinding, CHARACTER_FACE_BINDING_VERSION,
};
use anim_project::schema::face_override::CelRef;
use anim_project::schema::face_rig::FaceZone;
use anim_project::schema::skin::{
    SkinBindingV1, SkinBone, SkinInfluence, SkinVertex, WireMatrix3, SKIN_BINDING_VERSION,
};
use anim_project::{NodeData, ProjectDocument, PropertyValue, SceneData};
use std::collections::BTreeMap;
use uuid::Uuid;

fn base_doc() -> ProjectDocument {
    ProjectDocument::new(FrameRate::new(24, 1).unwrap())
}

fn scene(name: &str) -> SceneData {
    SceneData::new(name)
}

fn pivot(node: u128) -> NodeId {
    NodeId::from_u128(node)
}

fn rest(x: f64, y: f64, rot: f64, depth: f64) -> anim_project::schema::character::BoneRest {
    anim_project::schema::character::BoneRest { x, y, rotation: rot, depth }
}

fn bone(
    parent: Option<NodeId>,
    rest: anim_project::schema::character::BoneRest,
    length: f64,
    limit: WireJointLimit,
    deform: bool,
) -> CharacterBone {
    CharacterBone { parent, rest, length, limit, deform }
}

fn socket_local(x: f64, y: f64, rot: f64, sx: f64, sy: f64, depth: f64) -> SocketLocal {
    SocketLocal { x, y, rotation: rot, scale_x: sx, scale_y: sy, depth }
}

fn valid_binding(
    _owner: NodeId,
    root: NodeId,
    thigh: NodeId,
    shin: NodeId,
    foot: NodeId,
) -> CharacterBinding {
    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(1),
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
        bone(None, rest(0.0, 0.0, 0.0, 0.0), 0.0, WireJointLimit::Fixed, false),
    );
    binding.bones.insert(
        thigh,
        bone(
            Some(root),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    binding.bones.insert(
        shin,
        bone(
            Some(thigh),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.1, max: 0.0 },
            true,
        ),
    );
    binding.bones.insert(
        foot,
        bone(
            Some(shin),
            rest(0.0, 3.0, 0.0, 0.0),
            3.0,
            WireJointLimit::Revolute { min: -0.3, max: 0.3 },
            true,
        ),
    );

    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0001);
    binding.chains.insert(
        chain_id,
        IkChainSpec {
            bones: vec![thigh, shin],
            effector: foot,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );

    binding.targets.insert(
        chain_id,
        vec![
            IkTargetKey {
                at: FramePos::from_f64(0.0),
                x: 1.0,
                y: 0.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
            IkTargetKey {
                at: FramePos::from_f64(12.0),
                x: -1.0,
                y: 0.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
        ],
    );

    binding.contacts.insert(
        foot,
        vec![ContactSpan {
            start: FramePos::from_f64(0.0),
            end: FramePos::from_f64(24.0),
            normal_x: 0.0,
            normal_y: 1.0,
            plane_distance: 0.0,
            pin: Some(ContactPin { x: 0.0, y: 0.0 }),
        }],
    );

    binding.sockets.insert(
        Uuid::from_u128(0xFEED_FACE_0000_0000_0000_0000_0000_0001),
        SocketSpec {
            bone: foot,
            local: socket_local(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            kind: WireSocketKind::Foot { is_left: true },
        },
    );

    binding
}

fn apply(
    processor: &mut CommandProcessor,
    cmd: anim_commands::Command,
) -> Result<anim_commands::CommandOutcome, anim_commands::CommandError> {
    processor.apply(CommandEnvelope::new(&processor.document().clone(), "test", vec![cmd]))
}

#[test]
fn set_character_binding_round_trips() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x1000);
    let root = pivot(0x1100);
    let thigh = pivot(0x1200);
    let shin = pivot(0x1300);
    let foot = pivot(0x1400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();

    let saved_scene = processor.document().scenes[&scene_id].clone();
    assert!(saved_scene.characters.contains_key(&owner));

    processor.undo().unwrap();
    assert!(!processor.document().scenes[&scene_id].characters.contains_key(&owner));

    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved_scene);
}

#[test]
fn character_face_bindings_dispatch_and_undo_as_one_catalog_transaction() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(0xF100);
    let owner = pivot(0x1000);
    let root = pivot(0x1100);
    let thigh = pivot(0x1200);
    let shin = pivot(0x1300);
    let foot = pivot(0x1400);
    let art = pivot(0x1401);
    let root_b = pivot(0x1500);
    let art_b = pivot(0x1501);
    let rig_b = Uuid::from_u128(2);
    let mut sc = scene("character faces");
    for (id, name, parent) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
        (art, "face_a", Some(foot)),
        (root_b, "root_b", Some(owner)),
        (art_b, "face_b", Some(root_b)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: name.into(),
                parent,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    let mut default = valid_binding(owner, root, thigh, shin, foot);
    let rig_a = default.rig_id;
    default
        .bindings
        .insert(art, anim_project::schema::character::ArtBinding { bone: foot });
    let variant = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: rig_b,
        root: root_b,
        bones: BTreeMap::from([(
            root_b,
            bone(None, rest(0.0, 0.0, 0.0, 0.0), 0.0, WireJointLimit::Fixed, false),
        )]),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::from([(
            art_b,
            anim_project::schema::character::ArtBinding { bone: root_b },
        )]),
        skins: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        mechanic: None,
        face: None,
    };
    sc.characters.insert(owner, default);
    sc.character_variants.insert(owner, BTreeMap::from([(rig_b, variant)]));
    document.scenes.insert(scene_id, sc);
    for id in [10, 11] {
        document
            .assets
            .insert(
                anim_assets::AssetManifestEntry::new(
                    AssetId::from_u128(id.into()),
                    anim_assets::ContentHash([id; 32]),
                    4,
                    anim_assets::AssetKind::Image,
                    1,
                    vec![],
                    "smile.png".into(),
                )
                .unwrap(),
            )
            .unwrap();
    }
    let mut processor = CommandProcessor::new(document);
    let cel = CelRef("smile".into());
    let face_a = CharacterFaceBindingV1 {
        version: CHARACTER_FACE_BINDING_VERSION,
        target_node: Some(art),
        parts: vec![FacePartBinding { node: art, mask_bit: 0, zone: FaceZone::Jaw }],
        cel_assets: BTreeMap::from([(cel.clone(), AssetId::from_u128(10))]),
    };
    let face_b = CharacterFaceBindingV1 {
        version: CHARACTER_FACE_BINDING_VERSION,
        target_node: Some(art_b),
        parts: vec![FacePartBinding { node: art_b, mask_bit: 0, zone: FaceZone::Jaw }],
        cel_assets: BTreeMap::from([(cel, AssetId::from_u128(11))]),
    };
    let command = |rig_id, binding| {
        let value = serde_json::json!({
            "type": "set_character_face_binding",
            "scene_id": scene_id,
            "owner": owner,
            "rig_id": rig_id,
            "binding": binding,
        });
        registry::command_from_value(&value).unwrap()
    };
    let envelope = CommandEnvelope::new(
        &processor.document().clone(),
        "set character faces",
        vec![command(rig_a, Some(face_a.clone())), command(rig_b, Some(face_b.clone()))],
    );
    processor.apply(envelope).unwrap();
    let saved = processor.document().scenes[&scene_id].clone();
    assert_eq!(saved.characters[&owner].face.as_ref(), Some(&face_a));
    assert_eq!(saved.character_variants[&owner][&rig_b].face.as_ref(), Some(&face_b));
    processor.undo().unwrap();
    let cleared = processor.document().scenes[&scene_id].clone();
    assert!(cleared.characters[&owner].face.is_none());
    assert!(cleared.character_variants[&owner][&rig_b].face.is_none());
    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved);

    let revision = processor.document().revision;
    let depth = processor.undo_depth();
    assert!(apply(&mut processor, command(Uuid::from_u128(99), Some(face_a))).is_err());
    assert_eq!(processor.document().revision, revision);
    assert_eq!(processor.undo_depth(), depth);
    let invalid = CharacterFaceBindingV1 {
        version: CHARACTER_FACE_BINDING_VERSION,
        target_node: Some(root),
        parts: Vec::new(),
        cel_assets: BTreeMap::new(),
    };
    assert!(apply(&mut processor, command(rig_a, Some(invalid))).is_err());
    assert_eq!(processor.document().revision, revision);
    assert_eq!(processor.undo_depth(), depth);
    let mut missing_asset = face_b;
    *missing_asset.cel_assets.values_mut().next().unwrap() = AssetId::from_u128(99);
    let error = apply(&mut processor, command(rig_b, Some(missing_asset))).unwrap_err();
    assert!(error.to_string().contains("requires an image asset"));
    assert_eq!(processor.document().scenes[&scene_id], saved);
    assert_eq!(processor.document().revision, revision);
    assert_eq!(processor.undo_depth(), depth);
}

#[test]
fn set_character_binding_remove_clears() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x2000);
    let root = pivot(0x2100);
    let thigh = pivot(0x2200);
    let shin = pivot(0x2300);
    let foot = pivot(0x2400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();
    assert!(processor.document().scenes[&scene_id].characters.contains_key(&owner));

    // Remove by sending None
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "set_character_binding", "scene_id": scene_id, "owner": owner, "binding": null
    })).unwrap();
    apply(&mut processor, cmd).unwrap();
    assert!(!processor.document().scenes[&scene_id].characters.contains_key(&owner));

    processor.undo().unwrap();
    assert!(processor.document().scenes[&scene_id].characters.contains_key(&owner));

    processor.redo().unwrap();
    assert!(!processor.document().scenes[&scene_id].characters.contains_key(&owner));
}

#[test]
fn set_bone_control_round_trips() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x3000);
    let root = pivot(0x3100);
    let thigh = pivot(0x3200);
    let shin = pivot(0x3300);
    let foot = pivot(0x3400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();

    // Set a rotation key on thigh
    let key = anim_project::PropertyKey {
        time: Rational::new(1, 2).unwrap(),
        value: PropertyValue::Float(0.5),
        easing: anim_project::Easing::Smooth,
    };
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "set_bone_control", "scene_id": scene_id, "owner": owner, "bone": thigh,
        "property": "rotation", "key": key
    }))
    .unwrap();
    apply(&mut processor, cmd).unwrap();

    let saved_scene = processor.document().scenes[&scene_id].clone();
    processor.undo().unwrap();
    // The key should be removed
    let node = processor.document().scenes[&scene_id].nodes.get(&thigh).unwrap();
    assert!(node.properties.get("rotation").unwrap().keys.is_empty());

    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved_scene);
}

#[test]
fn set_ik_target_round_trips() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x4000);
    let root = pivot(0x4100);
    let thigh = pivot(0x4200);
    let shin = pivot(0x4300);
    let foot = pivot(0x4400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);
    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0001);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();

    // Add a new target key at frame 6
    let new_key = IkTargetKey {
        at: FramePos::from_f64(6.0),
        x: 5.0,
        y: 2.0,
        orientation: 0.1,
        weight: 0.8,
        node: None,
    };
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "set_ik_target", "scene_id": scene_id, "owner": owner,
        "chain": chain_id, "key": new_key
    }))
    .unwrap();
    apply(&mut processor, cmd).unwrap();

    let saved_scene = processor.document().scenes[&scene_id].clone();
    let targets =
        &processor.document().scenes[&scene_id].characters[&owner].targets[&chain_id];
    assert_eq!(targets.len(), 3);
    assert_eq!(targets[1].at, FramePos::from_f64(6.0));
    assert_eq!(targets[1].x, 5.0);

    processor.undo().unwrap();
    let targets =
        &processor.document().scenes[&scene_id].characters[&owner].targets[&chain_id];
    assert_eq!(targets.len(), 2); // Back to original

    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved_scene);
}

#[test]
fn set_ik_fk_blend_round_trips() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x5000);
    let root = pivot(0x5100);
    let thigh = pivot(0x5200);
    let shin = pivot(0x5300);
    let foot = pivot(0x5400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);
    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0001);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();

    // Change blend from 1.0 to 0.5
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "set_ik_fk_blend", "scene_id": scene_id, "owner": owner,
        "chain": chain_id, "blend": 0.5
    }))
    .unwrap();
    apply(&mut processor, cmd).unwrap();

    let saved_scene = processor.document().scenes[&scene_id].clone();
    let blend =
        processor.document().scenes[&scene_id].characters[&owner].chains[&chain_id].blend;
    assert_eq!(blend, 0.5);

    processor.undo().unwrap();
    let blend =
        processor.document().scenes[&scene_id].characters[&owner].chains[&chain_id].blend;
    assert_eq!(blend, 1.0);

    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved_scene);
}

#[test]
fn add_remove_socket_round_trips() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x6000);
    let root = pivot(0x6100);
    let thigh = pivot(0x6200);
    let shin = pivot(0x6300);
    let foot = pivot(0x6400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();

    let socket_id = Uuid::from_u128(0x50C0_0000_0000_0000_0000_0000_0000_0002);
    let socket = SocketSpec {
        bone: thigh, // Use thigh instead of foot to avoid contact conflicts
        local: socket_local(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
        kind: WireSocketKind::Hand { is_left: true },
    };

    // Add socket
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "add_socket", "scene_id": scene_id, "owner": owner, "socket_id": socket_id, "socket": socket
    })).unwrap();
    apply(&mut processor, cmd).unwrap();

    let _saved_scene = processor.document().scenes[&scene_id].clone();
    assert!(processor.document().scenes[&scene_id].characters[&owner]
        .sockets
        .contains_key(&socket_id));

    // Remove socket
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "remove_socket", "scene_id": scene_id, "owner": owner, "socket_id": socket_id
    })).unwrap();
    apply(&mut processor, cmd).unwrap();
    assert!(!processor.document().scenes[&scene_id].characters[&owner]
        .sockets
        .contains_key(&socket_id));

    processor.undo().unwrap();
    assert!(processor.document().scenes[&scene_id].characters[&owner]
        .sockets
        .contains_key(&socket_id));

    processor.redo().unwrap();
    assert!(!processor.document().scenes[&scene_id].characters[&owner]
        .sockets
        .contains_key(&socket_id));
}

#[test]
fn remove_socket_rejects_when_referenced() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x7000);
    let root = pivot(0x7100);
    let thigh = pivot(0x7200);
    let shin = pivot(0x7300);
    let foot = pivot(0x7400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);
    // The valid_binding already has a foot socket on the effector
    // Try to remove the existing foot socket - should fail because it's referenced by contact
    let existing_socket_id = Uuid::from_u128(0xFEED_FACE_0000_0000_0000_0000_0000_0001);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();

    let before = processor.document().scenes[&scene_id].clone();
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "remove_socket", "scene_id": scene_id, "owner": owner, "socket_id": existing_socket_id
    })).unwrap();
    let result = apply(&mut processor, cmd);
    assert!(result.is_err(), "removing socket referenced by contact must fail");
    // Document must be unchanged
    assert_eq!(processor.document().scenes[&scene_id], before);
}

#[test]
fn skinned_binding_survives_registry_undo_redo_and_invalid_rejection() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(0x6100);
    let owner = pivot(0x6100);
    let root = pivot(0x6110);
    let thigh = pivot(0x6120);
    let shin = pivot(0x6130);
    let foot = pivot(0x6140);
    let art = pivot(0x6141);
    let mut scene = scene("skinned");
    for (id, name, parent) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
        (art, "art", Some(foot)),
    ] {
        scene.nodes.insert(
            id,
            NodeData {
                name: name.into(),
                parent,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, scene);
    let mut binding = valid_binding(owner, root, thigh, shin, foot);
    binding
        .bindings
        .insert(art, anim_project::schema::character::ArtBinding { bone: foot });
    binding.skins.insert(
        art,
        SkinBindingV1 {
            version: SKIN_BINDING_VERSION,
            rest_owner: WireMatrix3 {
                m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            },
            rest_art: WireMatrix3 {
                m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            },
            bones: vec![SkinBone {
                bone: foot,
                inverse_bind: WireMatrix3 {
                    m: [[1.0, 0.0, 0.0], [0.0, 1.0, -13.0], [0.0, 0.0, 1.0]],
                },
            }],
            vertices: vec![
                SkinVertex {
                    bind: [0.0, 0.0],
                    uv: [0.0, 0.0],
                    influences: vec![SkinInfluence { bone: foot, weight: 1.0 }],
                },
                SkinVertex {
                    bind: [1.0, 0.0],
                    uv: [1.0, 0.0],
                    influences: vec![SkinInfluence { bone: foot, weight: 1.0 }],
                },
                SkinVertex {
                    bind: [0.0, 1.0],
                    uv: [0.0, 1.0],
                    influences: vec![SkinInfluence { bone: foot, weight: 1.0 }],
                },
            ],
            triangles: vec![[0, 1, 2]],
        },
    );
    let mut processor = CommandProcessor::new(document);
    let payload = serde_json::json!({
        "type": "set_character_binding", "scene_id": scene_id, "owner": owner, "binding": binding
    });
    let command = registry::command_from_value(&payload).unwrap();
    apply(&mut processor, command).unwrap();
    let saved = processor.document().scenes[&scene_id].clone();
    assert!(saved.characters[&owner].skins.contains_key(&art));
    processor.undo().unwrap();
    assert!(!processor.document().scenes[&scene_id].characters.contains_key(&owner));
    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved);

    let deformation = SkinDeformationV1 {
        version: SKIN_DEFORMATION_VERSION,
        morphs: vec![MorphTargetV1 {
            name: "shift".into(),
            weight: anim_project::PropertyTrack::new(Some(PropertyValue::Float(1.0))),
            deltas: vec![[0.5, 0.0]; 3],
        }],
        ffd_lattices: Vec::new(),
    };
    let command = registry::command_from_value(&serde_json::json!({
        "type": "set_skin_deformation", "scene_id": scene_id, "art": art, "deformation": deformation
    })).unwrap();
    apply(&mut processor, command).unwrap();
    let with_deformation = processor.document().scenes[&scene_id].clone();
    assert!(with_deformation.skin_deformations.contains_key(&art));
    processor.undo().unwrap();
    assert!(!processor.document().scenes[&scene_id].skin_deformations.contains_key(&art));
    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], with_deformation);

    let command = registry::command_from_value(&serde_json::json!({
        "type": "set_character_binding", "scene_id": scene_id, "owner": owner, "binding": null
    })).unwrap();
    assert!(apply(&mut processor, command).is_err());
    assert_eq!(processor.document().scenes[&scene_id], with_deformation);

    let mut invalid = saved.characters[&owner].clone();
    invalid.skins.get_mut(&art).unwrap().vertices[0].influences[0].weight = 0.5;
    let before = processor.document().scenes[&scene_id].clone();
    let command = registry::command_from_value(&serde_json::json!({
        "type": "set_character_binding", "scene_id": scene_id, "owner": owner, "binding": invalid
    })).unwrap();
    assert!(apply(&mut processor, command).is_err());
    assert_eq!(processor.document().scenes[&scene_id], before);
}

#[test]
fn set_root_transform_round_trips() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x8000);
    let root = pivot(0x8100);
    let thigh = pivot(0x8200);
    let shin = pivot(0x8300);
    let foot = pivot(0x8400);

    let mut sc = scene("character");
    for (id, n, p) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let binding = valid_binding(owner, root, thigh, shin, foot);

    // Construct payload directly to ensure proper Uuid serialization
    #[derive(serde::Serialize)]
    struct SetCharacterBindingPayload {
        #[serde(rename = "type")]
        type_: &'static str,
        scene_id: SceneId,
        owner: NodeId,
        binding: CharacterBinding,
    }
    let payload = SetCharacterBindingPayload {
        type_: "set_character_binding",
        scene_id,
        owner,
        binding,
    };
    let cmd =
        registry::command_from_value(&serde_json::to_value(&payload).unwrap()).unwrap();
    apply(&mut processor, cmd).unwrap();

    // Set root transform
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "set_root_transform", "scene_id": scene_id, "owner": owner,
        "position": [10.0, 20.0], "rotation": 0.5, "depth": 0.0
    }))
    .unwrap();
    apply(&mut processor, cmd).unwrap();

    let saved_scene = processor.document().scenes[&scene_id].clone();
    processor.undo().unwrap();
    // Root properties should be back to default (0,0,0)
    let node = processor.document().scenes[&scene_id].nodes.get(&root).unwrap();
    let tx = node.properties.get("translation_x").unwrap().key_at(&Rational::zero());
    assert!(tx.is_some());
    assert_eq!(tx.unwrap().value, PropertyValue::Float(0.0));

    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved_scene);
}

#[test]
fn set_character_binding_rejects_invalid_bone_parent() {
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(1);
    let owner = pivot(0x9000);
    let root = pivot(0x9100);
    let thigh = pivot(0x9200);

    let mut sc = scene("character");
    for (id, n, p) in
        [(owner, "owner", None), (root, "root", Some(owner)), (thigh, "thigh", Some(root))]
    {
        sc.nodes.insert(
            id,
            NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    document.scenes.insert(scene_id, sc.clone());

    let mut processor = CommandProcessor::new(document);
    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0002),
        root: owner, // Wrong: owner is not a rig bone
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
        bone(None, rest(0.0, 0.0, 0.0, 0.0), 0.0, WireJointLimit::Fixed, false),
    );

    let before = processor.document().scenes[&scene_id].clone();
    let cmd = registry::command_from_value(&serde_json::json!({
        "type": "set_character_binding", "scene_id": scene_id, "owner": owner, "binding": binding
    })).unwrap();
    let result = apply(&mut processor, cmd);
    assert!(result.is_err(), "binding with wrong root must fail");
    assert_eq!(processor.document().scenes[&scene_id], before);
}
