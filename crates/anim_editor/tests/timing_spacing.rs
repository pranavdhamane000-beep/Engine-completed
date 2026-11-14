//! WP21 chunk 3 validation (spec §43): spacing charts, derivative
//! measurement, curve views, exposure conversions (ones/twos/threes),
//! onion skinning and pose ghosts.

mod common;

use anim_core::{FramePos, NodeId, Rational, SceneId};
use anim_editor::timing::{
    back_to_ones, capture_ghost, curve_views, detect_holds, detect_redundant_holds,
    differentiate, displayed_source, first_difference, ghost_views, max_abs,
    measure_derivatives, measure_row_spacing, measure_spacing, onion_skin, sample_row,
    second_difference, to_cadence, try_measure_spacing, Cadence, ChannelRole, CurveView,
    DerivativeKind, GhostCapture, SpacingDiagnostic, TimingError, XSheetView,
};
use anim_project::property::{Easing, PropertyKey, PropertyTrack, PropertyValue};
use anim_project::schema::timing::DrawableGroupId;
use anim_project::{NodeData, ProjectDocument, SceneData};
use common::*;

const CAM: u128 = NODE_CAM_U128;

fn scene_id() -> SceneId {
    SceneId::from_u128(SCENE_ID_U128)
}

fn plain_node() -> NodeId {
    NodeId::from_u128(NODE_PLAIN_U128)
}

fn rate() -> anim_core::FrameRate {
    anim_core::FrameRate::new(24, 1).unwrap()
}

fn row_by_name(
    model: &anim_editor::timing::DopeSheetModel,
    name: &str,
) -> anim_editor::timing::KeyRow {
    model.rows.iter().find(|r| r.name == name).expect("row present").clone()
}

/// A fixture where the plain node's opacity is keyed on whole frames at
/// 1-frame spacing, so spacing/exposure arithmetic is checkable by hand.
fn metronome_document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(rate());
    let mut scene = SceneData::new("metronome");
    let mut track = PropertyTrack::new(None);
    // 6 keys, one per FRAME at 24 fps (so time = frame/24 s), values 0.0..1.0.
    for frame in 0..6i64 {
        let time = Rational::new(frame as i128, 24).unwrap();
        track.upsert_key(PropertyKey {
            time,
            value: PropertyValue::Float(frame as f64 * 0.2),
            easing: if frame == 2 { Easing::Step } else { Easing::Linear },
        });
    }
    scene.nodes.insert(
        plain_node(),
        NodeData {
            name: "tick".into(),
            parent: None,
            asset: None,
            properties: std::collections::BTreeMap::from([("opacity".to_string(), track)]),
        },
    );
    doc.scenes.insert(scene_id(), scene);
    let bytes = anim_project::schema::canonical_json(&doc).unwrap();
    anim_project::schema::parse_document(&bytes).unwrap()
}

fn metronome_model(
    document: &ProjectDocument,
) -> std::sync::Arc<anim_editor::timing::DopeSheetModel> {
    let config = anim_editor::timing::ViewConfig::full(scene_id(), fp(0), fp(10));
    anim_editor::timing::derive_dope_sheet(document, document.revision(), &config).unwrap()
}

// ------------------------------------------------------------- spacing

#[test]
fn spacing_reports_raw_exact_frame_distances() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let chart = measure_row_spacing(&row, rate());
    assert_eq!(chart.row, row.id);
    assert_eq!(chart.gaps.len(), 5);
    assert!(
        chart.gaps.iter().all(|g| g.frames == Rational::new(1, 1).unwrap()),
        "one frame between every key"
    );
    assert_eq!(chart.min_frames, chart.max_frames);
    assert_eq!(chart.mean_frames, Rational::new(1, 1).ok());
    assert!(chart.uniform, "even spacing is reported as uniform");
    assert!(chart.diagnostics.is_empty());
    // Raw values, not normalized ones.
    assert_eq!(chart.gaps[0].frames.to_f64(), 1.0);
}

#[test]
fn spacing_shuffles_to_the_same_chart_and_subframe_gaps_are_exact() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let row = row_by_name(&model, "opacity");
    let forward = measure_spacing(&row.keys, rate());
    let mut shuffled = row.keys.clone();
    shuffled.reverse();
    let backward = measure_spacing(&shuffled, rate());
    assert_eq!(forward.gaps, backward.gaps, "spacing is input-order agnostic");
    // 0 → 601/576 s is 601/24 frames; 601/576 → 2 s is 4775/576*24/24...
    assert_eq!(forward.gaps[0].frames, Rational::new(601, 24).unwrap());
    assert_eq!(forward.gaps[1].frames, Rational::new(551, 24).unwrap());
    assert_eq!(forward.gaps[0].whole_frames, 25, "25.0416 ticks floors to 25");
    assert!(!forward.uniform);
}

