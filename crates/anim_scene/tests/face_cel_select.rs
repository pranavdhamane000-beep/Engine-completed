//! Slice E1a-2a — an authored close-up cel override resolves, per frame, to
//! artwork that can actually be drawn.
//!
//! The whole point of these tests is that they do it WITHOUT the face solver:
//! ADR-0017 D2 moved authored face data into `anim_project` so that downstream
//! crates never import `anim_character`, spec §18.4 lists `anim_export`'s
//! dependencies and `anim_character` is not among them, and `anim_scene` sits
//! below both. So the range/priority half of WP19's cel rule is pure data over
//! `FaceData.overrides`, and this file is where that is pinned.
//!
//! What is deliberately NOT here: the cel-KEY half ("missing L0 cel key blocks
//! strict export"). A key comes from the solved channel weights, so it belongs
//! with the `anim_sim` face-solve stage that ADR-0017 still defers, and faking it
//! here would produce a strictness flag that never refuses anything real.

use anim_assets::{AssetKind, AssetManifest, AssetManifestEntry, ContentHash};
use anim_core::{AssetId, FramePos, NodeId, Rational};
use anim_project::schema::face_data::FaceData;
use anim_project::schema::face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey, OverrideId,
};
use anim_scene::face_cel_override::{select_covering, CelOverrideError};
use anim_scene::face_state::{
    publish_face_cel, publish_face_cel_to, publish_keyed_face_cel,
    publish_keyed_face_cel_to, CelAssetIndex, FaceCelTarget,
};
use std::collections::BTreeMap;

fn frame(t: f64) -> FramePos {
    FramePos::from_f64(t)
}

fn node(n: u128) -> NodeId {
    NodeId::from_u128(n)
}

fn asset(n: u128) -> AssetId {
    AssetId::from_u128(n)
}

fn record(
    id: u64,
    from: f64,
    to: f64,
    cel: &str,
    key: (u8, u8, u8),
    priority: i16,
) -> FaceCelOverride {
    FaceCelOverride {
        id: OverrideId::from_u64(id),
        range: (frame(from), frame(to)),
        key: FaceKey::simple(key.0, key.1, key.2),
        cel: CelRef(cel.into()),
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask::ALL,
        priority,
    }
}

/// A face with the given records and, when `target` is `Some`, a node to draw
/// them on. The cel library is kept in agreement with the records the way
/// `add_face_cel_override` keeps it, because `FaceData::validate` requires it.
fn face_with(target: Option<NodeId>, records: &[FaceCelOverride]) -> FaceData {
    let mut face = FaceData::new();
    face.target_node = target;
    for r in records {
        face.cels.insert(r.key, r.cel.clone());
        face.insert_override(r.clone());
    }
    assert_eq!(face.validate(), Ok(()), "the test's own face data is not valid");
    face
}

fn entry(id: u128, kind: AssetKind, display_name: &str) -> AssetManifestEntry {
    AssetManifestEntry::new(
        asset(id),
        ContentHash([id as u8; 32]),
        16,
        kind,
        1,
        Vec::new(),
        display_name.to_string(),
    )
    .expect("a manifest entry with no dependencies")
}

fn index_with(entries: &[(u128, AssetKind, &str)]) -> CelAssetIndex {
    let mut manifest = AssetManifest::new();
    for (id, kind, name) in entries {
        manifest.insert(entry(*id, *kind, name)).expect("distinct ids");
    }
    CelAssetIndex::from_manifest(&manifest)
}

#[test]
fn rig_catalog_is_authoritative_for_covering_and_keyed_cels() {
    let cel = CelRef("smile".into());
    let rig = 1;
    let record = record(7, 0.0, 10.0, &cel.0, (1, 1, 0), 0);
    let face = face_with(Some(node(6)), std::slice::from_ref(&record));
    let index =
        index_with(&[(60, AssetKind::Image, "smile"), (61, AssetKind::Image, "side")]);
    let catalog = BTreeMap::from([(cel.clone(), asset(61))]);
    let target = FaceCelTarget { node: Some(node(8)), rig_cels: Some((rig, &catalog)) };
    let at = frame(5.0);
    let covering = publish_face_cel_to(&face, &index, target, at).unwrap().unwrap();
    assert_eq!((covering.asset, covering.target), (asset(61), node(8)));
    assert_eq!(
        publish_keyed_face_cel_to(&face, &index, target, at, record.key).unwrap(),
        Some(covering)
    );
    assert_eq!(publish_face_cel(&face, &index, at).unwrap().unwrap().asset, asset(60));

    let other = BTreeMap::from([(CelRef("blink".into()), asset(61))]);
    let incomplete = FaceCelTarget { rig_cels: Some((rig, &other)), ..target };
    assert_eq!(
        publish_face_cel_to(&face, &index, incomplete, at),
        Err(CelOverrideError::RigCelUnmapped { record: record.id, cel, rig })
    );
}

