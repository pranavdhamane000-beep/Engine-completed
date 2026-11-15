//! T2.f item 21 (ADR-0022): silent clamping defeats its own rejection.
//!
//! Opacity evaluated with a clamp at the scene layer made the
//! renderer's InvalidOpacity refusal (draw_list.rs) dead code: an
//! authored 1.5 was quietly rewritten to 1.0 long before the renderer
//! could object. Evaluation must REJECT out-of-range authored values.
//! Duplicate key times are a document invariant violation (§13.7);
//! the evaluator returning u = 0 for them hid the corruption —
//! rejection belongs at evaluation, not only at save.

use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_scene::SceneEvaluator;
use std::collections::BTreeMap;

fn doc_with_opacity(track: PropertyTrack) -> (ProjectDocument, SceneId) {
    let mut doc = ProjectDocument::new(FrameRate { num: 24, den: 1 });
    let mut scene = SceneData::new("opacity_truth");
    let mut props = BTreeMap::new();
    props.insert("opacity".to_string(), track);
    scene.nodes.insert(
        NodeId::from_u128(7),
        NodeData { name: "op".into(), parent: None, asset: None, properties: props },
    );
    let scene_id = SceneId::from_u128(0x0BA7_0000_0000_0000_0000_0000_0000_0001);
    doc.scenes.insert(scene_id, scene);
    (doc, scene_id)
}

fn fp(frame: i64) -> FramePos {
    FramePos::new(frame, Rational::zero()).expect("valid frame")
}

#[test]
fn authored_opacity_above_one_is_rejected_not_clamped() {
    let track = PropertyTrack::new(Some(PropertyValue::Float(1.5)));
    let (doc, scene_id) = doc_with_opacity(track);
    let result = SceneEvaluator::evaluate(&doc, scene_id, fp(0));
    assert!(
        matches!(result, Err(anim_scene::SceneError::InvalidOpacity { .. })),
        "an authored opacity of 1.5 must be a typed evaluation refusal, got {result:?} \
         (the pre-fix pipeline clamped it to 1.0, keeping draw_list's InvalidOpacity dead)"
    );
}

#[test]
fn authored_opacity_below_zero_is_rejected_too() {
    let track = PropertyTrack::new(Some(PropertyValue::Float(-0.25)));
    let (doc, scene_id) = doc_with_opacity(track);
    let result = SceneEvaluator::evaluate(&doc, scene_id, fp(0));
    assert!(
        matches!(result, Err(anim_scene::SceneError::InvalidOpacity { .. })),
        "negative authored opacity must be refused, got {result:?}"
    );
}

#[test]
fn in_range_opacity_still_evaluates() {
    let track = PropertyTrack::new(Some(PropertyValue::Float(0.6)));
    let (doc, scene_id) = doc_with_opacity(track);
    let snapshot = SceneEvaluator::evaluate(&doc, scene_id, fp(0)).expect("valid opacity");
    let node =
        snapshot.nodes.iter().find(|n| n.id == NodeId::from_u128(7)).expect("node present");
    assert!((node.opacity - 0.6).abs() < 1e-12, "opacity {}", node.opacity);
}

#[test]
fn duplicate_key_times_are_rejected_at_evaluation() {
    // A document (possibly legacy, possibly hand-edited) whose track
    // carries two keys at the SAME time: the pre-fix evaluator fell
    // back to u = 0 ("defensive"), hiding the corruption; §13.7 makes
    // duplicate times an invariant violation, so evaluation refuses.
    let mut track = PropertyTrack::new(Some(PropertyValue::Float(0.0)));
    track.keys.push(PropertyKey {
        time: Rational::new(1, 24).unwrap(),
        value: PropertyValue::Float(1.0),
        easing: Easing::Linear,
    });
    track.keys.push(PropertyKey {
        time: Rational::new(1, 24).unwrap(), // duplicate time!
        value: PropertyValue::Float(0.0),
        easing: Easing::Linear,
    });
    track.keys.push(PropertyKey {
        time: Rational::new(2, 24).unwrap(),
        value: PropertyValue::Float(0.5),
        easing: Easing::Linear,
    });
    let (doc, scene_id) = doc_with_opacity(track);
    let result = SceneEvaluator::evaluate(&doc, scene_id, fp(1));
    assert!(
        matches!(result, Err(anim_scene::SceneError::InvalidPropertyKeys(_))),
        "duplicate adjacent key times must be a typed evaluation refusal, got {result:?}"
    );
}

/// T2.f item 22: draw_order sorted z.to_bits() AS u64 — IEEE-754
/// bit patterns for NEGATIVE floats order REVERSED and land after all
/// positives, so the editor's draw order put -1 above -2 above +1.
/// Ascending z means exactly that: -2, -1, 0.5, 1.
#[test]
fn draw_order_is_ascending_including_negative_z() {
    use anim_scene::draw_order;
    let mut doc = ProjectDocument::new(FrameRate { num: 24, den: 1 });
    let mut scene = SceneData::new("zorder_truth");
    let zs: [(u128, f64); 4] = [(101, -2.0), (102, 1.0), (103, -1.0), (104, 0.5)];
    for (n, z) in zs {
        let mut props = BTreeMap::new();
        props.insert("z".to_string(), PropertyTrack::new(Some(PropertyValue::Float(z))));
        scene.nodes.insert(
            NodeId::from_u128(n),
            NodeData {
                name: format!("n{n}"),
                parent: None,
                asset: None,
                properties: props,
            },
        );
    }
    let scene_id = SceneId::from_u128(0x0BA7_0000_0000_0000_0000_0000_0000_0002);
    doc.scenes.insert(scene_id, scene);
    let snapshot = SceneEvaluator::evaluate(&doc, scene_id, fp(0)).expect("evaluate");
    let order = draw_order(&snapshot);
    let expect = |n: u128| NodeId::from_u128(n);
    assert_eq!(
        order,
        vec![expect(101), expect(103), expect(104), expect(102)],
        "draw order must be ascending in z over the WHOLE sign range          (raw to_bits ordering put negatives after positives, reversed)"
    );
}
