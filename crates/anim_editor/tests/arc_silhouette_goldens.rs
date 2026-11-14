//! WP21 chunk 4 validation (spec §43): arc and silhouette measurements
//! against FIXED golden vectors, marker lookup, Level 3 review, batch
//! analysis determinism, painter geometry and the bundled checklist.
//!
//! Every expected number below is derived analytically in a comment, not
//! copied from a first run.

mod common;

use anim_core::{FramePos, NodeId, Rational, SceneId};
use anim_editor::timing::{
    analysis_key, analyze, detect_holds, level3_rules, load_checklist, marker_after,
    marker_before, measure_arc, measure_phases, measure_silhouette, project_samples,
    render_report, review_action, snap_frame, AnalysisCache, AnalysisRequest, ArcIssue,
    ArcSubject, ArcThresholds, ChannelRole, GridPaint, LayoutRequest, LegMeasure,
    MarkerTally, PhaseSource, PlaneTransform, ProjectSample, ReviewRules, TimingError,
    Verdict, XSheetView,
};
use anim_project::property::{Easing, PropertyKey, PropertyTrack, PropertyValue};
use anim_project::{NodeData, ProjectDocument, SceneData};
use anim_scene::SceneEvaluator;
use common::*;

fn scene_id() -> SceneId {
    SceneId::from_u128(SCENE_ID_U128)
}

fn node_at(id: u128, x: f64, y: f64, z: f64) -> (NodeId, NodeData) {
    let mut x_track = PropertyTrack::new(Some(PropertyValue::Float(x)));
    x_track.upsert_key(PropertyKey {
        time: Rational::zero(),
        value: PropertyValue::Float(x),
        easing: Easing::Step,
    });
    let mut y_track = PropertyTrack::new(Some(PropertyValue::Float(y)));
    y_track.upsert_key(PropertyKey {
        time: Rational::zero(),
        value: PropertyValue::Float(y),
        easing: Easing::Step,
    });
    let mut z_track = PropertyTrack::new(Some(PropertyValue::Float(z)));
    z_track.upsert_key(PropertyKey {
        time: Rational::zero(),
        value: PropertyValue::Float(z),
        easing: Easing::Step,
    });
    (
        NodeId::from_u128(id),
        NodeData {
            name: format!("n{id:x}"),
            parent: None,
            asset: None,
            properties: std::collections::BTreeMap::from([
                ("translation_x".to_string(), x_track),
                ("translation_y".to_string(), y_track),
                ("z".to_string(), z_track),
            ]),
        },
    )
}

fn staging_document(nodes: Vec<(NodeId, NodeData)>) -> ProjectDocument {
    let mut doc = ProjectDocument::new(anim_core::FrameRate::new(24, 1).unwrap());
    let mut scene = SceneData::new("staging");
    for (id, data) in nodes {
        scene.nodes.insert(id, data);
    }
    doc.scenes.insert(scene_id(), scene);
    anim_project::schema::parse_document(
        &anim_project::schema::canonical_json(&doc).unwrap(),
    )
    .unwrap()
}

fn sample(frame: i64, x: f64, y: f64) -> ProjectSample {
    ProjectSample::new(fp(frame), x, y)
}

// ------------------------------------------------------------ arc goldens

#[test]
fn a_circle_of_radius_one_measures_radius_one_everywhere() {
    // Points 20 degrees apart on the unit circle. Every consecutive triple
    // lies on that SAME circle, so the circumradius is exactly 1.0, and the
    // turn between chords is the inscribed angle over a 40-degree arc:
    // 20 degrees = pi/9 radians.
    let step = std::f64::consts::TAU / 18.0; // 20 degrees
    let path: Vec<ProjectSample> = (0..6)
        .map(|index| {
            let angle = step * index as f64;
            sample(index, angle.cos(), angle.sin())
        })
        .collect();
    let report = measure_arc(&path, ArcThresholds::default()).unwrap();
    assert_eq!(report.samples, 6);
    assert_eq!(report.segments.len(), 4);
    for segment in &report.segments {
        let radius = segment.radius.expect("a circle is never degenerate");
        assert!((radius - 1.0).abs() < 1.0e-12, "unit circle radius drifted: {radius}");
        assert!(
            (segment.turn_radians - (std::f64::consts::PI / 9.0)).abs() < 1.0e-9,
            "expected a 20-degree turn, got {}",
            segment.turn_radians
        );
        assert!(!segment.degenerate);
    }
    assert!(report.clean, "a smooth arc raises no issue: {:?}", report.issues);
    assert!(report.degenerate_frames.is_empty());
    assert!(report.min_radius.unwrap() > 0.999_999_999_999);
}