#[test]
fn one_key_reports_insufficient_samples_instead_of_extrapolating() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    // The face row has two keys; the camera default row has one key.
    let camera = row_by_name(&model, "camera");
    assert_eq!(camera.keys.len(), 1);
    let chart = measure_row_spacing(&camera, rate());
    assert!(chart.gaps.is_empty());
    assert_eq!(
        chart.diagnostics,
        vec![SpacingDiagnostic::TooFewKeys { keys: 1 }],
        "the spec asks for a diagnostic, never an extrapolated chart"
    );
    let err = try_measure_spacing(&camera.keys, rate()).unwrap_err();
    assert_eq!(err, TimingError::InsufficientSamples(1, 2));
    // The measurement is read-only: re-deriving the same views over the
    // same document yields byte-identical results.
    let hash_before = anim_project::schema::document_hash(&document).unwrap();
    let again = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &anim_editor::timing::ViewConfig::full(scene_id(), fp(0), fp(50)),
    )
    .unwrap();
    let camera_again = row_by_name(&again, "camera");
    assert_eq!(
        measure_row_spacing(&camera_again, rate()),
        measure_row_spacing(&camera, rate()),
        "spacing is a pure function of the document"
    );
    assert_eq!(
        anim_project::schema::document_hash(&document).unwrap(),
        hash_before,
        "measuring never changed the document"
    );
}

#[test]
fn stepped_keys_mark_holds_in_the_spacing_chart() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let chart = measure_row_spacing(&row, rate());
    // The key at frame 2 was authored Step.
    assert!(chart.gaps[2].hold, "the Step key's outgoing gap is a hold");
    assert!(!chart.gaps[0].hold && !chart.gaps[1].hold);
    assert!(!chart.gaps[3].hold);
}

// --------------------------------------------------------- derivatives

#[test]
fn velocity_and_acceleration_are_differences_of_adjacent_samples() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let position = sample_row(&document, scene_id(), &row, fp(0), fp(4)).unwrap();
    assert_eq!(position.samples.len(), 5);
    // Frames 0..4 with Linear/Step easing: exact key values on the frames.
    let values: Vec<Option<f64>> = position.values.clone();
    assert_eq!(values[0], Some(0.0));
    assert_eq!(values[1], Some(0.2));
    assert_eq!(values[4], Some(0.8), "linear ramp between keyed frames");

    let velocity = differentiate(&position, DerivativeKind::Velocity).unwrap();
    assert_eq!(velocity.values.len(), 4, "n samples produce n-1 velocities");
    let expected = first_difference(&values);
    assert_eq!(velocity.values, expected);
    assert_eq!(velocity.kind, DerivativeKind::Velocity);
    // The derived series aligns to the interval END frame.
    assert_eq!(velocity.samples[0].frame, fp(1));

    let acceleration = differentiate(&position, DerivativeKind::Acceleration).unwrap();
    assert_eq!(acceleration.values.len(), 3);
    assert_eq!(acceleration.values, second_difference(&values));
    assert_eq!(acceleration.samples[0].frame, fp(2));
}

#[test]
fn a_step_key_produces_zero_velocity_across_its_hold() {
    // A dedicated fixture so the hold spans several frames:
    // frame 0 (0.0 Linear) → frame 2 (0.4 STEP) → frame 5 (0.6 Linear).
    let mut doc = ProjectDocument::new(rate());
    let mut scene = SceneData::new("hold");
    let mut track = PropertyTrack::new(None);
    for (frame, value, easing) in
        [(0i64, 0.0, Easing::Linear), (2, 0.4, Easing::Step), (5, 0.6, Easing::Linear)]
    {
        track.upsert_key(PropertyKey {
            time: Rational::new(frame as i128, 24).unwrap(),
            value: PropertyValue::Float(value),
            easing,
        });
    }
    scene.nodes.insert(
        plain_node(),
        NodeData {
            name: "h".into(),
            parent: None,
            asset: None,
            properties: std::collections::BTreeMap::from([("opacity".to_string(), track)]),
        },
    );
    doc.scenes.insert(scene_id(), scene);
    let document = anim_project::schema::parse_document(
        &anim_project::schema::canonical_json(&doc).unwrap(),
    )
    .unwrap();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");

    // Frames 2, 3 and 4 all show the SAME authored pose: that is the hold.
    let position = sample_row(&document, scene_id(), &row, fp(2), fp(4)).unwrap();
    assert_eq!(position.values, vec![Some(0.4), Some(0.4), Some(0.4)]);
    let velocity = differentiate(&position, DerivativeKind::Velocity).unwrap();
    assert_eq!(velocity.values, vec![Some(0.0), Some(0.0)], "a hold has no velocity");
    // Frame 5 introduces the next pose, so velocity resumes there.
    let across = sample_row(&document, scene_id(), &row, fp(4), fp(5)).unwrap();
    let resumed = differentiate(&across, DerivativeKind::Velocity).unwrap();
    assert_eq!(resumed.values.len(), 1);
    assert!(
        resumed.values[0].unwrap() > 0.19,
        "the pose change registers: {:?}",
        resumed.values
    );
}

