use std::collections::BTreeMap;

use anim_core::{FramePos, FrameRate, NodeId, ProjectId, Rational, SceneId};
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
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_scene::{SceneError, SceneEvaluator};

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

fn document() -> ProjectDocument {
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
    let control = |x: f64| FfdControlV1 { x: number(x), y: number(0.0) };
    let mut animated_x = number(0.0);
    animated_x.keys.push(PropertyKey {
        time: Rational::zero(),
        value: PropertyValue::Float(0.0),
        easing: Easing::Linear,
    });
    animated_x.keys.push(PropertyKey {
        time: Rational::new(2, 24).unwrap(),
        value: PropertyValue::Float(0.5),
        easing: Easing::Linear,
    });
    let controls = vec![
        control(0.0),
        FfdControlV1 { x: animated_x, y: number(0.0) },
        control(0.0),
        control(0.0),
    ];
    scene.skin_deformations.insert(
        art,
        SkinDeformationV1 {
            version: SKIN_DEFORMATION_VERSION,
            morphs: vec![MorphTargetV1 {
                name: "smile".into(),
                weight: PropertyTrack {
                    default: Some(PropertyValue::Float(0.0)),
                    keys: vec![
                        PropertyKey {
                            time: Rational::zero(),
                            value: PropertyValue::Float(0.0),
                            easing: Easing::Step,
                        },
                        PropertyKey {
                            time: Rational::new(1, 24).unwrap(),
                            value: PropertyValue::Float(1.0),
                            easing: Easing::Step,
                        },
                    ],
                },
                deltas: vec![[0.5, 0.0]; 3],
            }],
            ffd_lattices: vec![FfdLatticeV1 {
                name: "bend".into(),
                bounds: [0.0, 0.0, 1.0, 1.0],
                grid: [2, 2],
                controls,
            }],
        },
    );
    let mut document =
        ProjectDocument::with_id(ProjectId::from_u128(1), FrameRate::new(24, 1).unwrap());
    document.scenes.insert(SceneId::from_u128(SCENE), scene);
    document
}

fn deformation_at(
    document: &ProjectDocument,
    position: FramePos,
) -> anim_scene::snapshot::EvaluatedNode {
    SceneEvaluator::evaluate(document, SceneId::from_u128(SCENE), position)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == NodeId::from_u128(ART))
        .unwrap()
        .clone()
}

#[test]
fn exact_time_resolution_and_snapshot_hash_cover_deformation() {
    let document = document();
    let frame0 = deformation_at(&document, FramePos::zero());
    let frame1 = deformation_at(&document, FramePos::new(1, Rational::zero()).unwrap());
    let half =
        deformation_at(&document, FramePos::new(1, Rational::new(1, 2).unwrap()).unwrap());
    assert_eq!(frame0.deformation.as_ref().unwrap().morph_weights, vec![0.0]);
    assert_eq!(frame1.deformation.as_ref().unwrap().morph_weights, vec![1.0]);
    assert_eq!(half.deformation.as_ref().unwrap().morph_weights, vec![1.0]);
    assert_eq!(frame1.deformation.as_ref().unwrap().ffd_offsets[0][1][0], 0.25);
    assert_eq!(half.deformation.as_ref().unwrap().ffd_offsets[0][1][0], 0.375);

    let first =
        SceneEvaluator::evaluate(&document, SceneId::from_u128(SCENE), FramePos::zero())
            .unwrap();
    let second = SceneEvaluator::evaluate(
        &document,
        SceneId::from_u128(SCENE),
        FramePos::new(1, Rational::zero()).unwrap(),
    )
    .unwrap();
    assert_ne!(
        anim_scene::snapshot_hash(&first).unwrap(),
        anim_scene::snapshot_hash(&second).unwrap()
    );

    let mut legacy = document.clone();
    legacy.scenes.get_mut(&SceneId::from_u128(SCENE)).unwrap().skin_deformations.clear();
    let legacy_snapshot =
        SceneEvaluator::evaluate(&legacy, SceneId::from_u128(SCENE), FramePos::zero())
            .unwrap();
    assert!(legacy_snapshot.nodes.iter().all(|node| node.deformation.is_none()));
    anim_scene::snapshot_hash(&legacy_snapshot).unwrap();
}

#[test]
fn invalid_resolved_weight_is_a_typed_refusal() {
    let mut document = document();
    document
        .scenes
        .get_mut(&SceneId::from_u128(SCENE))
        .unwrap()
        .skin_deformations
        .get_mut(&NodeId::from_u128(ART))
        .unwrap()
        .morphs[0]
        .weight
        .keys[1]
        .value = PropertyValue::Float(2.0);
    let error = SceneEvaluator::evaluate(
        &document,
        SceneId::from_u128(SCENE),
        FramePos::new(1, Rational::zero()).unwrap(),
    )
    .unwrap_err();
    assert!(matches!(error, SceneError::InvalidPropertyKeys(_)));
}
