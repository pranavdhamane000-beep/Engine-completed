use std::collections::BTreeMap;

use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};
use anim_core::{AssetId, FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::property::{
    PROPERTY_CHARACTER_RIG, PROPERTY_PHYSICAL_DEPTH, PROPERTY_TRANSLATION_X, PROPERTY_Z,
};
use anim_project::schema::character::{
    ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
    CHARACTER_SCHEMA_VERSION,
};
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_render::camera::CameraView;
use anim_render::draw_list::{extract_project_frame, PreviousFrameState};
use anim_render::RenderQuality;
use anim_scene::SceneEvaluator;
use anim_sim::stages::character::CharacterFrame;
use anim_sim::state::SimulationFrame;
use anim_sim::SimTick;
use glam::Mat4;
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
    let mut art_b = node(ART_B, "side_art", Some(ROOT_B), Some(501));
    art_b.properties.insert(PROPERTY_Z.into(), float(2.0));
    scene.nodes.insert(NodeId::from_u128(ART_A), art_a);
    scene.nodes.insert(NodeId::from_u128(ART_B), art_b);
    scene.characters.insert(NodeId::from_u128(OWNER), binding(ROOT_A, ART_A, RIG_A));
    scene.character_variants.insert(
        NodeId::from_u128(OWNER),
        BTreeMap::from([(Uuid::from_u128(RIG_B), binding(ROOT_B, ART_B, RIG_B))]),
    );
    doc.scenes.insert(SceneId::from_u128(SCENE), scene);
    doc
}

fn simulation() -> SimulationFrame {
    SimulationFrame {
        tick: SimTick(0),
        particles: Vec::new(),
        bodies: Vec::new(),
        characters: Vec::new(),
        combat: None,
        prop_trails: BTreeMap::new(),
    }
}

fn extract(
    doc: &ProjectDocument,
    frame: i64,
    previous: &PreviousFrameState,
) -> anim_render::RenderFrame {
    let snapshot =
        SceneEvaluator::evaluate_frame(doc, SceneId::from_u128(SCENE), frame).unwrap();
    extract_project_frame(
        doc.scenes.get(&SceneId::from_u128(SCENE)).unwrap(),
        &snapshot,
        &simulation(),
        previous,
        RenderQuality::Preview,
        None,
        false,
    )
    .unwrap()
}

#[test]
fn rig_switch_culls_art_and_invalidates_topology_history() {
    let doc = document();
    let mut previous = PreviousFrameState::fresh();
    let front = extract(&doc, 0, &previous);
    assert!(!front.topology_changed);
    assert!(front.items.iter().any(|item| item.entity == NodeId::from_u128(ART_A)));
    assert!(!front.items.iter().any(|item| item.entity == NodeId::from_u128(ART_B)));
    previous.record_successful_submission(&front, 0);

    let side = extract(&doc, 10, &previous);
    assert!(side.topology_changed);
    assert!(!side.cut);
    assert!(!side.items.iter().any(|item| item.entity == NodeId::from_u128(ART_A)));
    assert!(side.items.iter().any(|item| item.entity == NodeId::from_u128(ART_B)));
    assert!(side.items.iter().all(|item| !item.velocity_valid));
    previous.record_successful_submission(&side, 0);

    let side_again = extract(&doc, 10, &previous);
    assert!(!side_again.topology_changed);
    assert!(side_again.items.iter().all(|item| item.velocity_valid));
}

#[test]
fn perspective_uses_inherited_physical_depth_while_layer_order_uses_z() {
    let doc = document();
    let snapshot =
        SceneEvaluator::evaluate_frame(&doc, SceneId::from_u128(SCENE), 0).unwrap();
    let camera = CameraView {
        view_proj: Mat4::IDENTITY,
        view: Mat4::IDENTITY,
        close_up: false,
        perspective: true,
        optics: None,
    };
    let frame = extract_project_frame(
        doc.scenes.get(&SceneId::from_u128(SCENE)).unwrap(),
        &snapshot,
        &simulation(),
        &PreviousFrameState::fresh(),
        RenderQuality::Preview,
        Some(&camera),
        false,
    )
    .unwrap();
    let art =
        frame.items.iter().find(|item| item.entity == NodeId::from_u128(ART_A)).unwrap();
    assert_eq!(art.current_transform.w_axis.z, -7.0);
    assert_eq!(art.view_depth, -7.0);
    assert_eq!(art.layer_order, anim_render::graph::LAYER_QUANTUM as i32);
}

#[test]
fn active_variant_binding_receives_the_solved_pose() {
    let doc = document();
    let snapshot =
        SceneEvaluator::evaluate_frame(&doc, SceneId::from_u128(SCENE), 10).unwrap();
    let mut sim = simulation();
    sim.characters.push(CharacterFrame {
        owner: NodeId::from_u128(OWNER),
        rig_id: Some(Uuid::from_u128(RIG_B)),
        local_rotations: Vec::new(),
        world_translations: Vec::new(),
        world_affines: vec![(ROOT_B, [0.0, 1.0, 1.0, 20.0, 0.0, 7.0])],
        socket_translations: Vec::new(),
        pins: Vec::new(),
        diagnostic_count: 0,
    });
    let frame = extract_project_frame(
        doc.scenes.get(&SceneId::from_u128(SCENE)).unwrap(),
        &snapshot,
        &sim,
        &PreviousFrameState::fresh(),
        RenderQuality::Preview,
        None,
        false,
    )
    .unwrap();
    let art =
        frame.items.iter().find(|item| item.entity == NodeId::from_u128(ART_B)).unwrap();
    assert_eq!(art.current_transform.w_axis.x, 20.0);
}