// ---------------------------------------------------------------- selection --

#[test]
fn nothing_covering_the_frame_selects_nothing() {
    let records = [record(1, 10.0, 20.0, "closeup_mouth", (1, 1, 0), 0)];
    let face = face_with(Some(node(7)), &records);
    for at in [5.0, 25.0] {
        let selected = select_covering(&face.overrides, frame(at))
            .expect("a single record cannot be ambiguous");
        assert!(
            selected.is_none(),
            "frame {at} is outside 10..=20 yet selected {selected:?}"
        );
    }
}

#[test]
fn both_range_ends_are_inclusive() {
    // `FaceCelOverride::covers` closes the range at both ends; the renderer must
    // agree, or a one-frame close-up draws on every frame except its own.
    let records = [record(1, 10.0, 12.0, "closeup_mouth", (1, 1, 0), 0)];
    let face = face_with(Some(node(7)), &records);
    for at in [10.0, 11.0, 12.0] {
        let selected = select_covering(&face.overrides, frame(at)).expect("one record");
        assert!(selected.is_some(), "frame {at} is inside 10..=12 but drew nothing");
    }
    assert!(select_covering(&face.overrides, frame(13.0)).expect("one record").is_none());
}

#[test]
fn the_highest_priority_covering_record_wins() {
    let records = [
        record(1, 0.0, 24.0, "wide", (0, 0, 0), 0),
        record(2, 0.0, 24.0, "closeup", (1, 1, 0), 5),
        record(3, 0.0, 24.0, "insert", (2, 1, 0), 3),
    ];
    let face = face_with(Some(node(7)), &records);
    let selected =
        select_covering(&face.overrides, frame(4.0)).expect("a unique top priority");
    let chosen = selected.expect("three records cover frame 4");
    assert_eq!(chosen.id, OverrideId::from_u64(2), "priority 5 should win; got {chosen:?}");
    assert_eq!(chosen.cel, CelRef("closeup".into()));
}

#[test]
fn two_records_sharing_the_top_priority_are_refused_and_both_are_named() {
    // Spec WP19: "Ambiguous override resolves by priority and stable ID, then
    // reports." Priority is the only discriminator available without the solver,
    // so a tie is not resolvable here - it is REPORTED. Silently picking the
    // lower id would draw one artist's close-up and never tell the other.
    let records = [
        record(11, 0.0, 24.0, "alpha", (0, 0, 0), 7),
        record(9, 0.0, 24.0, "bravo", (1, 0, 0), 7),
        record(10, 0.0, 24.0, "ignored", (2, 0, 0), 1),
    ];
    let face = face_with(Some(node(7)), &records);
    let error = select_covering(&face.overrides, frame(3.0))
        .expect_err("a priority tie must be refused, not resolved by storage order");
    match error {
        CelOverrideError::Ambiguous { at, ids } => {
            assert_eq!(at, frame(3.0), "the refusal names the wrong frame: {at:?}");
            assert_eq!(
                ids,
                vec![OverrideId::from_u64(9), OverrideId::from_u64(11)],
                "the refusal must name exactly the tied records, ascending, and leave \
                 the lower-priority one out"
            );
        }
        other => panic!("refused with {other:?}, expected Ambiguous"),
    }
}

// -------------------------------------------------------------- publication --

#[test]
fn a_covering_override_publishes_its_asset_and_its_mask() {
    let records = [record(1, 10.0, 20.0, "closeup_mouth", (1, 1, 0), 0)];
    let face = face_with(Some(node(7)), &records);
    let index = index_with(&[(41, AssetKind::Image, "closeup_mouth")]);
    let published = publish_face_cel(&face, &index, frame(15.0))
        .expect("a resolvable override on a known node")
        .expect("frame 15 is covered");
    assert_eq!(published.asset, asset(41), "the cel name resolved to the wrong asset");
    assert_eq!(published.target, node(7), "the override must land on the authored node");
    assert_eq!(published.record, OverrideId::from_u64(1));
    assert_eq!(
        published.cull_mask,
        DeformMask::ALL,
        "the cull mask is the field ADR-0028 stored this record for; publishing must not drop it"
    );
    assert_eq!(published.layer, FaceCelLayer::Mouth);
    assert_eq!(published.at, frame(15.0));
    assert_eq!(published.weight, Rational::new(1, 1).unwrap());

    // And outside the range there is nothing to publish - not an error.
    assert!(
        publish_face_cel(&face, &index, frame(21.0)).expect("no candidate").is_none(),
        "frame 21 is outside the authored range"
    );
}