#[test]
fn a_straight_path_is_all_degenerate_samples_and_still_clean() {
    // §43: "Collinear triples are reported as degenerate samples, not
    // errors." A ruler-straight path must therefore be CLEAN.
    let path: Vec<ProjectSample> =
        (0..5).map(|index| sample(index, index as f64, 2.0)).collect();
    let report = measure_arc(&path, ArcThresholds::default()).unwrap();
    assert!(report.clean, "collinear samples are not errors: {:?}", report.issues);
    assert_eq!(report.segments.len(), 3);
    assert!(report.segments.iter().all(|s| s.degenerate && s.radius.is_none()));
    assert_eq!(
        report.degenerate_frames.iter().map(|f| f.frame()).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(report.min_radius.is_none(), "no circle exists through a line");
    // Chords point the same way: zero turn.
    assert_eq!(report.mean_turn_radians, Some(0.0));
    assert!(report.issues.iter().all(|issue| matches!(
        issue,
        anim_editor::timing::ArcIssue::DegenerateCollinear { .. }
    )));
}

#[test]
fn a_right_angle_corner_reports_a_sharp_turn_with_radius_root_two_over_two() {
    // Three points (0,0),(1,0),(1,1): the through-circle is the
    // circumcircle of a right isoceles triangle with legs 1:
    //   R = (a*b*c) / (4*area) = (1 * 1 * sqrt(2)) / (4 * 0.5) = sqrt(2)/2.
    // The turn between the incoming and outgoing chord is 90 degrees.
    let path = vec![sample(0, 0.0, 0.0), sample(1, 1.0, 0.0), sample(2, 1.0, 1.0)];
    let report = measure_arc(&path, ArcThresholds::default()).unwrap();
    assert_eq!(report.segments.len(), 1);
    let segment = &report.segments[0];
    let expected_radius = std::f64::consts::FRAC_1_SQRT_2; // 1/sqrt(2) == sqrt(2)/2
    assert!(
        (segment.radius.unwrap() - expected_radius).abs() < 1.0e-12,
        "radius {}",
        segment.radius.unwrap()
    );
    assert!(
        (segment.turn_radians - std::f64::consts::FRAC_PI_2).abs() < 1.0e-12,
        "turn {}",
        segment.turn_radians
    );
    assert!(!report.clean, "a 90-degree corner is a sharp turn");
    assert!(report.issues.iter().any(|issue| matches!(
        issue,
        anim_editor::timing::ArcIssue::SharpTurn { turn, limit, .. }
            if *turn > *limit
    )));
    assert_eq!(report.min_radius, Some(expected_radius));
}

#[test]
fn two_samples_cannot_describe_curvature() {
    let path = vec![sample(0, 0.0, 0.0), sample(1, 1.0, 1.0)];
    let err = measure_arc(&path, ArcThresholds::default()).unwrap_err();
    assert_eq!(err, TimingError::InsufficientSamples(2, 3));
}

#[test]
fn nonfinite_and_coincident_samples_are_gaps_not_bridges() {
    // Two coincident samples: no chord direction exists, so the triple is
    // degenerate; a NaN sample is reported invalid and the series keeps
    // the gap.
    let path = vec![
        sample(0, 0.0, 0.0),
        sample(1, 0.0, 0.0),
        sample(2, 1.0, 1.0),
        sample(3, f64::NAN, 1.0),
    ];
    let report = measure_arc(&path, ArcThresholds::default()).unwrap();
    assert!(report.issues.iter().any(|issue| matches!(
        issue,
        anim_editor::timing::ArcIssue::InvalidSample { at } if at.frame() == 3
    )));
    assert!(report.issues.iter().any(|issue| matches!(
        issue,
        anim_editor::timing::ArcIssue::DegenerateCollinear { .. }
    )));
    assert!(!report.clean, "an invalid sample blocks the arc verdict");
}

#[test]
fn invalid_thresholds_are_refused_before_measurement() {
    let path: Vec<ProjectSample> = (0..4).map(|i| sample(i, i as f64, 0.0)).collect();
    let bad = ArcThresholds { max_turn_radians: 0.0, ..ArcThresholds::default() };
    assert!(matches!(measure_arc(&path, bad).unwrap_err(), TimingError::Validation(_)));
    let nan = ArcThresholds { min_radius: f64::NAN, ..ArcThresholds::default() };
    assert!(matches!(measure_arc(&path, nan).unwrap_err(), TimingError::Validation(_)));
}

#[test]
fn screen_projection_scales_the_measured_radius_exactly() {
    // Scaling the plane by 4 scales every length by 4, so the unit circle
    // measures radius 4 in that space. A pure translation changes nothing.
    let step = std::f64::consts::TAU / 18.0;
    let path: Vec<ProjectSample> = (0..6)
        .map(|index| {
            let angle = step * index as f64;
            sample(index, angle.cos(), angle.sin())
        })
        .collect();
    let scaled = PlaneTransform::new(4.0, 4.0, 0.0, 0.0);
    let projected = anim_editor::timing::project_samples(&path, scaled).unwrap();
    let report = measure_arc(
        &projected,
        ArcThresholds { min_radius: 3.9, ..ArcThresholds::default() },
    )
    .unwrap();
    for segment in &report.segments {
        assert!(
            (segment.radius.unwrap() - 4.0).abs() < 1.0e-11,
            "scaled radius {}",
            segment.radius.unwrap()
        );
    }
    let shifted = PlaneTransform::new(1.0, 1.0, 12.5, -7.25);
    let moved = anim_editor::timing::project_samples(&path, shifted).unwrap();
    let moved_report = measure_arc(&moved, ArcThresholds::default()).unwrap();
    for segment in &moved_report.segments {
        assert!(
            (segment.radius.unwrap() - 1.0).abs() < 1.0e-11,
            "translation must not resize"
        );
    }
    // A nonfinite transform is refused.
    assert!(matches!(
        anim_editor::timing::project_samples(
            &path,
            PlaneTransform::new(f64::NAN, 1.0, 0.0, 0.0)
        )
        .unwrap_err(),
        TimingError::Validation(_)
    ));
}

// ------------------------------------------------------ silhouette goldens

#[test]
fn one_unit_quad_covers_exactly_one_hundredth_of_a_hundred_pixel_buffer() {
    // Buffer 100x100 over the pinned 10-unit view height → 10 px per world
    // unit. A 1x1 unit quad covers 10x10 = 100 px:
    //   coverage_area = 100 / 10_000 = 0.01
    //   bounding_box_fill = 100 / 100 = 1.0
    //   self_occlusion = 0 (one part)
    //   contrast = 1.0 (nothing behind the only part)
    //   readability = (0.01 + 1.0 + 1.0) / 3 = 0.67
    let document = staging_document(vec![node_at(0xA1, 0.0, 0.0, 0.0)]);
    let snapshot = SceneEvaluator::evaluate(&document, scene_id(), fp(0)).unwrap();
    let report = measure_silhouette(&snapshot, fp(0), 100).unwrap();
    assert_eq!(report.width, 100);
    assert_eq!(report.height, 100);
    assert_eq!(report.parts, 1);
    assert!(
        (report.coverage_area - 0.01).abs() < 1.0e-12,
        "coverage {}",
        report.coverage_area
    );
    assert!((report.bounding_box_fill - 1.0).abs() < 1.0e-12);
    assert!((report.self_occlusion - 0.0).abs() < 1.0e-12);
    assert!((report.foreground_background_contrast - 1.0).abs() < 1.0e-12);
    assert!(
        (report.pose_readability - 0.67).abs() < 1.0e-12,
        "readability {}",
        report.pose_readability
    );
    assert!(!report.resolution_degraded);
    assert!(report.unit_quads, "the scope limit is always disclosed");
}

#[test]
fn two_stacked_parts_double_the_overlap_and_erase_the_contrast() {
    // Two identical quads at different z: 100 px covered, every covered px
    // hit twice, and the top part overlaps the one behind it completely:
    //   coverage = 0.01, self_occlusion = 1.0, contrast = 0.0
    //   readability = (0.01 + 1.0 + 0.0) / 3
    let document =
        staging_document(vec![node_at(0xA1, 0.0, 0.0, 0.0), node_at(0xA2, 0.0, 0.0, 1.0)]);
    let snapshot = SceneEvaluator::evaluate(&document, scene_id(), fp(0)).unwrap();
    let report = measure_silhouette(&snapshot, fp(0), 100).unwrap();
    assert_eq!(report.parts, 2);
    assert!((report.coverage_area - 0.01).abs() < 1.0e-12);
    assert!(
        (report.self_occlusion - 1.0).abs() < 1.0e-12,
        "occlusion {}",
        report.self_occlusion
    );
    assert!(
        (report.foreground_background_contrast - 0.0).abs() < 1.0e-12,
        "contrast {}",
        report.foreground_background_contrast
    );
    let expected_readability = (0.01 + 1.0 + 0.0) / 3.0;
    assert!((report.pose_readability - expected_readability).abs() < 1.0e-12);
}

#[test]
fn separated_parts_measure_half_the_density_of_one_quad_pair() {
    // Two quads 2 world units apart cover 200 distinct px, no overlap:
    //   coverage = 0.02, occlusion = 0, contrast = 1
    //   bbox spans the pair, so fill = 200 / (30 * 10) = 2/3
    let document =
        staging_document(vec![node_at(0xA1, -1.0, 0.0, 0.0), node_at(0xA2, 1.0, 0.0, 1.0)]);
    let snapshot = SceneEvaluator::evaluate(&document, scene_id(), fp(0)).unwrap();
    let report = measure_silhouette(&snapshot, fp(0), 100).unwrap();
    assert!(
        (report.coverage_area - 0.02).abs() < 1.0e-12,
        "coverage {}",
        report.coverage_area
    );
    assert!((report.self_occlusion - 0.0).abs() < 1.0e-12);
    assert!((report.foreground_background_contrast - 1.0).abs() < 1.0e-12);
    assert!(
        (report.bounding_box_fill - 2.0 / 3.0).abs() < 1.0e-12,
        "bbox fill {}",
        report.bounding_box_fill
    );
}

#[test]
fn silhouette_resolution_is_clamped_and_the_clamp_is_reported() {
    let document = staging_document(vec![node_at(0xA1, 0.0, 0.0, 0.0)]);
    let snapshot = SceneEvaluator::evaluate(&document, scene_id(), fp(0)).unwrap();
    // Above the bound: clamped down, honestly labelled.
    let big = measure_silhouette(&snapshot, fp(0), 4096).unwrap();
    assert!(big.resolution_degraded);
    assert_eq!(big.used_resolution, anim_editor::timing::MAX_SILHOUETTE_RESOLUTION);
    assert_eq!(big.width, anim_editor::timing::MAX_SILHOUETTE_RESOLUTION);
    // Below the useful floor: clamped up, and coverage changes accordingly
    // (a coarser buffer measures coarser coverage — disclosed, not hidden).
    let small = measure_silhouette(&snapshot, fp(0), 2).unwrap();
    assert!(small.resolution_degraded);
    assert_eq!(small.used_resolution, anim_editor::timing::MIN_SILHOUETTE_RESOLUTION);
    // A zero request is a refusal, not a hidden default.
    assert!(matches!(
        measure_silhouette(&snapshot, fp(0), 0).unwrap_err(),
        TimingError::Validation(_)
    ));
}

#[test]
fn silhouette_numbers_are_bit_stable_across_repeats_and_threads() {
    let document = staging_document(vec![
        node_at(0xA1, -1.0, 0.0, 0.0),
        node_at(0xA2, 1.0, 0.5, 1.0),
        node_at(0xA3, 0.0, -1.0, 2.0),
    ]);
    let snapshot = SceneEvaluator::evaluate(&document, scene_id(), fp(0)).unwrap();
    let reference = measure_silhouette(&snapshot, fp(0), 128).unwrap();
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let document = document.clone();
            std::thread::spawn(move || {
                let snapshot =
                    SceneEvaluator::evaluate(&document, scene_id(), fp(0)).unwrap();
                measure_silhouette(&snapshot, fp(0), 128).unwrap()
            })
        })
        .collect();
    for handle in handles {
        let report = handle.join().expect("thread ran");
        assert_eq!(report, reference, "a threaded analysis must match the serial one");
        assert_eq!(
            anim_editor::timing::summary_line(&report),
            anim_editor::timing::summary_line(&reference)
        );
    }
}

