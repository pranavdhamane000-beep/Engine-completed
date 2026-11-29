use std::collections::BTreeMap;

use anim_core::{FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::schema::character::{
    ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
    CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::deformation::{
    FfdControlV1, FfdLatticeV1, MorphTargetV1, SkinDeformationV1, SKIN_DEFORMATION_VERSION,
};
use anim_project::schema::skin::{
    SkinBindingV1, SkinBone, SkinInfluence, SkinVertex, WireMatrix3, SKIN_BINDING_VERSION,
};
use anim_project::{
    canonical_json, parse_document, Easing, NodeData, ProjectDocument, PropertyKey,
    PropertyTrack, PropertyValue, SceneData,
};

const OWNER: u128 = 100;
const ROOT: u128 = 110;
const ART: u128 = 111;
const SCENE: u128 = 200;

fn identity() -> WireMatrix3 {
    WireMatrix3 { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] }
}

fn number(value: f64) -> PropertyTrack {
    PropertyTrack::new(Some(PropertyValue::Float(value)))
}

fn scene() -> SceneData {
    let owner = NodeId::from_u128(OWNER);
    let root = NodeId::from_u128(ROOT);
    let art = NodeId::from_u128(ART);
    let node = |name: &str, parent: Option<NodeId>| NodeData {
        name: name.into(),
        parent,
        asset: None,
        properties: BTreeMap::new(),
    };
    let mut scene = SceneData::new("deformation");
    scene.nodes.insert(owner, node("owner", None));
    scene.nodes.insert(root, node("root", Some(owner)));
    scene.nodes.insert(art, node("art", Some(root)));
    let vertices = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]].map(|bind| SkinVertex {
        bind,
        uv: bind,
        influences: vec![SkinInfluence { bone: root, weight: 1.0 }],
    });
    let skin = SkinBindingV1 {
        version: SKIN_BINDING_VERSION,
        rest_owner: identity(),
        rest_art: identity(),
        bones: vec![SkinBone { bone: root, inverse_bind: identity() }],
        vertices: vertices.into(),
        triangles: vec![[0, 1, 2]],
    };
    scene.characters.insert(
        owner,
        CharacterBinding {
            version: CHARACTER_SCHEMA_VERSION,
            rig_id: owner.0,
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
            sockets: BTreeMap::new(),
            bindings: BTreeMap::from([(art, ArtBinding { bone: root })]),
            skins: BTreeMap::from([(art, skin)]),
            chains: BTreeMap::new(),
            targets: BTreeMap::new(),
            contacts: BTreeMap::new(),
            pelvis_correction_limit_world: 0.0,
            mechanic: None,
            face: None,
        },
    );
    scene
}

fn control(x: f64, y: f64) -> FfdControlV1 {
    FfdControlV1 { x: number(x), y: number(y) }
}

fn deformation() -> SkinDeformationV1 {
    SkinDeformationV1 {
        version: SKIN_DEFORMATION_VERSION,
        morphs: vec![MorphTargetV1 {
            name: "smile".into(),
            weight: PropertyTrack {
                default: Some(PropertyValue::Float(0.0)),
                keys: vec![PropertyKey {
                    time: Rational::new(1, 24).unwrap(),
                    value: PropertyValue::Float(1.0),
                    easing: Easing::Step,
                }],
            },
            deltas: vec![[0.5, 0.0]; 3],
        }],
        ffd_lattices: vec![FfdLatticeV1 {
            name: "bend".into(),
            bounds: [0.0, 0.0, 1.0, 1.0],
            grid: [2, 2],
            controls: vec![
                control(0.0, 0.0),
                control(0.25, 0.0),
                control(0.0, 0.0),
                control(0.0, 0.0),
            ],
        }],
    }
}

#[test]
fn valid_deformation_round_trips_and_legacy_scene_bytes_stay_omitted() {
    let mut scene = scene();
    let legacy = serde_json::to_value(&scene).unwrap();
    assert!(legacy.get("skin_deformations").is_none());
    assert_eq!(scene.counts().tracks, 0);
    scene.skin_deformations.insert(NodeId::from_u128(ART), deformation());
    assert_eq!(scene.counts().tracks, 9);
    anim_project::schema::deformation::validate_skin_deformations(&scene).unwrap();

    let mut document =
        ProjectDocument::with_id(ProjectId::from_u128(1), FrameRate::new(24, 1).unwrap());
    document.scenes.insert(SceneId::from_u128(SCENE), scene.clone());
    let bytes = canonical_json(&document).unwrap();
    let restored = parse_document(&bytes).unwrap();
    assert_eq!(restored.scenes[&SceneId::from_u128(SCENE)], scene);
    let json = serde_json::to_value(&scene).unwrap();
    assert!(json.get("skin_deformations").is_some());
}

#[test]
fn invalid_morph_and_ffd_payloads_are_refused() {
    let mut bad_weight = deformation();
    bad_weight.morphs[0].weight.keys[0].value = PropertyValue::Float(1.5);
    assert!(bad_weight.validate(3).is_err());

    let mut bad_deltas = deformation();
    bad_deltas.morphs[0].deltas.pop();
    assert!(bad_deltas.validate(3).is_err());

    let mut bad_grid = deformation();
    bad_grid.ffd_lattices[0].grid[0] = 1;
    assert!(bad_grid.validate(3).is_err());

    let mut bad_controls = deformation();
    bad_controls.ffd_lattices[0].controls.pop();
    assert!(bad_controls.validate(3).is_err());

    let mut bad_bounds = deformation();
    bad_bounds.ffd_lattices[0].bounds[2] = 0.0;
    assert!(bad_bounds.validate(3).is_err());

    let mut duplicate = deformation();
    duplicate.ffd_lattices[0].name = duplicate.morphs[0].name.clone();
    assert!(duplicate.validate(3).is_err());

    let mut wrong_type = deformation();
    wrong_type.ffd_lattices[0].controls[0].x =
        PropertyTrack::new(Some(PropertyValue::Int(1)));
    assert!(wrong_type.validate(3).is_err());
}

#[test]
fn deformation_requires_a_live_weighted_skin() {
    let mut scene = scene();
    scene.skin_deformations.insert(NodeId::from_u128(999), deformation());
    assert!(anim_project::schema::deformation::validate_skin_deformations(&scene).is_err());
}