#[test]
fn fade_range_is_exact() {
    let r = |num, den| Rational::new(num, den).unwrap();
    let mut fade = record(1, 10.0, 18.0, "closeup_mouth", (1, 1, 0), 7);
    fade.blend = FaceCelBlend::CrossFade { frames: r(2, 1) };
    let index = index_with(&[(41, AssetKind::Image, "closeup_mouth")]);
    let face = face_with(Some(node(7)), std::slice::from_ref(&fade));
    let check = |face: &FaceData, at, expected| {
        let legacy = publish_face_cel(face, &index, at).unwrap().unwrap();
        let keyed = publish_keyed_face_cel(face, &index, at, fade.key).unwrap().unwrap();
        assert_eq!(legacy, keyed);
        assert_eq!(keyed.at, at);
        assert_eq!(keyed.weight, expected, "sample {at:?}");
    };
    // The first call seeks to a subframe without visiting the start or prior
    // samples. The ramp is two project frames, independent of seconds or FPS.
    let direct = FramePos::new(11, r(1, 2)).unwrap();
    check(&face, direct, r(3, 4));
    let half_units = [0, 1, 2, 2, 2, 2, 2, 1, 0];
    for (i, weight) in half_units.into_iter().enumerate() {
        check(&face, FramePos::new(10 + i as i64, Rational::zero()).unwrap(), r(weight, 2));
    }
    check(&face, direct, r(3, 4));
    assert!(publish_face_cel(&face, &index, frame(18.5)).unwrap().is_none());

    let mut short = fade.clone();
    short.range =
        (FramePos::new(20, r(1, 4)).unwrap(), FramePos::new(21, r(1, 4)).unwrap());
    let short = face_with(Some(node(7)), &[short]);
    check(&short, FramePos::new(20, r(3, 4)).unwrap(), r(1, 4));

    let mut replace = fade.clone();
    replace.range = (direct, direct);
    replace.blend = FaceCelBlend::Replace;
    check(&face_with(Some(node(7)), &[replace]), direct, r(1, 1));
}

#[test]
fn fade_distinguishes_subframes_beyond_floating_point_precision() {
    let whole = 1i64 << 54;
    let denominator = i128::MAX;
    let at = |frame, top| {
        FramePos::new(frame, Rational::new(top, denominator).unwrap()).unwrap()
    };
    let mut fade = record(1, 0.0, 1.0, "closeup_mouth", (1, 1, 0), 7);
    fade.range = (at(whole, 1), at(whole + 4, 1));
    fade.blend = FaceCelBlend::CrossFade { frames: Rational::new(3, denominator).unwrap() };
    let face = face_with(Some(node(7)), &[fade]);
    let index = index_with(&[(41, AssetKind::Image, "closeup_mouth")]);
    assert!(publish_face_cel(&face, &index, at(whole, 0)).unwrap().is_none());
    let published = publish_face_cel(&face, &index, at(whole, 2)).unwrap().unwrap();
    assert_eq!(published.weight, Rational::new(1, 3).unwrap());
    assert!(publish_face_cel(&face, &index, at(whole + 4, 2)).unwrap().is_none());
}

#[test]
fn fade_start_still_selects_by_priority_and_refuses_missing_or_ambiguous_cels() {
    let mut fade = record(1, 10.0, 18.0, "missing_cel", (1, 1, 0), 7);
    fade.blend = FaceCelBlend::CrossFade { frames: Rational::new(2, 1).unwrap() };
    let lower = record(2, 10.0, 18.0, "valid_cel", (2, 1, 0), 1);
    let index = index_with(&[(41, AssetKind::Image, "valid_cel")]);
    let at = frame(10.0);
    let choose = |face: &FaceData| {
        [
            publish_face_cel(face, &index, at),
            publish_keyed_face_cel(face, &index, at, fade.key),
        ]
    };
    for result in choose(&face_with(Some(node(7)), &[fade.clone(), lower])) {
        assert!(matches!(
            result,
            Err(CelOverrideError::CelUnresolved { record: OverrideId(1), .. })
        ));
    }
    let mut tied = fade.clone();
    tied.id = OverrideId(3);
    for result in choose(&face_with(Some(node(7)), &[fade.clone(), tied])) {
        assert_eq!(
            result,
            Err(CelOverrideError::Ambiguous { at, ids: vec![fade.id, OverrideId(3)] })
        );
    }
}