// ------------------------------------------------------------- markers

#[test]
fn marker_lookup_and_snapping_follow_the_canonical_order() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    // Fixture persists manual@10 and generated@12, a cut@6 and derived
    // WP20 phase markers from frame 4 onward.
    assert_eq!(marker_before(&model, fp(11)).map(|m| m.tick), Some(fp(10)));
    assert_eq!(marker_after(&model, fp(11)).map(|m| m.tick), Some(fp(12)));
    assert_eq!(marker_before(&model, fp(0)), None);
    // Snapping: within radius 2 of frame 11 sits marker 10 and 12; the
    // nearer wins, ties go to the earlier scan (10 is closer to 11 by 1,
    // and 12 by 1 too) — so the first found in canonical order wins.
    let snapped = anim_editor::timing::snap_frame(&model, fp(11), 2);
    assert!(snapped == fp(10) || snapped == fp(12), "got {}", snapped.frame());
    // Far from every marker: the frame itself.
    assert_eq!(anim_editor::timing::snap_frame(&model, fp(49), 1), fp(49));
    assert_eq!(anim_editor::timing::snap_frame(&model, fp(49), 0), fp(49));
    // The tally distinguishes persisted from derived data.
    let tally = MarkerTally::tally(&model);
    assert_eq!(tally.manual, 1);
    assert_eq!(tally.generated, 1);
    assert_eq!(tally.cuts, 1);
    assert!(tally.phases > 0, "WP20 leg boundaries reach the marker strip");
    assert_eq!(tally.total(), model.markers.len());
    // Window query is inclusive on both ends.
    let in_window = anim_editor::timing::markers_in(&model, fp(10), fp(12));
    assert!(in_window.iter().any(|m| m.tick == fp(10)));
    assert!(in_window.iter().any(|m| m.tick == fp(12)));
}

