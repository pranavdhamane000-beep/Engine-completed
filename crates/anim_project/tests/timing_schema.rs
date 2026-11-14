//! WP21 repair coverage (spec §43): scene-level timing sections must be
//! validated at the SAME strictness the command layer applies — a
//! document that `ReexposeRange` refuses must also fail schema
//! validation, or hand-edited/inherited data can persist a schedule no
//! tool can address.

use anim_core::{FramePos, NodeId, Rational, SceneId};
use anim_project::schema::timing::{DrawableGroupId, ExposureMapData};
use anim_project::schema::validate_document;
use anim_project::{ProjectDocument, SceneData};

fn rat(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn fp(frame: i64) -> FramePos {
    FramePos::new(frame, Rational::zero()).unwrap()
}

#[test]
fn exposure_map_keyed_under_a_different_group_is_invalid() {
    let mut doc = ProjectDocument::new(anim_core::FrameRate::new(24, 1).unwrap());
    let scene_id = SceneId::from_u128(1);
    let mut scene = SceneData::new("s");
    let node_a = NodeId::from_u128(0xA1);
    let node_b = NodeId::from_u128(0xB2);
    for n in [node_a, node_b] {
        scene.nodes.insert(
            n,
            anim_project::NodeData {
                name: format!("node_{n}"),
                parent: None,
                asset: None,
                properties: Default::default(),
            },
        );
    }
    // The map claims group B but is keyed under A — exactly the shape
    // `reexpose_range` refuses. Schema validation must refuse it too.
    scene.timing.exposures.insert(
        DrawableGroupId(node_a),
        ExposureMapData {
            group: DrawableGroupId(node_b),
            base: fp(0),
            displayed_per_output: 1,
            source_ticks: vec![fp(0)],
            overrides: Vec::new(),
        },
    );
    doc.scenes.insert(scene_id, scene);
    let err = validate_document(&doc)
        .expect_err("key/group mismatch must fail validation (reexpose_range refuses it)");
    let msg = err.to_string();
    assert!(
        msg.contains("disagrees"),
        "validation error must name the key/group disagreement, got: {msg}"
    );
}

#[test]
fn matching_exposure_map_key_and_group_stay_valid() {
    let mut doc = ProjectDocument::new(anim_core::FrameRate::new(24, 1).unwrap());
    let scene_id = SceneId::from_u128(1);
    let mut scene = SceneData::new("s");
    let node_a = NodeId::from_u128(0xA1);
    scene.nodes.insert(
        node_a,
        anim_project::NodeData {
            name: "hero".into(),
            parent: None,
            asset: None,
            properties: Default::default(),
        },
    );
    scene.timing.exposures.insert(
        DrawableGroupId(node_a),
        ExposureMapData {
            group: DrawableGroupId(node_a),
            base: fp(0),
            displayed_per_output: 1,
            source_ticks: vec![fp(0)],
            overrides: Vec::new(),
        },
    );
    doc.scenes.insert(scene_id, scene);
    validate_document(&doc).expect("aligned key/group document must validate");
}