#[test]
fn no_overrides_at_all_is_the_untouched_path() {
    // Every existing fixture lands here. It must be an ordinary None, because a
    // project with no close-ups cannot be made an error without moving the
    // acceptance corpus.
    let face = FaceData::new();
    let index = index_with(&[(41, AssetKind::Image, "anything")]);
    assert!(publish_face_cel(&face, &index, frame(0.0)).expect("empty face").is_none());
}

#[test]
fn an_override_naming_a_missing_asset_is_refused_by_name() {
    let records = [record(1, 0.0, 24.0, "closeup_mouth", (1, 1, 0), 0)];
    let face = face_with(Some(node(7)), &records);
    let index = index_with(&[(41, AssetKind::Image, "something_else")]);
    let error = publish_face_cel(&face, &index, frame(3.0))
        .expect_err("a cel with no asset cannot be drawn");
    match error {
        CelOverrideError::CelUnresolved { record, cel } => {
            assert_eq!(record, OverrideId::from_u64(1));
            assert_eq!(
                cel,
                CelRef("closeup_mouth".into()),
                "the refusal must name the cel: {cel:?}"
            );
        }
        other => panic!("refused with {other:?}, expected CelUnresolved"),
    }
}

#[test]
fn two_assets_sharing_a_cel_name_are_refused_with_both_ids() {
    // `display_name` is documented as display metadata with no uniqueness
    // guarantee, so resolving a CelRef through it is only safe because a
    // collision refuses. Without this branch the draw would silently pick one.
    let records = [record(1, 0.0, 24.0, "face", (1, 1, 0), 0)];
    let face = face_with(Some(node(7)), &records);
    let index =
        index_with(&[(50, AssetKind::Image, "face"), (49, AssetKind::Image, "face")]);
    let error = publish_face_cel(&face, &index, frame(3.0))
        .expect_err("an ambiguous name must refuse the export");
    match error {
        CelOverrideError::CelNameCollision { cel, ids } => {
            assert_eq!(cel, CelRef("face".into()));
            assert_eq!(
                ids,
                vec![asset(49), asset(50)],
                "the refusal must name both candidates, ascending, so the author can fix one"
            );
        }
        other => panic!("refused with {other:?}, expected CelNameCollision"),
    }
}

#[test]
fn a_cel_that_resolves_to_audio_is_refused_as_not_an_image() {
    // The slice-E0 atlas only packs Image assets. A cel name that happens to
    // match an imported WAV would otherwise resolve, upload nothing, and draw
    // the fallback texel - a silent blank face in the close-up.
    let records = [record(1, 0.0, 24.0, "footstep", (1, 1, 0), 0)];
    let face = face_with(Some(node(7)), &records);
    let index = index_with(&[(60, AssetKind::Audio, "footstep")]);
    let error = publish_face_cel(&face, &index, frame(3.0))
        .expect_err("an audio asset is not artwork");
    match error {
        CelOverrideError::CelNotImage { cel, asset, kind } => {
            assert_eq!(cel, CelRef("footstep".into()));
            assert_eq!(asset, asset_of(60));
            assert_eq!(kind, AssetKind::Audio, "the refusal must echo the kind it found");
        }
        other => panic!("refused with {other:?}, expected CelNotImage"),
    }
}

fn asset_of(n: u128) -> AssetId {
    asset(n)
}

#[test]
fn an_override_without_a_target_node_is_refused_rather_than_dropped() {
    // The pre-E1a-2 model could not express which node a close-up belongs to, so
    // this is the state every document written before this slice is in: a record
    // exists and nothing can draw it. That is a refusal, not a no-op - a no-op is
    // how an authored shot silently loses its art.
    let records = [record(1, 0.0, 24.0, "closeup_mouth", (1, 1, 0), 0)];
    let face = face_with(None, &records);
    let index = index_with(&[(41, AssetKind::Image, "closeup_mouth")]);
    let error = publish_face_cel(&face, &index, frame(3.0))
        .expect_err("a cel with no node has nowhere to draw");
    match error {
        CelOverrideError::NoTargetNode { record } => {
            assert_eq!(record, OverrideId::from_u64(1), "the refusal must name the record");
        }
        other => panic!("refused with {other:?}, expected NoTargetNode"),
    }
}

#[test]
fn a_record_outside_the_range_needs_no_target_node() {
    // The refusal above must be frame-scoped: a document whose close-up starts at
    // frame 100 exports frames 0..50 legitimately without one.
    let records = [record(1, 100.0, 120.0, "closeup_mouth", (1, 1, 0), 0)];
    let face = face_with(None, &records);
    let index = index_with(&[(41, AssetKind::Image, "closeup_mouth")]);
    assert!(publish_face_cel(&face, &index, frame(10.0))
        .expect("nothing covered")
        .is_none());
}