#[test]
fn a_single_sample_window_is_refused_for_velocity() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let position = sample_row(&document, scene_id(), &row, fp(0), fp(0)).unwrap();
    let err = differentiate(&position, DerivativeKind::Velocity).unwrap_err();
    assert!(matches!(err, TimingError::InsufficientSamples(1, 2)));
    let err = differentiate(&position, DerivativeKind::Acceleration).unwrap_err();
    assert!(matches!(err, TimingError::InsufficientSamples(1, 3)));
}

#[test]
fn a_bool_channel_gaps_instead_of_poisoning_the_series() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    // The camera flag track carries Bool(true) — not a measurable quantity.
    let camera = row_by_name(&model, "camera");
    let series = sample_row(&document, scene_id(), &camera, fp(0), fp(3)).unwrap();
    assert_eq!(series.samples.len(), 4);
    assert!(
        series.values.iter().all(Option::is_none),
        "no numeric value is invented for a Bool channel"
    );
    assert_eq!(series.gaps(), vec![0, 1, 2, 3]);
    assert_eq!(series.diagnostics.len(), 1, "reported once, not per frame");
    assert_eq!(
        series.diagnostics[0],
        anim_editor::timing::SampleDiagnostic::NonNumericChannel {
            property: "camera".into()
        }
    );
    // Differentiating a fully gapped series refuses rather than drawing zero.
    let err = differentiate(&series, DerivativeKind::Velocity).unwrap_err();
    assert!(matches!(err, TimingError::InsufficientSamples(_, _)));
}

#[test]
fn face_rows_report_no_evaluable_track_rather_than_a_fake_one() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let face = model.rows.iter().find(|r| r.channel.role == ChannelRole::Face).unwrap();
    let series = sample_row(&document, scene_id(), face, fp(0), fp(2)).unwrap();
    assert!(series.samples.is_empty() && series.values.is_empty());
    assert!(series.diagnostics.iter().any(|d| matches!(
        d,
        anim_editor::timing::SampleDiagnostic::EvaluationFailed { reason, .. }
            if reason.contains("face solver")
    )));
}

#[test]
fn normalization_is_display_only_and_raw_values_survive() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let series = measure_derivatives(
        &document,
        scene_id(),
        &row,
        fp(0),
        fp(5),
        DerivativeKind::Position,
    )
    .unwrap();
    let raw_before = series.values.clone();
    let view = CurveView::from_series(&series);
    assert_eq!(series.values, raw_before, "building a view never mutates the series");
    assert_eq!(view.scale, max_abs(&raw_before));
    assert_eq!(view.raw_min, Some(0.0));
    assert_eq!(view.raw_max, Some(1.0));
    assert_eq!(view.points[5].raw, Some(1.0), "raw value kept for the report");
    assert_eq!(view.points[5].normalized, Some(1.0));
    assert_eq!(view.points[2].normalized, Some(0.4), "raw / max for the panel");
    assert!(view.gaps.is_empty());
}

#[test]
fn curve_views_report_unmeasurable_rows_instead_of_drawing_them_flat() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let views =
        curve_views(&document, scene_id(), &model, fp(0), fp(5), DerivativeKind::Velocity);
    assert!(!views.is_empty());
    let face_entries: Vec<_> =
        views.iter().filter(|(view, _)| view.property.starts_with("face.")).collect();
    assert!(!face_entries.is_empty(), "the fixture has a keyed face channel");
    for (view, _) in &face_entries {
        assert!(view.is_empty(), "a face row yields NO curve rather than a fabricated one");
    }
    // Numeric rows still produce real, raw-valued curves.
    let opacity = views
        .iter()
        .find(|(view, _)| view.property == "opacity")
        .expect("opacity row present");
    assert!(!opacity.0.points.is_empty());
    assert!(opacity.0.points.iter().all(|p| p.raw.is_some()));
}

