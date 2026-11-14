//! WP21 export overlay isolation (spec §43 integration):
//!
//! "WP06/export ignores all annotations, ghosts, onions and review
//! overlays. Enabling or disabling editor overlays MUST NOT change the
//! final media hash."
//!
//! The proof compares the renderer's OWN input — the evaluated snapshot
//! digest, the canonical event digest and the extracted draw list — for a
//! document as authored and for the same document with every WP21 overlay
//! field stripped. A negative control then shows the comparator is live:
//! an identical-looking edit that DOES belong to the picture is caught.

use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};
use anim_core::{AssetId, FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_export::timing_isolation::{
    has_overlays, media_inputs, strip_overlays, verify_overlay_isolation,
};
use anim_project::property::{Easing, PropertyKey, PropertyTrack, PropertyValue};
use anim_project::schema::{
    Annotation, AnnotationId, AnnotationKind, AnnotationState, AnnotationSubject,
    DrawableGroupId, ExposureMapData, GhostChannelSample, MarkerId, MarkerOrigin,
    PhaseMarker, PoseGhostData, PoseGhostId, TimingPreferences,
};
use anim_project::{NodeData, ProjectDocument, SceneData};

const SCENE_U128: u128 = 0x2121_0000_0000_0000_0000_0000_0000_0001;
const NODE_A_U128: u128 = 0x3121_0000_0000_0000_0000_0000_0000_000a;
const NODE_B_U128: u128 = 0x3121_0000_0000_0000_0000_0000_0000_000b;
const ASSET_A_U128: u128 = 0x4121_0000_0000_0000_0000_0000_0000_0001;
const ASSET_B_U128: u128 = 0x4121_0000_0000_0000_0000_0000_0000_0002;

fn fp(frame: i64) -> FramePos {
    FramePos::new(frame, Rational::zero()).unwrap()
}

fn rat(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn scene_id() -> SceneId {
    SceneId::from_u128(SCENE_U128)
}

fn asset_entry(tag: u8, id: AssetId) -> AssetManifestEntry {
    AssetManifestEntry::new(
        id,
        ContentHash(*blake3::hash(&[tag]).as_bytes()),
        u64::from(tag),
        AssetKind::Image,
        1,
        Vec::new(),
        format!("cel-{tag}"),
    )
    .unwrap()
}

/// A float track keyed on frames 0 and 2 so the world transform actually
/// moves and the draw list changes between frames (the comparator must
/// have real signal to compare, not two empty lists).
fn moving_x(from: f64, to: f64) -> PropertyTrack {
    let mut track = PropertyTrack::new(Some(PropertyValue::Float(from)));
    track.upsert_key(PropertyKey {
        time: rat(0, 1),
        value: PropertyValue::Float(from),
        easing: Easing::Linear,
    });
    track.upsert_key(PropertyKey {
        time: rat(2, 1),
        value: PropertyValue::Float(to),
        easing: Easing::Linear,
    });
    track
}

fn constant(name: &str, value: f64) -> (String, PropertyTrack) {
    let mut track = PropertyTrack::new(Some(PropertyValue::Float(value)));
    track.upsert_key(PropertyKey {
        time: rat(0, 1),
        value: PropertyValue::Float(value),
        easing: Easing::Step,
    });
    (name.to_string(), track)
}

fn visible_track() -> PropertyTrack {
    let mut track = PropertyTrack::new(Some(PropertyValue::Bool(true)));
    track.upsert_key(PropertyKey {
        time: rat(0, 1),
        value: PropertyValue::Bool(true),
        easing: Easing::Step,
    });
    track
}

fn node(
    id: u128,
    name: &str,
    asset: AssetId,
    x_from: f64,
    x_to: f64,
    z: f64,
) -> (NodeId, NodeData) {
    (
        NodeId::from_u128(id),
        NodeData {
            name: name.into(),
            parent: None,
            asset: Some(asset),
            properties: std::collections::BTreeMap::from([
                ("translation_x".to_string(), moving_x(x_from, x_to)),
                constant("translation_y", 0.0),
                constant("z", z),
                ("visible".to_string(), visible_track()),
                ("opacity".to_string(), constant_x(1.0)),
            ]),
        },
    )
}

fn constant_x(value: f64) -> PropertyTrack {
    let mut track = PropertyTrack::new(Some(PropertyValue::Float(value)));
    track.upsert_key(PropertyKey {
        time: rat(0, 1),
        value: PropertyValue::Float(value),
        easing: Easing::Step,
    });
    track
}

fn base_document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    let asset_a = AssetId::from_u128(ASSET_A_U128);
    let asset_b = AssetId::from_u128(ASSET_B_U128);
    doc.assets.insert(asset_entry(1, asset_a)).expect("fresh entry");
    doc.assets.insert(asset_entry(2, asset_b)).expect("fresh entry");
    let mut scene = SceneData::new("isolation");
    scene.nodes.insert(NodeId::from_u128(NODE_A_U128), node_a_data(asset_a));
    scene.nodes.insert(NodeId::from_u128(NODE_B_U128), node_b_data(asset_b));
    doc.scenes.insert(scene_id(), scene);
    parse(&doc)
}

fn node_a_data(asset: AssetId) -> NodeData {
    node(NODE_A_U128, "attacker", asset, -2.0, 2.0, 1.0).1
}

fn node_b_data(asset: AssetId) -> NodeData {
    node(NODE_B_U128, "defender", asset, 1.0, 1.5, 0.0).1
}

fn parse(doc: &ProjectDocument) -> ProjectDocument {
    let bytes = anim_project::schema::canonical_json(doc).expect("fixture is valid");
    anim_project::schema::parse_document(&bytes).expect("fixture reparses")
}

/// Add a representative set of WP21 overlay data: marker, annotation,
/// ghost, exposure schedule and non-default preferences.
fn with_overlays(doc: &ProjectDocument) -> ProjectDocument {
    let mut doc = doc.clone();
    let scene = doc.scenes.get_mut(&scene_id()).unwrap();
    scene.timing.markers.insert(
        MarkerId::from_u64(1),
        PhaseMarker {
            id: MarkerId::from_u64(1),
            tick: fp(1),
            label: "contact".into(),
            origin: MarkerOrigin::Manual,
            instance: None,
        },
    );
    scene.timing.markers.insert(
        MarkerId::from_u64(2),
        PhaseMarker {
            id: MarkerId::from_u64(2),
            tick: fp(2),
            label: "approved follow-through".into(),
            origin: MarkerOrigin::Generated,
            instance: None,
        },
    );
    scene.timing.ghosts.insert(
        PoseGhostId::from_u64(1),
        PoseGhostData {
            id: PoseGhostId::from_u64(1),
            offset: rat(-1, 1),
            mirror_x: true,
            label: "one back".into(),
            captured: vec![GhostChannelSample {
                node: NodeId::from_u128(NODE_A_U128),
                property: "translation_x".into(),
                time: rat(0, 1),
                value: PropertyValue::Float(-2.0),
            }],
        },
    );
    let group = DrawableGroupId(NodeId::from_u128(NODE_A_U128));
    scene.timing.exposures.insert(
        group,
        ExposureMapData {
            group,
            base: fp(0),
            displayed_per_output: 2,
            source_ticks: vec![fp(0), fp(2)],
            overrides: Vec::new(),
        },
    );
    scene.timing.preferences = TimingPreferences {
        xsheet_step: 2,
        onion_before: 4,
        onion_after: 4,
        highlight_generated: false,
    };
    scene.annotations.items.insert(
        AnnotationId::from_u64(1),
        Annotation {
            id: AnnotationId::from_u64(1),
            tick: rat(1, 1),
            kind: AnnotationKind::Arrow,
            subject: AnnotationSubject::Node(NodeId::from_u128(NODE_A_U128)),
            geometry: vec![-1.0, 0.0, 1.0, 0.5],
            text: "arc flattens before contact".into(),
            state: AnnotationState::Open,
        },
    );
    scene.annotations.items.insert(
        AnnotationId::from_u64(2),
        Annotation {
            id: AnnotationId::from_u64(2),
            tick: rat(1, 2),
            kind: AnnotationKind::Note,
            subject: AnnotationSubject::Global,
            geometry: Vec::new(),
            text: "readability check".into(),
            state: AnnotationState::Dismissed,
        },
    );
    parse(&doc)
}

fn window() -> [FramePos; 3] {
    [fp(0), fp(1), fp(2)]
}

#[test]
fn the_fixture_actually_produces_draw_items_that_move() {
    // Without this, every "identical media" assertion below would be
    // vacuous: two empty draw lists always match.
    let doc = base_document();
    let inputs = media_inputs(&doc, scene_id(), &window()).unwrap();
    assert_eq!(inputs.draws.len(), 3);
    assert_eq!(
        inputs.snapshots[0], inputs.snapshots[0],
        "sanity: content-hash equality is reflexive"
    );
    assert_ne!(
        inputs.draws[0], inputs.draws[2],
        "the attacker translates across the window, so the renderer input must change"
    );
    assert_ne!(inputs.snapshots[0], inputs.snapshots[2]);
}

#[test]
fn overlays_change_the_project_digest_but_never_the_media() {
    let plain = base_document();
    let overlaid = with_overlays(&plain);
    assert!(has_overlays(&overlaid), "the fixture carries overlay data");
    assert!(!has_overlays(&plain));

    let report = verify_overlay_isolation(&overlaid, scene_id(), &window()).unwrap();
    assert!(
        report.is_isolated(),
        "overlays leaked into the media: {:?}",
        report.mismatches
    );
    assert!(
        report.overlays_persisted,
        "overlays must be SAVED project data (§43: they survive save/load)"
    );

    // The direct comparison, spelled out.
    let a = media_inputs(&overlaid, scene_id(), &window()).unwrap();
    let b = media_inputs(&strip_overlays(&overlaid), scene_id(), &window()).unwrap();
    assert_eq!(a.snapshots, b.snapshots, "snapshot digests differ");
    assert_eq!(a.events, b.events, "event digests differ");
    assert_eq!(a.draws, b.draws, "draw lists differ");
    assert_ne!(a.project_digest, b.project_digest, "the saved project must differ");
}

#[test]
fn toggling_overlays_on_and_off_repeatedly_is_media_stable() {
    // §43's wording is about ENABLING OR DISABLING overlays: the media hash
    // must not move across any number of toggles.
    let plain = base_document();
    let overlaid = with_overlays(&plain);
    let baseline = media_inputs(&plain, scene_id(), &window()).unwrap();
    for _ in 0..16 {
        let on = media_inputs(&overlaid, scene_id(), &window()).unwrap();
        let off = media_inputs(&strip_overlays(&overlaid), scene_id(), &window()).unwrap();
        assert_eq!(on.snapshots, baseline.snapshots);
        assert_eq!(on.draws, baseline.draws);
        assert_eq!(off.draws, baseline.draws);
        assert_eq!(off.events, baseline.events);
    }
}

#[test]
fn overlays_survive_save_and_reload_without_touching_the_media() {
    let overlaid = with_overlays(&base_document());
    let bytes = anim_project::schema::canonical_json(&overlaid).unwrap();
    let reopened = anim_project::schema::parse_document(&bytes).unwrap();
    assert_eq!(reopened, overlaid, "overlays round-trip through the file");

    let report = verify_overlay_isolation(&reopened, scene_id(), &window()).unwrap();
    assert!(report.is_isolated(), "{:?}", report.mismatches);
    assert_eq!(
        media_inputs(&reopened, scene_id(), &window()).unwrap().draws,
        media_inputs(&overlaid, scene_id(), &window()).unwrap().draws
    );
    // And the project digest is stable across the round trip.
    assert_eq!(
        anim_project::schema::document_hash(&reopened).unwrap(),
        anim_project::schema::document_hash(&overlaid).unwrap()
    );
}

#[test]
fn negative_control_the_comparator_does_catch_a_real_animation_change() {
    // PROOF THAT THE POSITIVE TESTS ABOVE COULD FAIL. An edit of the same
    // size and shape as an overlay edit, but made to a channel the
    // renderer reads, MUST move the measured media. `z` is an animated
    // draw-order property, so changing it changes the picture — and the
    // very same digests the isolation report compares do notice.
    let doc = base_document();
    let mut mutated = doc.clone();
    {
        let scene = mutated.scenes.get_mut(&scene_id()).unwrap();
        let attacker = scene
            .nodes
            .get_mut(&NodeId::from_u128(NODE_A_U128))
            .expect("attacker node present");
        let mut track = PropertyTrack::new(Some(PropertyValue::Float(-1.0)));
        track.upsert_key(PropertyKey {
            time: rat(0, 1),
            value: PropertyValue::Float(-1.0),
            easing: Easing::Step,
        });
        attacker.properties.insert("z".to_string(), track);
    }
    let mutated = parse(&mutated);

    let window = window();
    let before = media_inputs(&doc, scene_id(), &window).unwrap();
    let after = media_inputs(&mutated, scene_id(), &window).unwrap();
    assert_ne!(
        before.draws, after.draws,
        "the comparator is inert — a real draw-order change went unnoticed"
    );
    assert_ne!(before.snapshots, after.snapshots);
    assert_ne!(before.project_digest, after.project_digest);
    // The overlay report itself still says "isolated" for BOTH documents:
    // the change is in both the authored and the stripped projection, so
    // it is correctly attributed to the animation, not to an overlay. This
    // is the scope of the §43 claim, stated explicitly rather than implied.
    assert!(verify_overlay_isolation(&mutated, scene_id(), &window).unwrap().is_isolated());
    // And overlay data added on top of the mutated document stays media
    // inert as well.
    let overlaid_mutated = with_overlays(&mutated);
    let report = verify_overlay_isolation(&overlaid_mutated, scene_id(), &window).unwrap();
    assert!(report.is_isolated(), "{:?}", report.mismatches);
    assert_eq!(
        media_inputs(&overlaid_mutated, scene_id(), &window).unwrap().draws,
        after.draws,
        "adding overlays to an already-changed scene must not change it again"
    );
}

#[test]
fn an_empty_frame_window_is_refused_rather_than_vacuously_passing() {
    let doc = with_overlays(&base_document());
    assert!(verify_overlay_isolation(&doc, scene_id(), &[]).is_err());
    // Unknown scene too.
    assert!(verify_overlay_isolation(&doc, SceneId::from_u128(0x9999), &window()).is_err());
}

#[test]
fn overlay_only_scenes_report_no_overlays_after_stripping() {
    let overlaid = with_overlays(&base_document());
    let stripped = strip_overlays(&overlaid);
    assert!(!has_overlays(&stripped));
    // Stripping is idempotent.
    assert_eq!(strip_overlays(&stripped), stripped);
    // And it touches nothing but the overlay fields.
    let before = overlaid.clone();
    let after = strip_overlays(&before);
    assert_eq!(before.scenes.len(), after.scenes.len());
    for (id, scene) in &after.scenes {
        let original = before.scenes.get(id).unwrap();
        assert_eq!(scene.nodes, original.nodes, "scene {id} nodes changed");
        assert_eq!(scene.tracks, original.tracks);
        assert_eq!(scene.markers, original.markers, "scene CUTS are not overlays");
        assert_eq!(scene.bake_records, original.bake_records);
        assert_eq!(scene.mechanic_instances, original.mechanic_instances);
    }
}