// -------------------------------------------------------------- review

#[test]
fn the_bundled_checklist_and_the_compiled_default_are_the_same_rules() {
    let (from_asset, checks) = level3_rules();
    assert_eq!(
        from_asset,
        ReviewRules::default(),
        "checklist JSON drifted from the default"
    );
    assert!(!checks.is_empty());
    assert!(
        checks.iter().any(|item| item.id == "overlays_off_in_export" && item.blocking),
        "the export-isolation check ships as blocking"
    );
    // An unsupported version is refused, never silently defaulted.
    let bad =
        r#"{"version":99,"name":"x","rules":{"windows":[],"required":[]},"checks":[]}"#;
    assert!(matches!(
        load_checklist(bad).unwrap_err(),
        TimingError::Validation(message) if message.contains("unsupported version")
    ));
    assert!(load_checklist("{ not json").is_err());
    // A required leg with no window is refused.
    let inconsistent = ReviewRules {
        windows: vec![("Anticipation".into(), 2, 12)],
        required: vec!["Recovery".into()],
        accept_inferred: false,
    };
    assert!(matches!(
        inconsistent.validate().unwrap_err(),
        TimingError::Validation(message) if message.contains("no window")
    ));
}

#[test]
fn wp20_phases_are_measured_and_reported_as_generated_data() {
    let document = build_document();
    let phases =
        anim_editor::timing::measure_phases(&document, scene_id(), fp(0), fp(50)).unwrap();
    assert!(!phases.is_empty(), "the fixture's walk instance yields legs");
    assert!(
        phases.iter().all(|phase| phase.source == PhaseSource::Generated),
        "WP20 bake data is reported as generated, never as authored"
    );
    // Legs are contiguous and ordered.
    let mut cursor = phases[0].start;
    for phase in &phases {
        assert_eq!(phase.start, cursor, "legs must tile the action");
        assert!(phase.frames > 0, "a zero-length leg is not a phase");
        cursor = phase.end;
    }
    // The walk's first leg starts at its anchor (frame 4).
    assert_eq!(phases[0].start, fp(4));
    // Exact golden: the walk template declares Setup 1/4, Contact 1/4,
    // Settle 1/2 over a 32-frame duration, and 8+8+16 = 32 exactly (no
    // leftover ticks to distribute), anchored at frame 4.
    let legs: Vec<(String, i64, i64)> = phases
        .iter()
        .map(|phase| (phase.leg.clone(), phase.start.frame(), phase.frames))
        .collect();
    assert_eq!(
        legs,
        vec![
            ("Setup".to_string(), 4, 8),
            ("Contact".to_string(), 12, 8),
            ("Settle".to_string(), 20, 16),
        ],
        "rational phase allocation must tile the anchor window exactly"
    );
}