// ------------------------------------------------------------ exposure

#[test]
fn hold_detection_reports_the_stayed_pose_and_its_length() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let runs = detect_holds(&row);
    assert_eq!(runs.len(), 1, "only the frame-2 key is Step");
    assert_eq!(runs[0].start, fp(2));
    assert_eq!(runs[0].end, fp(2), "the hold ends where the next exposure begins");
    assert_eq!(runs[0].frames, 1);
    assert_eq!(runs[0].key, row.keys[2].key);
}

#[test]
fn ones_to_twos_selects_authored_poses_and_records_dropped_frames() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let report = to_cadence(&row, fp(0), fp(5), Cadence::Twos).unwrap();
    assert_eq!(report.from, Cadence::Ones);
    assert_eq!(report.to, Cadence::Twos);
    assert_eq!(report.map.displayed_per_output, 2);
    // Kept exposures: the even frames that host an authored pose.
    let kept: Vec<i64> = report.map.source_ticks.iter().map(|f| f.frame()).collect();
    assert_eq!(kept, vec![0, 2, 4]);
    // Dropped: the odd authored frames whose pose is no longer exposed.
    let dropped: Vec<i64> = report.dropped.iter().map(|f| f.frame()).collect();
    assert_eq!(dropped, vec![1, 3, 5], "every dropped frame is named");
    assert!(!report.requires_animator_approval, "twos need no new poses");
    report.map.validate().unwrap();

    // Threes over the same row: only frames that HOST a pose change become
    // exposures; the frames past the last key add nothing.
    let threes = to_cadence(&row, fp(0), fp(8), Cadence::Threes).unwrap();
    let kept_three: Vec<i64> = threes.map.source_ticks.iter().map(|f| f.frame()).collect();
    assert_eq!(kept_three, vec![0, 3]);
    let dropped_three: Vec<i64> = threes.dropped.iter().map(|f| f.frame()).collect();
    assert_eq!(
        dropped_three,
        vec![1, 2, 4, 5],
        "every skipped pose change is named, none silently lost"
    );
}

/// A row authored on TWOS: poses exist on even frames only, with linear
/// interpolation between them. Converting it to ones genuinely needs new
/// poses, which is the case §43 forbids inventing.
fn sparse_document() -> ProjectDocument {
    let mut doc = ProjectDocument::new(rate());
    let mut scene = SceneData::new("sparse");
    let mut track = PropertyTrack::new(None);
    for frame in [0i64, 2, 4, 6] {
        track.upsert_key(PropertyKey {
            time: Rational::new(frame as i128, 24).unwrap(),
            value: PropertyValue::Float(frame as f64 * 0.1),
            easing: Easing::Linear,
        });
    }
    scene.nodes.insert(
        plain_node(),
        NodeData {
            name: "s".into(),
            parent: None,
            asset: None,
            properties: std::collections::BTreeMap::from([("opacity".to_string(), track)]),
        },
    );
    doc.scenes.insert(scene_id(), scene);
    anim_project::schema::parse_document(
        &anim_project::schema::canonical_json(&doc).unwrap(),
    )
    .unwrap()
}

#[test]
fn converting_twos_to_ones_never_invents_a_pose() {
    let document = sparse_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    // The row is already on twos, so the schedule needs no dropped frames.
    let twos = to_cadence(&row, fp(0), fp(6), Cadence::Twos).unwrap();
    let kept: Vec<i64> = twos.map.source_ticks.iter().map(|f| f.frame()).collect();
    assert_eq!(kept, vec![0, 2, 4, 6]);
    assert!(twos.dropped.is_empty());

    let back = back_to_ones(&row, &twos.map, fp(6)).unwrap();
    assert_eq!(back.from, Cadence::Twos);
    assert_eq!(back.to, Cadence::Ones);
    assert!(
        back.requires_animator_approval,
        "the odd frames have no authored pose to expose"
    );
    let resolved: Vec<i64> = back.map.source_ticks.iter().map(|f| f.frame()).collect();
    let missing: Vec<i64> = back.needs_generated_key.iter().map(|f| f.frame()).collect();
    assert_eq!(resolved, vec![0, 2, 4, 6], "authored poses expand unchanged");
    assert_eq!(missing, vec![1, 3, 5], "the interpolated frames are reported, not filled");
    // No frame is in both sets, and none is silently dropped.
    assert!(resolved.iter().all(|f| !missing.contains(f)));
    let mut union = [resolved.clone(), missing.clone()].concat();
    union.sort_unstable();
    assert_eq!(union, vec![0, 1, 2, 3, 4, 5, 6]);
    back.map.validate().unwrap();
}

