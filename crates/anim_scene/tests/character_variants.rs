use std::collections::BTreeMap;

use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};
use anim_core::{AssetId, FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::property::{
    PROPERTY_CHARACTER_RIG, PROPERTY_PHYSICAL_DEPTH, PROPERTY_ROTATION,
    PROPERTY_TRANSLATION_X, PROPERTY_VISIBLE, PROPERTY_Z,
};
use anim_project::schema::character::{
    ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
    CHARACTER_SCHEMA_VERSION,
};
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_scene::{draw_order, SceneError, SceneEvaluator};
use uuid::Uuid;

const OWNER: u128 = 100;
const ROOT_A: u128 = 110;
const ART_A: u128 = 111;
const ROOT_B: u128 = 120;
const ART_B: u128 = 121;
const SCENE: u128 = 0x5CE0;
const RIG_A: u128 = 0xA100;
const RIG_B: u128 = 0xB200;

fn float(value: f64) -> PropertyTrack {
    PropertyTrack::new(Some(PropertyValue::Float(value)))
}

fn node(_id: u128, name: &str, parent: Option<u128>, asset: Option<u128>) -> NodeData {
    NodeData {
        name: name.into(),
        parent: parent.map(NodeId::from_u128),
        asset: asset.map(AssetId::from_u128),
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

fn document() -> ProjectDocument {
    let mut doc = ProjectDocument::with_id(
        ProjectId::from_u128(0xC100),
        FrameRate::new(24, 1).unwrap(),
    );
    for asset in [500, 501] {
        doc.assets
            .insert(
                AssetManifestEntry::new(
                    AssetId::from_u128(asset),
                    ContentHash([asset as u8; 32]),
                    4,
                    AssetKind::Image,
                    1,
                    Vec::new(),
                    format!("asset-{asset}.png"),
                )
                .unwrap(),
            )
            .unwrap();
    }
    let mut scene = SceneData::new("multi-rig");
    let mut owner = node(OWNER, "actor", None, None);
    owner.properties.insert(PROPERTY_TRANSLATION_X.into(), float(5.0));
    owner.properties.insert(PROPERTY_ROTATION.into(), float(0.25));
    owner.properties.insert(PROPERTY_PHYSICAL_DEPTH.into(), float(7.0));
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
    scene
        .nodes
        .insert(NodeId::from_u128(ROOT_A), node(ROOT_A, "front_root", Some(OWNER), None));
    scene
        .nodes
        .insert(NodeId::from_u128(ROOT_B), node(ROOT_B, "side_root", Some(OWNER), None));
    let mut art_a = node(ART_A, "front_art", Some(ROOT_A), Some(500));
    art_a.properties.insert(PROPERTY_Z.into(), float(1.0));
    art_a.properties.insert(
        PROPERTY_VISIBLE.into(),
        PropertyTrack::new(Some(PropertyValue::Bool(true))),
    );
    let mut art_b = node(ART_B, "side_art", Some(ROOT_B), Some(501));
    art_b.properties.insert(PROPERTY_Z.into(), float(2.0));
    art_b.properties.insert(
        PROPERTY_VISIBLE.into(),
        PropertyTrack::new(Some(PropertyValue::Bool(true))),
    );
    scene.nodes.insert(NodeId::from_u128(ART_A), art_a);
    scene.nodes.insert(NodeId::from_u128(ART_B), art_b);
    scene.nodes.insert(NodeId::from_u128(130), node(130, "unrelated", None, None));
    scene.characters.insert(NodeId::from_u128(OWNER), binding(ROOT_A, ART_A, RIG_A));
    scene.character_variants.insert(
        NodeId::from_u128(OWNER),
        BTreeMap::from([(Uuid::from_u128(RIG_B), binding(ROOT_B, ART_B, RIG_B))]),
    );
    doc.scenes.insert(SceneId::from_u128(SCENE), scene);
    doc
}

fn evaluate(doc: &ProjectDocument, frame: i64) -> anim_scene::SceneSnapshot {
    SceneEvaluator::evaluate_frame(doc, SceneId::from_u128(SCENE), frame)
        .unwrap()
        .as_ref()
        .clone()
}

#[test]
fn switching_culls_inactive_art_without_moving_the_shared_actor() {
    let doc = document();
    let front = evaluate(&doc, 0);
    let side = evaluate(&doc, 10);
    assert_eq!(front.character_rigs[&NodeId::from_u128(OWNER)], RIG_A);
    assert_eq!(side.character_rigs[&NodeId::from_u128(OWNER)], RIG_B);
    fn owner(snapshot: &anim_scene::SceneSnapshot) -> &anim_scene::snapshot::EvaluatedNode {
        snapshot.nodes.iter().find(|node| node.id == NodeId::from_u128(OWNER)).unwrap()
    }
    assert_eq!(owner(&front).world_transform, owner(&side).world_transform);
    for (snapshot, visible_a, visible_b) in [(&front, true, false), (&side, false, true)] {
        let art_a =
            snapshot.nodes.iter().find(|node| node.id == NodeId::from_u128(ART_A)).unwrap();
        let art_b =
            snapshot.nodes.iter().find(|node| node.id == NodeId::from_u128(ART_B)).unwrap();
        assert_eq!(art_a.visible, visible_a);
        assert_eq!(art_b.visible, visible_b);
        assert!(snapshot.nodes.iter().any(|node| node.id == NodeId::from_u128(ROOT_A)));
        assert!(snapshot.nodes.iter().any(|node| node.id == NodeId::from_u128(ROOT_B)));
    }
}

#[test]
fn physical_depth_is_inherited_independently_of_painter_order() {
    let doc = document();
    let snapshot = evaluate(&doc, 0);
    for id in [OWNER, ROOT_A, ART_A, ROOT_B, ART_B] {
        let node =
            snapshot.nodes.iter().find(|node| node.id == NodeId::from_u128(id)).unwrap();
        assert_eq!(node.physical_depth, Some(7.0));
    }
    let art_a =
        snapshot.nodes.iter().find(|node| node.id == NodeId::from_u128(ART_A)).unwrap();
    let art_b =
        snapshot.nodes.iter().find(|node| node.id == NodeId::from_u128(ART_B)).unwrap();
    assert_eq!(art_a.z, 1.0);
    assert_eq!(art_b.z, 2.0);
    let unrelated =
        snapshot.nodes.iter().find(|node| node.id == NodeId::from_u128(130)).unwrap();
    assert_eq!(unrelated.physical_depth, None);
    let order = draw_order(&snapshot);
    assert!(
        order.iter().position(|id| *id == NodeId::from_u128(ART_A))
            < order.iter().position(|id| *id == NodeId::from_u128(ART_B))
    );
}

#[test]
fn optional_hash_extensions_change_only_feature_bearing_snapshots() {
    let doc = document();
    let with_depth =
        SceneEvaluator::evaluate_frame(&doc, SceneId::from_u128(SCENE), 0).unwrap();
    let mut no_depth = doc.clone();
    no_depth
        .scenes
        .get_mut(&SceneId::from_u128(SCENE))
        .unwrap()
        .nodes
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .properties
        .remove(PROPERTY_PHYSICAL_DEPTH);
    let without_depth =
        SceneEvaluator::evaluate_frame(&no_depth, SceneId::from_u128(SCENE), 0).unwrap();
    assert_ne!(
        anim_scene::snapshot_hash(&with_depth).unwrap(),
        anim_scene::snapshot_hash(&without_depth).unwrap()
    );
    assert!(without_depth.nodes.iter().all(|node| node.physical_depth.is_none()));
    assert!(!without_depth.character_rigs.is_empty());

    let mut legacy = no_depth;
    let scene = legacy.scenes.get_mut(&SceneId::from_u128(SCENE)).unwrap();
    scene.character_variants.clear();
    scene
        .nodes
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .properties
        .remove(PROPERTY_CHARACTER_RIG);
    let legacy_snapshot =
        SceneEvaluator::evaluate_frame(&legacy, SceneId::from_u128(SCENE), 0).unwrap();
    assert!(legacy_snapshot.character_rigs.is_empty());
    assert!(legacy_snapshot.nodes.iter().all(|node| node.physical_depth.is_none()));
    anim_scene::snapshot_hash(&legacy_snapshot).unwrap();
}

#[test]
fn nonfinite_physical_depth_is_a_typed_refusal() {
    let mut doc = document();
    doc.scenes
        .get_mut(&SceneId::from_u128(SCENE))
        .unwrap()
        .nodes
        .get_mut(&NodeId::from_u128(OWNER))
        .unwrap()
        .properties
        .insert(PROPERTY_PHYSICAL_DEPTH.into(), float(f64::NAN));
    let error =
        SceneEvaluator::evaluate_frame(&doc, SceneId::from_u128(SCENE), 0).unwrap_err();
    assert!(matches!(error, SceneError::InvalidNumericValue(_)));
}