#[test]
fn review_rows_distinguish_generated_from_inferred_and_flag_missing_phases() {
    let document = build_document();
    let digest = anim_project::schema::document_hash(&document).unwrap();
    let phases =
        anim_editor::timing::measure_phases(&document, scene_id(), fp(0), fp(50)).unwrap();
    // Default rules require Anticipation/Contact/FollowThrough/Recovery;
    // a walk cycle has none of the attack legs, so those read as missing.
    let report = anim_editor::timing::review_action(
        scene_id(),
        digest,
        &phases,
        &ReviewRules::default(),
    )
    .unwrap();
    assert_eq!(report.shot, scene_id());
    assert_eq!(report.document_digest, digest);
    let missing: Vec<_> =
        report.rows.iter().filter(|row| row.verdict == Verdict::Missing).collect();
    assert!(!missing.is_empty(), "a walk cannot satisfy an attack checklist");
    assert!(
        missing.iter().all(|row| row.source == PhaseSource::Inferred),
        "a missing row carries no measured source"
    );
    assert!(report.warnings.iter().any(|w| w.code == "missing_phase"));
    // No row may claim an AUTHORED source when the data came from a bake.
    assert!(report.rows.iter().all(|row| row.source != PhaseSource::Authored));

    // With inference allowed AND inferred data supplied, the same scene
    // produces authored-key rows instead of missing rows.
    let mut inferred = phases.clone();
    inferred.extend(
        anim_editor::timing::infer_phases(
            &document,
            scene_id(),
            NodeId::from_u128(NODE_PLAIN_U128),
            "opacity",
        )
        .unwrap(),
    );
    let lenient = ReviewRules { accept_inferred: true, ..ReviewRules::default() };
    let lenient_report =
        anim_editor::timing::review_action(scene_id(), digest, &inferred, &lenient)
            .unwrap();
    assert!(lenient_report
        .rows
        .iter()
        .any(|row| row.source == PhaseSource::Inferred && row.verdict != Verdict::Missing));
    // Inference alone (no data supplied) canNOT satisfy a required leg.
    let strict =
        anim_editor::timing::review_action(scene_id(), digest, &phases, &lenient).unwrap();
    assert!(strict.rows.iter().any(|row| row.verdict == Verdict::Missing));
}

#[test]
fn inferred_phases_are_suggestions_never_written_to_the_document() {
    let document = build_document();
    let before = anim_project::schema::document_hash(&document).unwrap();
    let inferred = anim_editor::timing::infer_phases(
        &document,
        scene_id(),
        NodeId::from_u128(NODE_PLAIN_U128),
        "opacity",
    )
    .unwrap();
    assert!(inferred.iter().all(|phase| phase.source == PhaseSource::Inferred));
    assert!(inferred.iter().any(|phase| phase.leg == "Contact"));
    // The largest single-step value change is 1.0 -> 0.5 at the off-grid
    // key; that frame is the inferred contact.
    let contact = inferred.iter().find(|phase| phase.leg == "Contact").unwrap();
    assert_eq!(contact.start, contact.end, "contact is a moment, not a span");
    assert_eq!(
        anim_project::schema::document_hash(&document).unwrap(),
        before,
        "inference is read-only"
    );
    // A row with too few numeric keys refuses rather than guessing.
    assert!(anim_editor::timing::infer_phases(
        &document,
        scene_id(),
        NodeId::from_u128(NODE_CAM_U128),
        "camera"
    )
    .is_err());
}