#[test]
fn a_step_held_pose_expands_to_ones_without_needing_generation() {
    // The same sparse rhythm, but every key HELD (Step): a held pose IS an
    // authored pose, so ones expansion needs no approval.
    let mut doc = ProjectDocument::new(rate());
    let mut scene = SceneData::new("sparse-held");
    let mut track = PropertyTrack::new(None);
    for frame in [0i64, 2, 4, 6] {
        track.upsert_key(PropertyKey {
            time: Rational::new(frame as i128, 24).unwrap(),
            value: PropertyValue::Float(frame as f64 * 0.1),
            easing: Easing::Step,
        });
    }
    scene.nodes.insert(
        plain_node(),
        NodeData {
            name: "s".into(),
            parent: None,
            asset: None,
            properties: std::collections::BTreeMap::from([("opacity".to_string(), track)]),
        },
    );
    doc.scenes.insert(scene_id(), scene);
    let document = anim_project::schema::parse_document(
        &anim_project::schema::canonical_json(&doc).unwrap(),
    )
    .unwrap();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    let twos = to_cadence(&row, fp(0), fp(6), Cadence::Twos).unwrap();
    let back = back_to_ones(&row, &twos.map, fp(6)).unwrap();
    assert!(!back.requires_animator_approval, "held poses need no new keys");
    assert!(back.needs_generated_key.is_empty());
    let resolved: Vec<i64> = back.map.source_ticks.iter().map(|f| f.frame()).collect();
    assert_eq!(resolved, vec![0, 1, 2, 3, 4, 5, 6], "every frame shows an authored pose");
}

#[test]
fn cadence_values_outside_ones_twos_threes_are_rejected() {
    assert!(matches!(Cadence::from_u8(0).unwrap_err(), TimingError::Validation(_)));
    assert!(matches!(Cadence::from_u8(4).unwrap_err(), TimingError::Validation(_)));
    assert_eq!(Cadence::from_u8(3).unwrap(), Cadence::Threes);
    assert_eq!(Cadence::Twos.label(), "twos");
}

#[test]
fn redundant_hold_compaction_is_proposed_never_applied() {
    let mut doc = ProjectDocument::new(rate());
    let mut scene = SceneData::new("props");
    let mut track = PropertyTrack::new(None);
    for (frame, value) in [(0i64, 0.5), (1, 0.5), (2, 0.5), (3, 0.9)] {
        track.upsert_key(PropertyKey {
            time: Rational::new(frame as i128, 24).unwrap(),
            value: PropertyValue::Float(value),
            easing: Easing::Step,
        });
    }
    scene.nodes.insert(
        plain_node(),
        NodeData {
            name: "n".into(),
            parent: None,
            asset: None,
            properties: std::collections::BTreeMap::from([(
                "opacity".to_string(),
                track.clone(),
            )]),
        },
    );
    doc.scenes.insert(scene_id(), scene);
    let doc = anim_project::schema::parse_document(
        &anim_project::schema::canonical_json(&doc).unwrap(),
    )
    .unwrap();
    let before = anim_project::schema::document_hash(&doc).unwrap();

    let proposals = detect_redundant_holds(
        &doc,
        scene_id(),
        plain_node(),
        "opacity",
        Rational::zero(),
        Rational::new(4, 1).unwrap(),
    )
    .unwrap();
    assert_eq!(proposals.len(), 2, "the two duplicate keys are proposed");
    assert_eq!(proposals[0].frame, fp(1));
    assert_eq!(proposals[1].frame, fp(2));
    assert_eq!(proposals[0].duplicate_of, PropertyValue::Float(0.5));
    assert_eq!(
        anim_project::schema::document_hash(&doc).unwrap(),
        before,
        "a proposal is read-only — compaction happens through Command::RemoveHolds"
    );
}

#[test]
fn converting_a_face_owned_row_is_refused_with_a_clear_reason() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let face = model.rows.iter().find(|r| r.channel.role == ChannelRole::Face).unwrap();
    let err = to_cadence(face, fp(0), fp(10), Cadence::Twos).unwrap_err();
    assert!(
        matches!(&err, TimingError::Validation(message) if message.contains("face-owned")),
        "{err:?}"
    );
}

// --------------------------------------------------------------- onion

