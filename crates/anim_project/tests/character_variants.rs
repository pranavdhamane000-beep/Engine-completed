use std::collections::BTreeMap;

use anim_core::{AssetId, FramePos, FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::property::{
    PROPERTY_CAMERA, PROPERTY_CHARACTER_RIG, PROPERTY_TRANSLATION_X,
};
use anim_project::schema::camera::{
    AuthoredCamera, CameraKey, ProjectionMode, ShotBoardV1, ShotTransitionV1, ShotV1,
};
use anim_project::schema::character::{
    ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
    CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::character_variant::{
    active_rig_intervals, resolve_active_rigs, validate_character_variants,
};
use anim_project::schema::face_data::{
    CharacterFaceBindingV1, FacePartBinding, CHARACTER_FACE_BINDING_VERSION,
};
use anim_project::schema::face_override::CelRef;
use anim_project::schema::face_rig::FaceZone;
use anim_project::{
    Easing, MarkerKind, NodeData, ProjectDocument, PropertyKey, PropertyTrack,
    PropertyValue, SceneData, SceneMarker,
};
use uuid::Uuid;

const OWNER: u128 = 100;
const ROOT_A: u128 = 110;
const ART_A: u128 = 111;
const ROOT_B: u128 = 120;
const ART_B: u128 = 121;
const RIG_A: u128 = 0xA100;
const RIG_B: u128 = 0xB200;

fn node(_id: u128, name: &str, parent: Option<u128>) -> NodeData {
    NodeData {
        name: name.into(),
        parent: parent.map(NodeId::from_u128),
        asset: None,
        properties: BTreeMap::new(),
    }
}

fn binding(root: u128, art: u128, rig: u128) -> CharacterBinding {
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
                limit: WireJointLimit::Fixed,
                deform: false,
            },
        )]),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::from([(NodeId::from_u128(art), ArtBinding { bone: root })]),
        skins: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        mechanic: None,
        face: None,
    }
}

fn face_binding(target: u128) -> CharacterFaceBindingV1 {
    CharacterFaceBindingV1 {
        version: CHARACTER_FACE_BINDING_VERSION,
        target_node: Some(NodeId::from_u128(target)),
        parts: vec![FacePartBinding {
            node: NodeId::from_u128(target),
            mask_bit: 0,
            zone: FaceZone::Jaw,
        }],
        cel_assets: BTreeMap::new(),
    }
}

fn document() -> ProjectDocument {
    let rate = FrameRate::new(24, 1).unwrap();
    let mut doc = ProjectDocument::new(rate);
    doc.project_id = ProjectId::from_u128(0xC100);
    let mut scene = SceneData::new("multi-rig");
    scene.nodes.insert(NodeId::from_u128(OWNER), node(OWNER, "actor", None));
    scene.nodes.insert(NodeId::from_u128(ROOT_A), node(ROOT_A, "front_root", Some(OWNER)));
    scene.nodes.insert(NodeId::from_u128(ART_A), node(ART_A, "front_art", Some(ROOT_A)));
    scene.nodes.insert(NodeId::from_u128(ROOT_B), node(ROOT_B, "side_root", Some(OWNER)));
    scene.nodes.insert(NodeId::from_u128(ART_B), node(ART_B, "side_art", Some(ROOT_B)));
    scene.nodes.get_mut(&NodeId::from_u128(OWNER)).unwrap().properties.insert(
        PROPERTY_TRANSLATION_X.into(),
        PropertyTrack::new(Some(PropertyValue::Float(5.0))),
    );
    let rig_a = Uuid::from_u128(RIG_A);
    let rig_b = Uuid::from_u128(RIG_B);
    let selector = PropertyTrack {
        default: Some(PropertyValue::Text(rig_a.to_string())),
        keys: vec![
            PropertyKey {
                time: Rational::new(10, 24).unwrap(),
                value: PropertyValue::Text(rig_b.to_string()),
                easing: Easing::Step,
            },
            PropertyKey {
                time: Rational::new(20, 24).unwrap(),
                value: PropertyValue::Text(rig_a.to_string()),
                easing: Easing::Step,
            },
            PropertyKey {
                time: Rational::new(30, 24).unwrap(),
                value: PropertyValue::Text(rig_b.to_string()),
                easing: Easing::Step,
            },
        ],
    };
    scene
        .nodes
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .properties
        .insert(PROPERTY_CHARACTER_RIG.into(), selector);
    scene.markers.push(SceneMarker {
        name: "cut12".into(),
        at: FramePos::new(12, Rational::zero()).unwrap(),
        kind: MarkerKind::Cut,
        rig_override: Some(rig_a),
    });
    scene.markers.push(SceneMarker {
        name: "cut20".into(),
        at: FramePos::new(20, Rational::zero()).unwrap(),
        kind: MarkerKind::Cut,
        rig_override: Some(rig_a),
    });
    scene.characters.insert(NodeId::from_u128(OWNER), binding(ROOT_A, ART_A, RIG_A));
    scene.character_variants.insert(
        NodeId::from_u128(OWNER),
        BTreeMap::from([(rig_b, binding(ROOT_B, ART_B, RIG_B))]),
    );
    doc.scenes.insert(SceneId::from_u128(0x5CE0), scene);
    doc
}