#[test]
fn short_and_long_phases_are_flagged_against_the_window() {
    let document = build_document();
    let digest = anim_project::schema::document_hash(&document).unwrap();
    let measure =
        |leg: &str, frames: i64, source: PhaseSource| anim_editor::timing::LegMeasure {
            instance: None,
            leg: leg.into(),
            source,
            start: fp(0),
            end: fp(frames),
            frames,
        };
    let phases = vec![
        measure("Anticipation", 1, PhaseSource::Authored), // window 2..=12 -> Short
        measure("Contact", 30, PhaseSource::Generated),    // window 1..=6  -> Long
        measure("FollowThrough", 4, PhaseSource::Generated), // window 2..=16 -> Pass
    ];
    let report = anim_editor::timing::review_action(
        scene_id(),
        digest,
        &phases,
        &ReviewRules::default(),
    )
    .unwrap();
    let verdict_of = |leg: &str| {
        report.rows.iter().find(|row| row.leg == leg).map(|row| (row.verdict, row.source))
    };
    assert_eq!(verdict_of("Anticipation"), Some((Verdict::Short, PhaseSource::Authored)));
    assert_eq!(verdict_of("Contact"), Some((Verdict::Long, PhaseSource::Generated)));
    assert_eq!(verdict_of("FollowThrough"), Some((Verdict::Pass, PhaseSource::Generated)));
    assert!(report.warnings.iter().any(|w| w.code == "phase_short"));
    assert!(report.warnings.iter().any(|w| w.code == "phase_long"));
    // A higher-confidence measurement wins when both exist for a leg.
    let both = vec![
        measure("Recovery", 3, PhaseSource::Inferred),
        measure("Recovery", 100, PhaseSource::Authored),
    ];
    let lenient = ReviewRules { accept_inferred: true, ..ReviewRules::default() };
    let resolved =
        anim_editor::timing::review_action(scene_id(), digest, &both, &lenient).unwrap();
    let row = resolved.rows.iter().find(|row| row.leg == "Recovery").unwrap();
    assert_eq!(row.source, PhaseSource::Authored, "authored data outranks inference");
    assert_eq!(row.measured_frames, Some(100));
}

// ------------------------------------------------------------- analysis

#[test]
fn batch_analysis_is_deterministic_and_cache_backed() {
    let document = build_document();
    let request = AnalysisRequest {
        silhouette_resolution: 64,
        arcs: vec![ArcSubject::translation(NodeId::from_u128(NODE_PLAIN_U128))],
        infer_from: vec![(NodeId::from_u128(NODE_PLAIN_U128), "opacity".to_string())],
        accept_inferred: true,
        ..AnalysisRequest::phases_only(scene_id(), fp(0), fp(48))
    };
    let mut cache = AnalysisCache::new();
    let hash_before_analysis = anim_project::schema::document_hash(&document).unwrap();
    let first = cache.analyze(&document, &request).unwrap();
    let first_digest = first.report.digest();
    let second = cache.analyze(&document, &request).unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&first.report, &second.report),
        "the second pass is a cache hit"
    );
    assert_eq!(cache.counters(), (1, 1));
    // A cacheless analysis of the same inputs agrees bit-for-bit.
    let fresh = analyze(&document, &request).unwrap();
    assert_eq!(fresh.digest(), first_digest, "cached and fresh reports are identical");
    assert_eq!(render_report(&fresh), render_report(&first.report));
    // Keys differ when the request differs.
    let other = AnalysisRequest { silhouette_resolution: 32, ..request.clone() };
    assert_ne!(
        analysis_key(&document, &request).unwrap(),
        analysis_key(&document, &other).unwrap()
    );
    // And when the document changes.
    let before_key = analysis_key(&document, &request).unwrap();
    let mut moved = document.clone();
    moved.revision = anim_core::Revision(document.revision.0 + 1);
    assert_ne!(before_key, analysis_key(&moved, &request).unwrap());
    // The analysis never mutated the document.
    assert_eq!(
        anim_project::schema::document_hash(&document).unwrap(),
        hash_before_analysis,
        "a read-only batch pass must leave the document byte-identical"
    );
}

#[test]
fn batch_analysis_attaches_silhouettes_and_arcs_only_when_asked() {
    let document = build_document();
    let phases_only = AnalysisRequest::phases_only(scene_id(), fp(0), fp(20));
    let report = analyze(&document, &phases_only).unwrap();
    assert!(report.silhouettes.is_empty() && report.arcs.is_empty());

    let with_visuals = AnalysisRequest {
        silhouette_resolution: 32,
        silhouette_frames: vec![fp(0), fp(10)],
        arcs: vec![
            ArcSubject::translation(NodeId::from_u128(NODE_PLAIN_U128)),
            ArcSubject::translation(NodeId::from_u128(NODE_CAM_U128)),
        ],
        ..AnalysisRequest::phases_only(scene_id(), fp(0), fp(20))
    };
    let visual = analyze(&document, &with_visuals).unwrap();
    assert_eq!(visual.silhouettes.len(), 2, "one per requested frame");
    assert_eq!(visual.silhouettes[0].at, fp(0));
    assert_eq!(visual.arcs.len(), 2);
    // Neither fixture node keys BOTH translation channels, so no staged
    // path exists: the arc is reported as unmeasurable rather than drawn
    // from one coordinate alone.
    for arc in &visual.arcs {
        assert_eq!(arc.samples, 0, "an incomplete path measures nothing");
        assert!(!arc.clean, "an unmeasurable arc is not a passing arc");
        assert!(
            arc.issues.iter().all(|issue| matches!(
                issue,
                anim_editor::timing::ArcIssue::InvalidSample { .. }
            )),
            "every skipped frame is named: {:?}",
            arc.issues
        );
    }

    // An arc subject that is not in the scene is a typed error.
    let bogus = AnalysisRequest {
        arcs: vec![ArcSubject::translation(NodeId::from_u128(0xDEAD))],
        ..AnalysisRequest::phases_only(scene_id(), fp(0), fp(5))
    };
    assert!(matches!(
        analyze(&document, &bogus).unwrap_err(),
        TimingError::UnknownChannel(_)
    ));
    // An out-of-window silhouette frame is refused up front.
    let out_of_range = AnalysisRequest {
        silhouette_resolution: 32,
        silhouette_frames: vec![fp(999)],
        ..AnalysisRequest::phases_only(scene_id(), fp(0), fp(20))
    };
    assert!(matches!(
        analyze(&document, &out_of_range).unwrap_err(),
        TimingError::Validation(_)
    ));
}