#[test]
fn onion_layers_show_the_held_exposure_at_plus_minus_offset() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let config = anim_editor::timing::ViewConfig::full(scene_id(), fp(0), fp(6));
    let sheet = XSheetView::from_model(&model, &config).unwrap();
    let layers = onion_skin(&sheet, fp(3), 2, 2).unwrap();
    // 1 current + 2 before + 2 after.
    assert_eq!(layers.len(), 5);
    let current =
        layers.iter().find(|l| l.side == anim_editor::timing::OnionSide::Current).unwrap();
    assert_eq!(current.displayed, fp(3));
    assert!(!current.nearest_substitute);
    let before: Vec<_> = layers
        .iter()
        .filter(|l| l.side == anim_editor::timing::OnionSide::Before)
        .collect();
    assert_eq!(before.iter().map(|l| l.displayed.frame()).collect::<Vec<_>>(), vec![2, 1]);
    let after: Vec<_> =
        layers.iter().filter(|l| l.side == anim_editor::timing::OnionSide::After).collect();
    assert_eq!(after.iter().map(|l| l.displayed.frame()).collect::<Vec<_>>(), vec![4, 5]);
    // Each layer carries the same source the X-sheet shows on that frame.
    for layer in &layers {
        let frame = sheet.frames.iter().find(|f| f.frame == layer.displayed).unwrap();
        assert_eq!(&layer.sources, &frame.sources, "onion reuses the exposure schedule");
    }
}

#[test]
fn onion_layers_outside_the_window_show_the_nearest_frame_and_say_so() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let config = anim_editor::timing::ViewConfig::full(scene_id(), fp(2), fp(4));
    let sheet = XSheetView::from_model(&model, &config).unwrap();
    let layers = onion_skin(&sheet, fp(3), 3, 3).unwrap();
    let substitutes: Vec<_> = layers.iter().filter(|l| l.nearest_substitute).collect();
    assert!(!substitutes.is_empty(), "requested frames outside [2,4] are substituted");
    for layer in &substitutes {
        assert!(
            layer.displayed >= fp(2) && layer.displayed <= fp(4),
            "a substitute stays inside the window: {}",
            layer.displayed.frame()
        );
    }
    // Depth is bounded (the UI must not ask for a thousand layers).
    assert!(matches!(
        onion_skin(&sheet, fp(3), 17, 0).unwrap_err(),
        TimingError::Validation(_)
    ));
}

// -------------------------------------------------------------- ghosts

#[test]
fn ghost_capture_stores_authored_values_in_canonical_order() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let capture = GhostCapture {
        scene: scene_id(),
        at: fp(10),
        id: anim_project::schema::PoseGhostId::from_u64(9),
        offset: Rational::new(-2, 1).unwrap(),
        mirror_x: false,
        label: "contact".into(),
    };
    let ghost = capture_ghost(&document, &model, &capture).unwrap();
    ghost.validate().unwrap();
    assert!(!ghost.captured.is_empty());
    // No face samples (the face solver owns that data).
    assert!(ghost.captured.iter().all(|s| !s.property.starts_with("face.")));
    // Canonical order by (node, property, time).
    for w in ghost.captured.windows(2) {
        assert!(
            (&w[0].node, w[0].property.as_str(), &w[0].time)
                < (&w[1].node, w[1].property.as_str(), &w[1].time),
            "captured samples are canonically ordered"
        );
    }
    // Every captured value equals the authored key it names.
    for sample in &ghost.captured {
        let key = document
            .scenes
            .get(&scene_id())
            .unwrap()
            .nodes
            .get(&sample.node)
            .unwrap()
            .properties
            .get(&sample.property)
            .unwrap()
            .key_at(&sample.time)
            .unwrap();
        assert_eq!(&key.value, &sample.value);
    }
}

#[test]
fn ghost_views_place_the_captured_pose_on_the_offset_frame() {
    let mut doc = metronome_document();
    let model = metronome_model(&doc);
    let ghost = capture_ghost(
        &doc,
        &model,
        &GhostCapture {
            scene: scene_id(),
            at: fp(3),
            id: anim_project::schema::PoseGhostId::from_u64(1),
            offset: Rational::new(-2, 1).unwrap(),
            mirror_x: true,
            label: "two back".into(),
        },
    )
    .unwrap();
    doc.scenes.get_mut(&scene_id()).unwrap().timing.ghosts.insert(ghost.id, ghost.clone());
    let doc = anim_project::schema::parse_document(
        &anim_project::schema::canonical_json(&doc).unwrap(),
    )
    .unwrap();

    let views = ghost_views(&doc, scene_id(), fp(5)).unwrap();
    assert_eq!(views.len(), 1);
    let view = &views[0];
    assert_eq!(view.displayed_at, fp(3), "5 + (-2) = 3, exactly");
    assert!(!view.offset_floored);
    assert!(view.mirror_x);
    assert_eq!(view.label, "two back");
    assert!(
        view.samples.iter().any(|s| s.on_authored_frame),
        "the display frame is the authored frame for the held pose"
    );
}