fn scene(doc: &ProjectDocument) -> &SceneData {
    doc.scenes.get(&SceneId::from_u128(0x5CE0)).unwrap()
}

#[test]
fn step_keys_and_cuts_select_deterministically_with_cut_tie_priority() {
    let doc = document();
    validate_character_variants(scene(&doc)).unwrap();
    let expected =
        [(0, RIG_A), (10, RIG_B), (12, RIG_A), (20, RIG_A), (29, RIG_A), (30, RIG_B)];
    for (frame, rig) in expected {
        let active = resolve_active_rigs(
            scene(&doc),
            doc.frame_rate,
            FramePos::new(frame, Rational::zero()).unwrap(),
        )
        .unwrap();
        assert_eq!(active[&NodeId::from_u128(OWNER)].as_u128(), rig, "frame {frame}");
    }
}

fn add_shot_camera(scene: &mut SceneData) {
    let camera = NodeId::from_u128(200);
    let mut node = node(200, "camera", None);
    node.properties.insert(
        PROPERTY_CAMERA.into(),
        PropertyTrack::new(Some(PropertyValue::Bool(true))),
    );
    scene.nodes.insert(camera, node);
    scene.authored_cameras.insert(
        camera,
        AuthoredCamera {
            projection: ProjectionMode::Orthographic,
            ortho_height: Rational::new(10, 1).unwrap(),
            near: 0.5,
            far: 50.0,
            close_up: false,
            keys: vec![CameraKey {
                at: FramePos::zero(),
                position: [0.0, 0.0, -10.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.0,
                fov_vertical: Rational::new(45, 1).unwrap(),
                easing: Easing::Linear,
            }],
            movement: None,
            plan: None,
        },
    );
}

#[test]
fn shot_overrides_select_rigs_and_reject_incoming_crossfades() {
    let mut doc = document();
    {
        let scene = doc.scenes.get_mut(&SceneId::from_u128(0x5CE0)).unwrap();
        add_shot_camera(scene);
        let camera = NodeId::from_u128(200);
        let shot = |id: u128, start: i64, end: i64, transition, rig| ShotV1 {
            id: Uuid::from_u128(id),
            camera,
            start: FramePos::new(start, Rational::zero()).unwrap(),
            end: FramePos::new(end, Rational::zero()).unwrap(),
            priority: 0,
            transition_out: transition,
            simulate_when_inactive: false,
            rig_override: rig,
        };
        scene.shot_board = ShotBoardV1 {
            version: 1,
            shots: vec![
                shot(
                    1,
                    0,
                    15,
                    Some(ShotTransitionV1::HardCut),
                    Some(Uuid::from_u128(RIG_A)),
                ),
                shot(2, 10, 30, None, Some(Uuid::from_u128(RIG_B))),
            ],
        };
    }
    anim_project::validate_document(&doc).unwrap();
    let scene = doc.scenes.get(&SceneId::from_u128(0x5CE0)).unwrap();
    for (frame, expected) in [(5, RIG_A), (10, RIG_B), (20, RIG_A)] {
        let active = resolve_active_rigs(
            scene,
            doc.frame_rate,
            FramePos::new(frame, Rational::zero()).unwrap(),
        )
        .unwrap();
        assert_eq!(active[&NodeId::from_u128(OWNER)].as_u128(), expected);
    }

    {
        let scene = doc.scenes.get_mut(&SceneId::from_u128(0x5CE0)).unwrap();
        scene.shot_board.shots[0].rig_override = None;
        scene.shot_board.shots[0].transition_out =
            Some(ShotTransitionV1::CrossFade { duration: Rational::new(2, 1).unwrap() });
    }
    assert!(anim_project::validate_document(&doc).is_err());
}

#[test]
fn active_intervals_cover_the_whole_timeline_and_reset_at_each_switch() {
    let doc = document();
    let intervals =
        active_rig_intervals(scene(&doc), doc.frame_rate, NodeId::from_u128(OWNER))
            .unwrap();
    assert_eq!(intervals.len(), 4);
    assert_eq!(intervals[0].start, None);
    assert_eq!(intervals[0].end, Some(FramePos::new(10, Rational::zero()).unwrap()));
    assert_eq!(intervals[0].rig_id.as_u128(), RIG_A);
    assert_eq!(intervals[1].start, Some(FramePos::new(10, Rational::zero()).unwrap()));
    assert_eq!(intervals[1].end, Some(FramePos::new(12, Rational::zero()).unwrap()));
    assert_eq!(intervals[1].rig_id.as_u128(), RIG_B);
    assert_eq!(intervals[2].start, Some(FramePos::new(12, Rational::zero()).unwrap()));
    assert_eq!(intervals[2].end, Some(FramePos::new(30, Rational::zero()).unwrap()));
    assert_eq!(intervals[2].rig_id.as_u128(), RIG_A);
    assert_eq!(intervals[3].start, Some(FramePos::new(30, Rational::zero()).unwrap()));
    assert_eq!(intervals[3].end, None);
    assert_eq!(intervals[3].rig_id.as_u128(), RIG_B);
}

#[test]
fn variant_validation_rejects_bad_roots_selectors_overrides_and_face_targets() {
    let mut bad_root = document();
    bad_root
        .scenes
        .get_mut(&SceneId::from_u128(0x5CE0))
        .unwrap()
        .nodes
        .get_mut(&NodeId::from_u128(ROOT_B))
        .unwrap()
        .parent = None;
    assert!(validate_character_variants(scene(&bad_root)).is_err());

    let mut bad_easing = document();
    bad_easing
        .scenes
        .get_mut(&SceneId::from_u128(0x5CE0))
        .unwrap()
        .nodes
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .properties
        .get_mut(PROPERTY_CHARACTER_RIG)
        .unwrap()
        .keys[0]
        .easing = Easing::Linear;
    assert!(validate_character_variants(scene(&bad_easing)).is_err());

    let mut bad_override = document();
    bad_override.scenes.get_mut(&SceneId::from_u128(0x5CE0)).unwrap().markers[0]
        .rig_override = Some(Uuid::from_u128(0xBAD));
    assert!(validate_character_variants(scene(&bad_override)).is_err());

    let mut bad_face = document();
    bad_face.face.target_node = Some(NodeId::from_u128(ART_B));
    assert!(anim_project::validate_document(&bad_face).is_err());
}

#[test]
fn per_rig_face_bindings_validate_and_round_trip_without_global_nodes() {
    let mut doc = document();
    let scene_id = SceneId::from_u128(0x5CE0);
    {
        let scene = doc.scenes.get_mut(&scene_id).unwrap();
        scene.characters.get_mut(&NodeId::from_u128(OWNER)).unwrap().face =
            Some(face_binding(ART_A));
        scene
            .character_variants
            .get_mut(&NodeId::from_u128(OWNER))
            .unwrap()
            .get_mut(&Uuid::from_u128(RIG_B))
            .unwrap()
            .face = Some(face_binding(ART_B));
    }
    anim_project::validate_document(&doc).unwrap();
    let bytes = anim_project::canonical_json(&doc).unwrap();
    let restored: ProjectDocument = anim_project::parse_document(&bytes).unwrap();
    assert_eq!(restored, doc);
    assert!(bytes.windows(6).any(|window| window == b"\"face\""));
    assert!(!String::from_utf8(bytes).unwrap().contains("cel_assets"));

    let mut missing_variant = doc.clone();
    missing_variant
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .character_variants
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .get_mut(&Uuid::from_u128(RIG_B))
        .unwrap()
        .face = None;
    assert!(anim_project::validate_document(&missing_variant)
        .unwrap_err()
        .to_string()
        .contains("every rig"));

    let mut wrong_root = doc.clone();
    wrong_root
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .characters
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .face = Some(face_binding(ART_B));
    assert!(anim_project::validate_document(&wrong_root)
        .unwrap_err()
        .to_string()
        .contains("not bound artwork"));

    let mut duplicate_bit = doc.clone();
    let face = duplicate_bit
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .characters
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .face
        .as_mut()
        .unwrap();
    face.parts.push(FacePartBinding {
        node: NodeId::from_u128(ROOT_A),
        mask_bit: 0,
        zone: FaceZone::Jaw,
    });
    assert!(anim_project::validate_document(&duplicate_bit).is_err());

    let mut mixed = doc;
    mixed
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .nodes
        .insert(NodeId::from_u128(999), node(999, "unrelated", None));
    mixed.face.target_node = Some(NodeId::from_u128(999));
    assert!(anim_project::validate_document(&mixed)
        .unwrap_err()
        .to_string()
        .contains("cannot be mixed"));
}

#[test]
fn an_explicit_empty_face_binding_is_valid_for_every_rig() {
    let mut doc = document();
    let scene = doc.scenes.get_mut(&SceneId::from_u128(0x5CE0)).unwrap();
    let empty = CharacterFaceBindingV1 {
        version: CHARACTER_FACE_BINDING_VERSION,
        target_node: None,
        parts: Vec::new(),
        cel_assets: BTreeMap::new(),
    };
    scene.characters.get_mut(&NodeId::from_u128(OWNER)).unwrap().face = Some(empty.clone());
    scene
        .character_variants
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .get_mut(&Uuid::from_u128(RIG_B))
        .unwrap()
        .face = Some(empty);
    anim_project::validate_document(&doc).unwrap();
}

#[test]
fn rig_cels_round_trip_and_require_manifest_images() {
    use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};

    let mut doc = document();
    let scene = doc.scenes.get_mut(&SceneId::from_u128(0x5CE0)).unwrap();
    let owner = NodeId::from_u128(OWNER);
    let image = AssetId::from_u128(1);
    let mut default_face = face_binding(ART_A);
    default_face.cel_assets.insert(CelRef("smile".into()), image);
    scene.characters.get_mut(&owner).unwrap().face = Some(default_face);
    scene
        .character_variants
        .get_mut(&owner)
        .unwrap()
        .get_mut(&Uuid::from_u128(RIG_B))
        .unwrap()
        .face = Some(face_binding(ART_B));

    assert!(anim_project::validate_document(&doc)
        .unwrap_err()
        .to_string()
        .contains("requires an image asset"));
    let entry = |kind| {
        AssetManifestEntry::new(
            image,
            ContentHash([1; 32]),
            4,
            kind,
            1,
            vec![],
            "asset".into(),
        )
        .unwrap()
    };
    doc.assets.insert(entry(AssetKind::Audio)).unwrap();
    assert!(anim_project::validate_document(&doc)
        .unwrap_err()
        .to_string()
        .contains("requires an image asset"));
    doc.assets.records.insert(image, entry(AssetKind::Image));
    let bytes = anim_project::canonical_json(&doc).unwrap();
    assert_eq!(anim_project::parse_document(&bytes).unwrap(), doc);
}

