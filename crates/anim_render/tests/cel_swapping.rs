use anim_core::{AssetId, FramePos, FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::schema::cel::{CelEntry, CelLocalDelta, CelTable};
use anim_project::schema::face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, OverrideId,
};
use anim_project::{
    AssetKind, AssetManifestEntry, Easing, NodeData, ProjectDocument, PropertyKey,
    PropertyTrack, PropertyValue, SceneData,
};
use anim_render::draw_list::{extract_frame, PreviousFrameState};
use anim_render::face_draw::apply_face_cel;
use anim_render::RenderQuality;
use anim_scene::face_state::PublishedCelOverride;
use anim_scene::SceneEvaluator;
use anim_sim::state::SimulationFrame;
use anim_sim::SimTick;
use std::collections::BTreeMap;

const NODE: u128 = 7;
const BASE: u128 = 10;
const VARIANT: u128 = 11;
const FACE: u128 = 42;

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

fn fixture() -> ProjectDocument {
    let mut document =
        ProjectDocument::with_id(ProjectId::from_u128(100), FrameRate::new(24, 1).unwrap());
    for id in [BASE, VARIANT, FACE] {
        document.assets.insert(asset(id)).unwrap();
    }
    let mut scene = SceneData::new("render cel");
    scene.nodes.insert(
        NodeId::from_u128(NODE),
        NodeData {
            name: "hand".into(),
            parent: None,
            asset: Some(AssetId::from_u128(BASE)),
            properties: [
                (
                    "translation_x".into(),
                    PropertyTrack::new(Some(PropertyValue::Float(1.0))),
                ),
                (
                    "translation_y".into(),
                    PropertyTrack::new(Some(PropertyValue::Float(2.0))),
                ),
                ("scale_x".into(), PropertyTrack::new(Some(PropertyValue::Float(2.0)))),
                ("scale_y".into(), PropertyTrack::new(Some(PropertyValue::Float(3.0)))),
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
        NodeId::from_u128(NODE),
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

fn draw(document: &ProjectDocument, frame: i64) -> anim_render::draw_list::RenderFrame {
    let snapshot = SceneEvaluator::evaluate(
        document,
        SceneId::from_u128(200),
        FramePos::new(frame, Rational::zero()).unwrap(),
    )
    .unwrap();
    let sim = SimulationFrame {
        tick: SimTick(frame),
        particles: Vec::new(),
        bodies: Vec::new(),
        characters: Vec::new(),
        combat: None,
        prop_trails: BTreeMap::new(),
    };
    extract_frame(&snapshot, &sim, &PreviousFrameState::fresh(), RenderQuality::Export)
        .unwrap()
}

#[test]
fn selected_cel_asset_and_transform_reach_one_draw_item() {
    let document = fixture();
    let base = draw(&document, 0);
    let variant = draw(&document, 1);
    assert_eq!(base.items.len(), 1);
    assert_eq!(variant.items.len(), 1);
    assert_eq!(base.items[0].asset, Some(AssetId::from_u128(BASE)));
    assert_eq!(variant.items[0].asset, Some(AssetId::from_u128(VARIANT)));
    assert_ne!(base.items[0].current_transform, variant.items[0].current_transform);
}

#[test]
fn later_face_cel_wins_asset_but_keeps_general_cel_transform() {
    let document = fixture();
    let mut frame = draw(&document, 1);
    let transform = frame.items[0].current_transform;
    let face = PublishedCelOverride {
        at: FramePos::new(1, Rational::zero()).unwrap(),
        target: NodeId::from_u128(NODE),
        record: OverrideId::from_u64(1),
        cel: CelRef("face.png".into()),
        asset: AssetId::from_u128(FACE),
        layer: FaceCelLayer::Full,
        blend: FaceCelBlend::Replace,
        weight: Rational::new(1, 1).unwrap(),
        cull_mask: DeformMask::ALL,
    };
    apply_face_cel(&mut frame, &face, &[]).unwrap();
    assert_eq!(frame.items.len(), 1);
    assert_eq!(frame.items[0].asset, Some(AssetId::from_u128(FACE)));
    assert_eq!(frame.items[0].current_transform, transform);
}