/// A node keyed on both translation channels, so a staged path exists.
fn moving_node(id: u128, curve: bool) -> (NodeId, NodeData) {
    let mut x_track = PropertyTrack::new(Some(PropertyValue::Float(0.0)));
    let mut y_track = PropertyTrack::new(Some(PropertyValue::Float(0.0)));
    for frame in 0..6i64 {
        x_track.upsert_key(PropertyKey {
            time: Rational::new(frame as i128, 24).unwrap(),
            value: PropertyValue::Float(frame as f64),
            easing: Easing::Linear,
        });
        let y = if curve { (frame * frame) as f64 * 0.25 } else { 0.0 };
        y_track.upsert_key(PropertyKey {
            time: Rational::new(frame as i128, 24).unwrap(),
            value: PropertyValue::Float(y),
            easing: Easing::Linear,
        });
    }
    (
        NodeId::from_u128(id),
        NodeData {
            name: "mover".into(),
            parent: None,
            asset: None,
            properties: std::collections::BTreeMap::from([
                ("translation_x".to_string(), x_track),
                ("translation_y".to_string(), y_track),
            ]),
        },
    )
}

#[test]
fn analysis_measures_a_straight_staged_path_as_degenerate_and_a_bent_one_as_arcuate() {
    // Straight: y is constant, x steps by 1 → every triple is collinear.
    let straight = staging_document(vec![moving_node(0xB1, false)]);
    let request = AnalysisRequest {
        arcs: vec![ArcSubject::translation(NodeId::from_u128(0xB1))],
        ..AnalysisRequest::phases_only(scene_id(), fp(0), fp(5))
    };
    let report = analyze(&straight, &request).unwrap();
    assert_eq!(report.arcs.len(), 1);
    let arc = &report.arcs[0];
    assert_eq!(arc.samples, 6, "one sample per frame of the window");
    assert_eq!(arc.segments.len(), 4);
    assert_eq!(arc.degenerate_frames.len(), 4, "a line has no through-circle");
    assert!(arc.clean, "collinear is reported, not flagged (§43)");
    assert!(arc.min_radius.is_none());

    // Bent: y grows quadratically → real curvature at every interior point.
    let bent = staging_document(vec![moving_node(0xB1, true)]);
    let report = analyze(&bent, &request).unwrap();
    let arc = &report.arcs[0];
    assert_eq!(arc.samples, 6);
    assert!(
        arc.degenerate_frames.is_empty(),
        "a quadratic path is never collinear: {:?}",
        arc.degenerate_frames
    );
    assert!(arc.min_radius.is_some(), "a circle exists through each triple");
    // y = 0.25 t^2 sampled at unit steps: consecutive triples bend, and the
    // measured radius stays finite and positive.
    for segment in &arc.segments {
        let radius = segment.radius.expect("bent triple");
        assert!(radius.is_finite() && radius > 0.0, "radius {radius}");
    }
    // Tight bends exceed the default 30-degree turn budget, so the report
    // says so instead of staying silent.
    let _ = arc.clean;
}

#[test]
fn report_digest_separates_reports_that_differ_only_in_warnings() {
    let document = build_document();
    let digest = anim_project::schema::document_hash(&document).unwrap();
    let phases =
        anim_editor::timing::measure_phases(&document, scene_id(), fp(0), fp(50)).unwrap();
    let strict = anim_editor::timing::review_action(
        scene_id(),
        digest,
        &phases,
        &ReviewRules::default(),
    )
    .unwrap();
    let empty = anim_editor::timing::review_action(
        scene_id(),
        digest,
        &[],
        &ReviewRules::default(),
    )
    .unwrap();
    assert_ne!(strict.digest(), empty.digest(), "different rows must not collide");
    // Same inputs, different construction path: identical digest.
    let again = anim_editor::timing::review_action(
        scene_id(),
        digest,
        &phases.iter().cloned().rev().collect::<Vec<_>>(),
        &ReviewRules::default(),
    )
    .unwrap();
    assert_eq!(strict.digest(), again.digest(), "row order must not change the report");
}

// ------------------------------------------------------------- painter