#[test]
fn a_fractional_ghost_offset_floors_and_discloses_it() {
    let mut doc = metronome_document();
    let model = metronome_model(&doc);
    let half = capture_ghost(
        &doc,
        &model,
        &GhostCapture {
            scene: scene_id(),
            at: fp(3),
            id: anim_project::schema::PoseGhostId::from_u64(3),
            offset: Rational::new(1, 2).unwrap(),
            mirror_x: false,
            label: "half".into(),
        },
    )
    .unwrap();
    doc.scenes.get_mut(&scene_id()).unwrap().timing.ghosts.insert(half.id, half);
    let views = ghost_views(&doc, scene_id(), fp(5)).unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].displayed_at, fp(5), "floor(5 + 1/2) = 5");
    assert!(views[0].offset_floored, "the fractional offset is disclosed");
}

#[test]
fn ghost_captured_through_the_command_round_trips_and_displays() {
    // The persisted ghost is real project data: store it with the command,
    // reopen the bytes, and the view still resolves.
    use anim_commands::{Command, CommandEnvelope, CommandProcessor};
    let mut proc = CommandProcessor::new(metronome_document());
    let model = metronome_model(proc.document());
    let ghost = capture_ghost(
        proc.document(),
        &model,
        &GhostCapture {
            scene: scene_id(),
            at: fp(4),
            id: anim_project::schema::PoseGhostId::from_u64(7),
            offset: Rational::new(-1, 1).unwrap(),
            mirror_x: false,
            label: "held pose".into(),
        },
    )
    .unwrap();
    let env = CommandEnvelope::new(
        proc.document(),
        "capture",
        vec![Command::SetGhost { scene_id: scene_id(), ghost: ghost.clone() }],
    );
    proc.apply(env).unwrap();
    let bytes = anim_project::schema::canonical_json(proc.document()).unwrap();
    let reopened = anim_project::schema::parse_document(&bytes).unwrap();
    assert_eq!(
        reopened.scenes.get(&scene_id()).unwrap().timing.ghosts.get(&ghost.id),
        Some(&ghost)
    );
    let views = ghost_views(&reopened, scene_id(), fp(4)).unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].displayed_at, fp(3));
    // And undo removes it.
    proc.undo().unwrap();
    assert!(proc.document().scenes.get(&scene_id()).unwrap().timing.ghosts.is_empty());
}

// ----------------------------------------------------------- cross-cut

#[test]
fn displayed_source_follows_the_held_exposure_rule() {
    let document = metronome_document();
    let model = metronome_model(&document);
    let row = row_by_name(&model, "opacity");
    // Before the first key there is no source at all.
    let mut without_first = row.clone();
    without_first.keys.remove(0);
    assert!(
        displayed_source(&without_first, fp(0)).is_none(),
        "frame 0 has no source once its own key is gone"
    );
    assert_eq!(
        displayed_source(&row, fp(0)).map(|s| s.time),
        Some(Rational::new(0, 1).unwrap())
    );
    assert_eq!(
        displayed_source(&row, fp(4)).map(|s| s.time),
        Some(Rational::new(4, 24).unwrap()),
        "the latest key at or before the frame wins (frame 4 = 4/24 s)"
    );
    let beyond = FramePos::new(99, Rational::zero()).unwrap();
    assert_eq!(
        displayed_source(&row, beyond).map(|s| s.time),
        Some(Rational::new(5, 24).unwrap()),
        "the tail holds the final pose forever"
    );
}

#[test]
fn group_ids_used_by_exposure_tools_match_the_scene_nodes() {
    // The two-node fixture, because per-group addressing needs two groups.
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let plain_row = row_by_name(&model, "opacity");
    let camera_row = row_by_name(&model, "translation_x");
    let plain_report = to_cadence(&plain_row, fp(0), fp(5), Cadence::Twos).unwrap();
    let camera_report = to_cadence(&camera_row, fp(0), fp(1), Cadence::Twos).unwrap();
    assert_eq!(plain_report.map.group, DrawableGroupId(plain_node()));
    assert_eq!(camera_report.map.group, DrawableGroupId(NodeId::from_u128(CAM)));
    assert_ne!(
        plain_report.map.group, camera_report.map.group,
        "exposure schedules are addressed per drawable group, so two nodes never collide"
    );
}