#[test]
fn only_one_character_can_own_the_document_face_stream() {
    let mut doc = document();
    let scene_id = SceneId::from_u128(0x5CE0);
    {
        let scene = doc.scenes.get_mut(&scene_id).unwrap();
        scene.characters.get_mut(&NodeId::from_u128(OWNER)).unwrap().face =
            Some(face_binding(ART_A));
        scene
            .character_variants
            .get_mut(&NodeId::from_u128(OWNER))
            .unwrap()
            .get_mut(&Uuid::from_u128(RIG_B))
            .unwrap()
            .face = Some(face_binding(ART_B));
        let owner = NodeId::from_u128(300);
        let root = NodeId::from_u128(310);
        let art = NodeId::from_u128(311);
        scene.nodes.insert(owner, node(300, "second_actor", None));
        scene.nodes.insert(root, node(310, "second_root", Some(300)));
        scene.nodes.insert(art, node(311, "second_art", Some(310)));
        let mut binding = binding(310, 311, 0xC300);
        binding.face = Some(face_binding(311));
        scene.characters.insert(owner, binding);
    }
    assert!(anim_project::validate_document(&doc)
        .unwrap_err()
        .to_string()
        .contains("only one character face owner"));
}

#[test]
fn additive_fields_remain_absent_from_legacy_json() {
    let doc = document();
    let scene_json = serde_json::to_value(scene(&doc)).unwrap();
    assert!(scene_json.get("character_variants").is_some());
    let mut legacy = document();
    legacy.scenes.get_mut(&SceneId::from_u128(0x5CE0)).unwrap().character_variants.clear();
    for marker in &mut legacy.scenes.get_mut(&SceneId::from_u128(0x5CE0)).unwrap().markers {
        marker.rig_override = None;
    }
    let legacy_json = serde_json::to_value(scene(&legacy)).unwrap();
    assert!(legacy_json.get("character_variants").is_none());
    assert!(legacy_json["markers"][0].get("rig_override").is_none());
    let binding = legacy_json["characters"].as_object().unwrap().values().next().unwrap();
    assert!(binding.get("face").is_none());

    let shot = ShotV1 {
        id: Uuid::from_u128(1),
        camera: NodeId::from_u128(2),
        start: FramePos::zero(),
        end: FramePos::new(1, Rational::zero()).unwrap(),
        priority: 0,
        transition_out: None,
        simulate_when_inactive: false,
        rig_override: None,
    };
    let shot_json = serde_json::to_value(&shot).unwrap();
    assert!(shot_json.get("rig_override").is_none());
}