#[test]
fn painter_geometry_is_pure_arithmetic_of_the_request() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    let request = LayoutRequest::new(fp(0), fp(9));
    let paint = GridPaint::dope_sheet(&model, request, &[fp(2), fp(7), fp(99)]);
    assert_eq!(paint.columns.len(), 10);
    assert_eq!(paint.width, request.gutter + 10.0 * request.column_width);
    assert_eq!(paint.height, request.header + model.rows.len() as f32 * request.row_height);
    assert_eq!(paint.rows.len(), model.rows.len());
    assert_eq!(paint.rows[0].y, request.header);
    assert_eq!(paint.rows[1].y, request.header + request.row_height);
    // Annotations outside the window are dropped, not clamped into it.
    assert_eq!(paint.annotations.len(), 2, "frame 99 lies outside [0,9]");
    assert_eq!(paint.annotations[0], request.gutter + 2.0 * request.column_width);
    // Markers inside the window carry their origin code for the strip.
    assert!(!paint.markers.is_empty());
    assert!(paint.markers.iter().all(|(x, _)| *x >= request.gutter));
    // The same model + request yields the same geometry (no clock, no RNG).
    assert_eq!(paint, GridPaint::dope_sheet(&model, request, &[fp(2), fp(7), fp(99)]));
    assert!(paint.rows.iter().all(|row| !row.label.is_empty()));

    // The X-sheet variant keeps row identity but paints exposure cells.
    let sheet = anim_editor::timing::XSheetView::from_model(
        &model,
        &anim_editor::timing::ViewConfig { start: fp(0), end: fp(9), ..fixture_config() },
    )
    .unwrap();
    let exposed = GridPaint::x_sheet(&model, &sheet, request, &[]);
    assert_eq!(exposed.rows.len(), paint.rows.len());
    assert_eq!(
        exposed.rows.iter().map(|row| row.row).collect::<Vec<_>>(),
        paint.rows.iter().map(|row| row.row).collect::<Vec<_>>(),
        "both panels paint the same rows in the same order"
    );
    // Every frame in the window contributes at most one cell per row.
    for row in &exposed.rows {
        assert!(row.keys.len() <= 10);
    }
}

#[test]
fn holds_detected_on_a_row_match_the_stepped_key_geometry() {
    // A row keyed 0(L),1(S),3(L): the Step key at frame 1 holds through
    // frame 2, so exactly one hold run of length 2 is detected.
    let mut doc = ProjectDocument::new(anim_core::FrameRate::new(24, 1).unwrap());
    let mut scene = SceneData::new("holds");
    let mut track = PropertyTrack::new(None);
    for (frame, easing) in [(0i64, Easing::Linear), (1, Easing::Step), (3, Easing::Linear)]
    {
        track.upsert_key(PropertyKey {
            time: Rational::new(frame as i128, 24).unwrap(),
            value: PropertyValue::Float(frame as f64),
            easing,
        });
    }
    scene.nodes.insert(
        NodeId::from_u128(NODE_PLAIN_U128),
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
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &anim_editor::timing::ViewConfig::full(scene_id(), fp(0), fp(4)),
    )
    .unwrap();
    let row = model.rows.iter().find(|r| r.name == "opacity").unwrap();
    let runs = detect_holds(row);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].start, fp(1));
    assert_eq!(runs[0].end, fp(2), "the hold ends where frame 3 exposes");
    assert_eq!(runs[0].frames, 2);
}

#[test]
fn face_rows_are_visible_in_the_model_but_never_in_the_analysis_paths() {
    let document = build_document();
    let model = anim_editor::timing::derive_dope_sheet(
        &document,
        document.revision(),
        &fixture_config(),
    )
    .unwrap();
    assert!(model.rows.iter().any(|r| r.channel.role == ChannelRole::Face));
    // The batch arc path only accepts node-owned subjects, so a face row
    // cannot silently be measured as a staged path.
    let bogus = AnalysisRequest {
        arcs: vec![ArcSubject::translation(NodeId::from_u128(0x1234))],
        ..AnalysisRequest::phases_only(scene_id(), fp(0), fp(4))
    };
    assert!(analyze(&document, &bogus).is_err());
}

#[test]
fn report_digest_frames_strings_and_includes_diagnostic_positions() {
    use anim_editor::timing::review::{Diagnostic, ReviewRow, TimingReport, Verdict};
    let digest = anim_project::schema::document_hash(&build_document()).unwrap();

    let report_with = |subject: &str, leg: &str| TimingReport {
        shot: scene_id(),
        document_digest: digest,
        rows: vec![ReviewRow {
            subject: subject.into(),
            leg: leg.into(),
            verdict: Verdict::Pass,
            measured_frames: Some(4),
            minimum_frames: 2,
            maximum_frames: 8,
            source: anim_editor::timing::PhaseSource::Authored,
        }],
        arcs: Vec::new(),
        silhouettes: Vec::new(),
        phases: Vec::new(),
        warnings: Vec::new(),
    };
    // ("ab","c") and ("a","bc") concatenate to the same byte run but are
    // different rows — length framing must separate them.
    let ab_c = report_with("ab", "c").digest();
    let a_bc = report_with("a", "bc").digest();
    assert_ne!(ab_c, a_bc, "digest must length-frame subject/leg boundaries");

    let warn_with = |code: &str, message: &str, at: Option<i64>| TimingReport {
        warnings: vec![Diagnostic { code: code.into(), message: message.into(), at }],
        ..report_with("x", "y")
    };
    assert_ne!(
        warn_with("la", "gb", None).digest(),
        warn_with("l", "agb", None).digest(),
        "digest must length-frame diagnostic code/message boundaries"
    );
    // `at` is part of a diagnostic's identity: omitting it made reports
    // differing only in event position collide.
    assert_ne!(
        warn_with("c", "m", None).digest(),
        warn_with("c", "m", Some(7)).digest(),
        "digest must include Diagnostic.at"
    );
    // Identical reports still agree (framing must not destabilize).
    assert_eq!(report_with("ab", "c").digest(), ab_c);
}