#[test]
fn ghost_capture_of_a_missing_scene_errors_instead_of_capturing_nothing() {
    // Sibling view paths (analysis, dope sheet, ghost_views) refuse a
    // missing scene with MissingScene; capture_ghost returned Ok with an
    // EMPTY capture — a silently fabricated "pose" of zero samples that a
    // SetGhost command would happily persist.
    use anim_editor::timing::{capture_ghost, GhostCapture};
    use anim_project::schema::timing::PoseGhostId;
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let nowhere = SceneId::from_u128(0xDEAD_BEEF);
    let capture = GhostCapture {
        scene: nowhere,
        at: fp(1),
        id: PoseGhostId(7),
        offset: rat(0, 1),
        mirror_x: false,
        label: "ghost".into(),
    };
    let err = capture_ghost(&document, &model, &capture)
        .expect_err("a missing scene must be refused, never captured as empty");
    assert!(
        matches!(err, TimingError::MissingScene(_)),
        "expected MissingScene, got {err:?}"
    );
    // The same scene that the model was built from still captures fine.
    let ok = GhostCapture { scene: scene_id(), ..capture };
    let ghost = capture_ghost(&document, &model, &ok).expect("fixture scene captures");
    assert!(!ghost.captured.is_empty(), "fixture capture is non-empty");
}

#[test]
fn spacing_overflow_is_reported_as_overflow_never_as_zero_or_sample_count() {
    use anim_editor::timing::{KeyOrigin, KeySlot};
    use anim_project::StableId;
    // Times far enough apart that the exact frame distance does not fit
    // i64. Prime denominator 1_000_000_007 keeps both fractions
    // unreduced; the numerator difference 2^120 (ticks) gives
    // distance = 24·2^120 / 1_000_000_007 ≈ 3.2e27 frames — exact in
    // i128 (2^124·3 intermediate reduces back under i128::MAX), past
    // i64::MAX when floored. (An i64-scale numerator difference is only
    // ~3.6e10 frames after the division — it FITS; a false fixture.)
    let lo: i128 = 1i128 << 65;
    let hi: i128 = lo + (1i128 << 120);
    let den: i128 = 1_000_000_007;
    let t0 = Rational::new(lo, den).unwrap();
    let t1 = Rational::new(hi, den).unwrap();
    let slot = |time: Rational, id: u64| KeySlot {
        time,
        frame: FramePos::new(1, Rational::zero()).unwrap(),
        origin: KeyOrigin::Authored,
        flags: anim_editor::timing::KeyFlags(0),
        key: StableId::from_u64(id),
    };
    let keys = [slot(t0, 1), slot(t1, 2)];
    let chart = measure_spacing(&keys, rate());
    // The distance does not fit i64 frames. That is an overflow — NOT a
    // zero spacing, and NOT coincident frames.
    assert!(
        chart.gaps.is_empty(),
        "an overflowing distance must never be published with whole_frames = 0"
    );
    assert!(
        chart
            .diagnostics
            .iter()
            .any(|d| matches!(d, SpacingDiagnostic::DistanceOverflow { .. })),
        "the overflow must be reported: {:?}",
        chart.diagnostics
    );
    assert!(
        !chart
            .diagnostics
            .iter()
            .any(|d| matches!(d, SpacingDiagnostic::CoincidentFrames { .. })),
        "overflow must not masquerade as coincident frames: {:?}",
        chart.diagnostics
    );
    assert!(!chart.has_samples(), "no measurable gaps survived");
    // The Result-shaped entry point must not smuggle a diagnostic COUNT
    // into InsufficientSamples as if it were a sample count.
    let err = try_measure_spacing(&keys, rate()).unwrap_err();
    match err {
        TimingError::Validation(message) => {
            assert!(
                message.contains("overflow"),
                "error must name the overflow, got: {message}"
            );
        }
        other => panic!("expected an overflow-named refusal, got {other:?}"),
    }
    // A genuinely tiny (sub-frame) gap keeps the CoincidentFrames reading:
    // zero floors are legitimate only for distances that FIT.
    let near =
        [slot(Rational::new(0, 1).unwrap(), 3), slot(Rational::new(1, 48).unwrap(), 4)];
    let fine = measure_spacing(&near, rate());
    assert_eq!(fine.gaps.len(), 1, "a 12-tick (0.5 frame) gap measures");
    assert_eq!(fine.gaps[0].whole_frames, 0);
    assert!(
        fine.diagnostics
            .iter()
            .any(|d| matches!(d, SpacingDiagnostic::CoincidentFrames { .. })),
        "sub-frame spacing still reports coincident frames"
    );
}
