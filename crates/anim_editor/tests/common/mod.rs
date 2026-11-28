//! Shared WP21 test fixture: one document exercising every dope-sheet
//! row source (authored property, camera-flagged, WP20 action + bake
//! provenance, WP19 face timeline, persisted marker, cut marker).
//!
//! All ids are FIXED (no new_v4) so model digests are stable across
//! builds — the same discipline as anim_test_support scenes.

use anim_actions::{MechanicLibrary, MechanicTemplate};
use anim_core::{FramePos, FrameRate, MechanicInstanceId, NodeId, Rational, SceneId};
use anim_project::property::{Easing, PropertyKey, PropertyTrack, PropertyValue};
use anim_project::schema::{
    Annotation, AnnotationId, AnnotationKind, AnnotationState, AnnotationSubject,
    BakeRecord, ChannelWrite, FaceChannel, FaceChannelId, FaceKeyframe, FaceRig, FaceRigId,
    FaceZone, MarkerId, MarkerOrigin, PhaseMarker,
};
use anim_project::{NodeData, ProjectDocument, SceneData, SceneMarker};
use std::collections::BTreeMap;

pub const SCENE_ID_U128: u128 = 0x2100_0000_0000_0000_0000_0000_0000_0001;
pub const NODE_CAM_U128: u128 = 0x3100_0000_0000_0000_0000_0000_0000_00c1;
pub const NODE_ACT_U128: u128 = 0x3100_0000_0000_0000_0000_0000_0000_00a1;
pub const NODE_PLAIN_U128: u128 = 0x3100_0000_0000_0000_0000_0000_0000_00b1;
pub const INSTANCE_U128: u128 = 0x4100_0000_0000_0000_0000_0000_0000_00f1;

pub fn fp(frame: i64) -> FramePos {
    FramePos::new(frame, Rational::zero()).expect("valid frame pos")
}

/// Frame position with an exact subframe.
pub fn fp_sub(frame: i64, sub_n: i128, sub_d: i128) -> FramePos {
    FramePos::new(frame, Rational::new(sub_n, sub_d).expect("valid subframe"))
        .expect("valid frame pos")
}

pub fn rat(numer: i128, denom: i128) -> Rational {
    Rational::new(numer, denom).expect("valid rational")
}

pub fn walk_template() -> MechanicTemplate {
    let library = MechanicLibrary::builtin();
    library.by_kind(anim_actions::MechanicKind::Walk)[0].clone()
}

