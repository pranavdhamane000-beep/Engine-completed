use anim_core::{AssetId, FramePos, FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::schema::cel::{CelEntry, CelLocalDelta, CelTable};
use anim_project::{
    AssetKind, AssetManifestEntry, Easing, NodeData, ProjectDocument, PropertyKey,
    PropertyTrack, PropertyValue, SceneData,
};
use anim_scene::SceneEvaluator;

const PARENT: u128 = 1;
const ART: u128 = 2;
const BASE: u128 = 10;
const VARIANT: u128 = 11;

fn asset(id: u128) -> AssetManifestEntry {
    AssetManifestEntry::new(
        AssetId::from_u128(id),
        anim_project::ContentHash([id as u8; 32]),
        4,
        AssetKind::Image,
        1,
        Vec::new(),
        format!("asset-{id}.png"),
    )
    .expect("asset entry")
}

fn float(value: f64) -> PropertyTrack {
    PropertyTrack::new(Some(PropertyValue::Float(value)))
}

fn fixture() -> ProjectDocument {
    let mut document =
        ProjectDocument::with_id(ProjectId::from_u128(100), FrameRate::new(24, 1).unwrap());
    document.assets.insert(asset(BASE)).unwrap();
    document.assets.insert(asset(VARIANT)).unwrap();
    let mut scene = SceneData::new("cel swapping");
    scene.nodes.insert(
        NodeId::from_u128(PARENT),
        NodeData {
            name: "parent".into(),
            parent: None,
            asset: None,
            properties: [
                ("translation_x".into(), float(10.0)),
                ("translation_y".into(), float(20.0)),
                ("rotation".into(), float(0.4)),
                ("scale_x".into(), float(2.0)),
                ("scale_y".into(), float(2.0)),
            ]
            .into_iter()
            .collect(),
        },
    );
    scene.nodes.insert(
        NodeId::from_u128(ART),
        NodeData {
            name: "hand".into(),
            parent: Some(NodeId::from_u128(PARENT)),
            asset: Some(AssetId::from_u128(BASE)),
            properties: [
                ("translation_x".into(), float(1.0)),
                ("translation_y".into(), float(2.0)),
                ("rotation".into(), float(0.2)),
                ("scale_x".into(), float(2.0)),
                ("scale_y".into(), float(3.0)),
                (
                    anim_project::property::PROPERTY_CEL.into(),
                    PropertyTrack {
                        default: Some(PropertyValue::Int(0)),
                        keys: vec![
                            PropertyKey {
                                time: Rational::new(0, 1).unwrap(),
                                value: PropertyValue::Int(0),
                                easing: Easing::Step,
                            },
                            PropertyKey {
                                time: Rational::new(1, 24).unwrap(),
                                value: PropertyValue::Int(1),
                                easing: Easing::Step,
                            },
                        ],
                    },
                ),
            ]
            .into_iter()
            .collect(),
        },
    );
    scene.cel_tables.insert(
        NodeId::from_u128(ART),
        CelTable {
            entries: [
                (
                    0,
                    CelEntry {
                        name: None,
                        asset: AssetId::from_u128(BASE),
                        delta: CelLocalDelta::default(),
                    },
                ),
                (
                    1,
                    CelEntry {
                        name: Some("fist".into()),
                        asset: AssetId::from_u128(VARIANT),
                        delta: CelLocalDelta {
                            translation_x: 0.5,
                            translation_y: -0.25,
                            rotation: 0.1,
                            scale_x: 1.5,
                            scale_y: 0.5,
                        },
                    },
                ),
            ]
            .into_iter()
            .collect(),
        },
    );
    document.scenes.insert(SceneId::from_u128(200), scene);
    document
}

fn node(document: &ProjectDocument, frame: i64) -> anim_scene::snapshot::EvaluatedNode {
    let snapshot = SceneEvaluator::evaluate(
        document,
        SceneId::from_u128(200),
        FramePos::new(frame, Rational::zero()).unwrap(),
    )
    .expect("evaluate");
    snapshot
        .nodes
        .iter()
        .find(|node| node.id == NodeId::from_u128(ART))
        .expect("art node")
        .clone()
}

fn expected_world(tx: f64, ty: f64, rotation: f64, sx: f64, sy: f64) -> [[f64; 3]; 3] {
    let parent = {
        let (sin, cos) = 0.4_f64.sin_cos();
        [[cos * 2.0, -sin * 2.0, 10.0], [sin * 2.0, cos * 2.0, 20.0], [0.0, 0.0, 1.0]]
    };
    let local = {
        let (sin, cos) = rotation.sin_cos();
        [[cos * sx, -sin * sy, tx], [sin * sx, cos * sy, ty], [0.0, 0.0, 1.0]]
    };
    let mut world = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            world[row][column] = parent[row][0] * local[0][column]
                + parent[row][1] * local[1][column]
                + parent[row][2] * local[2][column];
        }
    }
    world
}

fn assert_matrix_close(actual: [[f64; 3]; 3], expected: [[f64; 3]; 3]) {
    for row in 0..3 {
        for column in 0..3 {
            assert!(
                (actual[row][column] - expected[row][column]).abs() < 1e-9,
                "matrix mismatch at {row},{column}: {actual:?} vs {expected:?}"
            );
        }
    }
}

#[test]
fn step_keys_select_asset_and_compose_local_delta_before_parent_transform() {
    let document = fixture();
    anim_project::validate_document(&document).expect("valid document");
    let base = node(&document, 0);
    assert_eq!(base.asset, Some(AssetId::from_u128(BASE)));
    assert_matrix_close(base.world_transform, expected_world(1.0, 2.0, 0.2, 2.0, 3.0));
    let variant = node(&document, 1);
    assert_eq!(variant.asset, Some(AssetId::from_u128(VARIANT)));
    assert_matrix_close(variant.world_transform, expected_world(1.5, 1.75, 0.3, 3.0, 1.5));
    assert_ne!(base.world_transform, variant.world_transform);
}

#[test]
fn table_free_nodes_keep_legacy_asset_behavior_even_with_nonzero_cel() {
    let mut document = fixture();
    let scene = document.scenes.get_mut(&SceneId::from_u128(200)).unwrap();
    scene.cel_tables.clear();
    scene.nodes.get_mut(&NodeId::from_u128(ART)).unwrap().properties.insert(
        anim_project::property::PROPERTY_CEL.into(),
        PropertyTrack::new(Some(PropertyValue::Int(5))),
    );
    anim_project::validate_document(&document).expect("legacy document");
    assert_eq!(node(&document, 0).asset, Some(AssetId::from_u128(BASE)));
}

#[test]
fn missing_cel_index_is_refused_before_evaluation() {
    let mut document = fixture();
    let scene = document.scenes.get_mut(&SceneId::from_u128(200)).unwrap();
    scene.nodes.get_mut(&NodeId::from_u128(ART)).unwrap().properties.insert(
        anim_project::property::PROPERTY_CEL.into(),
        PropertyTrack::new(Some(PropertyValue::Int(9))),
    );
    let error = anim_project::validate_document(&document).expect_err("missing cel index");
    assert!(error.to_string().contains("missing index 9"));
}