/// The fixture document. Validated via the canonical parse path before
/// return — tests never see an invalid document.
pub fn build_document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).expect("24fps"));
    let scene_id = SceneId::from_u128(SCENE_ID_U128);
    let mut scene = SceneData::new("wp21_fixture");

    // Plain animated node: opacity authored, one key off-grid (subframe).
    let mut opacity = PropertyTrack::new(Some(PropertyValue::Float(1.0)));
    opacity.upsert_key(PropertyKey {
        time: rat(0, 1),
        value: PropertyValue::Float(1.0),
        easing: Easing::Linear,
    });
    opacity.upsert_key(PropertyKey {
        // 25 ticks + 1/24 tick at 24 fps = 601/576 s → frame 25, sub 1/24.
        time: rat(601, 576),
        value: PropertyValue::Float(0.5),
        easing: Easing::Step,
    });
    opacity.upsert_key(PropertyKey {
        time: rat(2, 1),
        value: PropertyValue::Float(0.0),
        easing: Easing::Linear,
    });
    scene.nodes.insert(
        NodeId::from_u128(NODE_PLAIN_U128),
        NodeData {
            name: "plain".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::from([("opacity".to_string(), opacity)]),
        },
    );

    // Camera-flagged node.
    let mut cam_default = PropertyTrack::new(Some(PropertyValue::Bool(true)));
    cam_default.upsert_key(PropertyKey {
        time: rat(0, 1),
        value: PropertyValue::Bool(true),
        easing: Easing::Step,
    });
    let mut cam_x = PropertyTrack::new(Some(PropertyValue::Float(0.0)));
    cam_x.upsert_key(PropertyKey {
        time: rat(0, 1),
        value: PropertyValue::Float(0.0),
        easing: Easing::Linear,
    });
    cam_x.upsert_key(PropertyKey {
        time: rat(1, 1),
        value: PropertyValue::Float(10.0),
        easing: Easing::Linear,
    });
    scene.nodes.insert(
        NodeId::from_u128(NODE_CAM_U128),
        NodeData {
            name: "cam1".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::from([
                ("camera".to_string(), cam_default),
                ("translation_x".to_string(), cam_x),
            ]),
        },
    );

    // Action node: the baked channel write (matches the bake record) +
    // one manual adjustment on top (proving generated data stays editable).
    let mut action_spine = PropertyTrack::new(None);
    action_spine.upsert_key(PropertyKey {
        time: rat(1, 4),
        value: PropertyValue::Float(0.25),
        easing: Easing::Linear,
    });
    action_spine.upsert_key(PropertyKey {
        time: rat(1, 2),
        value: PropertyValue::Float(0.75),
        easing: Easing::Linear,
    });
    scene.nodes.insert(
        NodeId::from_u128(NODE_ACT_U128),
        NodeData {
            name: "fighter".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::from([(
                "action.spine.rotation".to_string(),
                action_spine,
            )]),
        },
    );

    // WP20 instance + bake record (provenance for the two action keys).
    let template = walk_template();
    let instance_id = MechanicInstanceId::from_u128(INSTANCE_U128);
    scene.mechanic_instances.insert(
        instance_id,
        anim_project::schema::MechanicInstance {
            id: instance_id,
            character: NodeId::from_u128(NODE_ACT_U128),
            template: template.id,
            template_revision: template.revision,
            params: Vec::new(),
            anchor: fp(4),
            bake_digest: None,
            enabled: true,
            corrections: BTreeMap::new(),
        },
    );
    scene.bake_records.insert(
        instance_id,
        BakeRecord {
            instance: instance_id,
            template: template.id,
            template_revision: template.revision,
            mixer_version: 1,
            root_motion_version: 1,
            digest: anim_assets::ContentHash::parse(&template.compute_hash().to_hex())
                .expect("round-trip hash"),
            keys: vec![
                ChannelWrite {
                    node: NodeId::from_u128(NODE_ACT_U128),
                    property: "action.spine.rotation".into(),
                    time: rat(1, 4),
                    value: PropertyValue::Float(0.25),
                    easing: Easing::Linear,
                    instance: instance_id,
                },
                ChannelWrite {
                    node: NodeId::from_u128(NODE_ACT_U128),
                    property: "action.spine.rotation".into(),
                    time: rat(1, 2),
                    value: PropertyValue::Float(0.75),
                    easing: Easing::Linear,
                    instance: instance_id,
                },
            ],
            root_motion: Vec::new(),
        },
    );

    // Cut marker (WP04 era data) + persisted WP21 manual marker.
    scene.markers.push(SceneMarker {
        name: "cam1".into(),
        at: fp(6),
        kind: anim_project::MarkerKind::Cut,
        rig_override: None,
    });
    scene.timing.markers.insert(
        MarkerId::from_u64(1),
        PhaseMarker {
            id: MarkerId::from_u64(1),
            tick: fp(10),
            label: "contact hold starts".into(),
            origin: MarkerOrigin::Manual,
            instance: None,
        },
    );
    scene.timing.markers.insert(
        MarkerId::from_u64(2),
        PhaseMarker {
            id: MarkerId::from_u64(2),
            tick: fp(12),
            label: "approved strike".into(),
            origin: MarkerOrigin::Generated,
            instance: Some(instance_id),
        },
    );

    // Annotations: one open global note, one dismissed note.
    scene.annotations.items.insert(
        AnnotationId::from_u64(1),
        Annotation {
            id: AnnotationId::from_u64(1),
            tick: rat(1, 2),
            kind: AnnotationKind::Note,
            subject: AnnotationSubject::Global,
            geometry: Vec::new(),
            text: "anticipation reads early".into(),
            state: AnnotationState::Open,
        },
    );
    scene.annotations.items.insert(
        AnnotationId::from_u64(2),
        Annotation {
            id: AnnotationId::from_u64(2),
            tick: rat(1, 1),
            kind: AnnotationKind::Note,
            subject: AnnotationSubject::Global,
            geometry: Vec::new(),
            text: "resolved drag".into(),
            state: AnnotationState::Dismissed,
        },
    );

    doc.scenes.insert(scene_id, scene);

    // WP19 face: two-channel rig + one keyed channel.
    doc.face.rig = Some(FaceRig {
        id: FaceRigId::from_u64(1),
        version: anim_project::schema::FACE_RIG_VERSION,
        channels: vec![
            FaceChannel {
                id: FaceChannelId::from_u8(0),
                name: "brow_inner_up".into(),
                zone: FaceZone::Brows,
                mirror: None,
            },
            FaceChannel {
                id: FaceChannelId::from_u8(1),
                name: "jaw_open".into(),
                zone: FaceZone::Jaw,
                mirror: None,
            },
        ],
        zones: Vec::new(),
        mirrors: Vec::new(),
    });
    doc.face.timeline.keys.push(FaceKeyframe {
        tick: fp(3),
        channel: FaceChannelId::from_u8(0),
        value: 0.8,
        ease: Easing::Step,
    });
    doc.face.timeline.keys.push(FaceKeyframe {
        tick: fp(9),
        channel: FaceChannelId::from_u8(0),
        value: 0.1,
        ease: Easing::Linear,
    });

    // Canonical round trip: serialize (validates) then parse (validates).
    let bytes = anim_project::schema::canonical_json(&doc).expect("fixture is valid");
    anim_project::schema::parse_document(&bytes).expect("fixture reparses")
}

/// Full-window view config over the fixture scene (spans the 2 s key at
/// frame 48 and the walk instance anchored at frame 4).
pub fn fixture_config() -> anim_editor::timing::ViewConfig {
    anim_editor::timing::ViewConfig::full(SceneId::from_u128(SCENE_ID_U128), fp(0), fp(50))
}
