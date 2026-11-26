mod common;

use anim_camera::authored::sample_authored_camera;
use anim_camera::choreography::{
    OverrideField, OverrideKeyframe, OverrideKeyframeId, OverrideValue, PlanCueKind,
    PlanDiagnostic, ReplanToken, RuleSource, SelectionReason, ShotId,
};
use anim_commands::CommandProcessor;
use anim_core::NodeId;
use anim_project::schema::camera::ProjectionMode;
use common::*;
use glam::{DVec3, Vec3};

#[test]
fn exact_gap_priority_and_stable_ties_never_remove_an_explicit_cut() {
    let (doc, scene) = fixture();
    let mut req = input(&doc, scene);
    req.cues = vec![
        cue(1, 7, 0, PlanCueKind::ExplicitCut),
        cue(2, 8, 0, PlanCueKind::ExplicitCut),
        cue(12, 12, 100, PlanCueKind::Contact),
        cue(13, 13, 90, PlanCueKind::Action),
        cue(18, 18, 1, PlanCueKind::Action),
        cue(20, 20, 10, PlanCueKind::Action),
        cue(26, 26, 9, PlanCueKind::Action),
        cue(28, 28, 9, PlanCueKind::Action),
        cue(42, 34, 9, PlanCueKind::Action),
        cue(41, 34, 9, PlanCueKind::Action),
    ];
    // Just under four frames from the cut at 34, even at a fractional tick.
    let mut fractional = cue(38, 38, 8, PlanCueKind::Action);
    fractional.at = anim_core::FramePos::new(37, ratio(999_999, 1_000_000)).unwrap();
    req.cues.push(fractional);

    let planner = planner();
    let plan = planner.dry_run(&req).unwrap();
    assert_eq!(
        plan.shot_board.shots.iter().map(|shot| shot.start.frame()).collect::<Vec<_>>(),
        vec![0, 7, 8, 12, 20, 26, 34]
    );
    for (loser, winner) in [(13, 12), (18, 20), (28, 26), (42, 41), (38, 41)] {
        assert!(
            plan.conflicts.iter().any(|conflict| conflict.winning_boundary == Some(winner)
                && conflict.suppressed_boundaries == [loser]),
            "missing conflict {loser} vs {winner}"
        );
    }
    req.cues.reverse();
    let reordered = planner.dry_run(&req).unwrap();
    assert_eq!(plan, reordered);
}

#[test]
fn contact_pair_fits_landscape_and_portrait_in_both_projections() {
    let (doc, scene) = fixture();
    let mut req = input(&doc, scene);
    req.cues = vec![cue(50, 0, 10, PlanCueKind::Contact)];
    let planner = planner();
    let mut size = Vec::new();
    for projection in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
        req.camera.projection = projection;
        for aspect in [ratio(16, 9), ratio(9, 16)] {
            req.aspect = aspect;
            let plan = planner.dry_run(&req).unwrap();
            let segment = &plan.segments[0];
            assert_eq!(segment.subject.reason, SelectionReason::Contact);
            assert_eq!(segment.subject.primary, Some(NodeId::from_u128(ACTOR)));
            assert_eq!(segment.subject.secondary, Some(NodeId::from_u128(PARTNER)));
            size.push(if projection == ProjectionMode::Perspective {
                -segment.camera_solution.position.z
            } else {
                segment.camera_solution.ortho_size.unwrap().to_f64()
            });
            let lens = sample_authored_camera(&plan.camera, frame(0), aspect).unwrap();
            for subject in req.samples[0].subjects.values() {
                for x in [subject.min.x, subject.max.x] {
                    for y in [subject.min.y, subject.max.y] {
                        for z in [subject.min.z, subject.max.z] {
                            let clip = lens.view_proj
                                * Vec3::new(x as f32, y as f32, z as f32).extend(1.0);
                            assert!(
                                clip.w > 0.0
                                    && clip.x.abs() <= clip.w
                                    && clip.y.abs() <= clip.w,
                                "{projection:?} at {aspect}: {clip:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(size[1] > size[0]);
    assert!(size[3] > size[2]);
}

#[test]
fn subject_selection_prefers_authored_then_contact_action_and_beat() {
    let (doc, scene) = fixture();
    let mut req = input(&doc, scene);
    let planner = planner();
    let subject = |req: &anim_camera::choreography::PlanInput| {
        planner.dry_run(req).unwrap().segments[0].subject.clone()
    };
    let actor = NodeId::from_u128(ACTOR);
    let partner = NodeId::from_u128(PARTNER);
    assert_eq!(subject(&req).primary, Some(actor));
    let mut beat = cue(51, 0, 1000, PlanCueKind::Beat);
    beat.primary = Some(partner);
    req.cues.push(beat);
    assert_eq!(subject(&req).primary, Some(partner));
    assert_eq!(subject(&req).reason, SelectionReason::AnimationBeat);
    req.cues.push(cue(52, 0, 0, PlanCueKind::Action));
    assert_eq!(subject(&req).primary, Some(actor));
    assert_eq!(subject(&req).reason, SelectionReason::CombatActive);
    req.cues.push(cue(53, 0, -1, PlanCueKind::Contact));
    assert_eq!(subject(&req).reason, SelectionReason::Contact);
    let mut movement = anim_project::schema::camera::CameraMovementV1::default();
    movement.subjects.primary = Some(partner);
    req.camera.movement = Some(Box::new(movement));
    assert_eq!(subject(&req).primary, Some(partner));
    assert_eq!(subject(&req).reason, SelectionReason::Authored);
}

#[test]
fn missing_subject_is_reported_and_a_protected_position_can_cross_the_axis() {
    let (doc, scene) = fixture();
    let mut req = input(&doc, scene);
    let mut planner = planner();
    let mut hidden = req.clone();
    for sample in &mut hidden.samples {
        sample.subjects.remove(&NodeId::from_u128(ACTOR));
        sample.subjects.remove(&NodeId::from_u128(PARTNER));
    }
    let missing = planner.dry_run(&hidden).unwrap();
    assert_eq!(missing.segments[0].subject.primary, None);
    assert!(matches!(
        missing.diagnostics.as_slice(),
        [PlanDiagnostic::MissingSubject { .. }]
    ));
    req.cues = vec![
        cue(51, 0, 10, PlanCueKind::Contact),
        cue(52, 8, 10, PlanCueKind::Contact),
        cue(53, 16, 10, PlanCueKind::Contact),
    ];
    for (id, start, end, y) in [(1, 0, 8, -2.0), (2, 16, 60, 2.0)] {
        planner
            .set_override(OverrideKeyframe {
                id: OverrideKeyframeId(id),
                shot_id: ShotId(0),
                field: OverrideField::Position,
                value: OverrideValue::Position(DVec3::new(0.0, y, -15.0)),
                frame_range: (frame(start), frame(end)),
            })
            .unwrap();
    }
    let plan = planner.dry_run(&req).unwrap();
    assert!(plan.segments[1].camera_solution.position.y < 0.0);
    assert!(plan
        .conflicts
        .iter()
        .any(|record| record.winning_rule == RuleSource::ScreenDirection));
    assert!(plan.segments[2].camera_solution.position.y > 0.0);
    assert!(plan
        .conflicts
        .iter()
        .any(|record| record.winning_rule == RuleSource::Override
            && record.suppressed == [RuleSource::ScreenDirection]));
}

#[test]
fn protected_cut_cannot_move_or_crowd_an_explicit_cut() {
    let (doc, scene) = fixture();
    let mut req = input(&doc, scene);
    req.cues = vec![
        cue(50, 8, 10, PlanCueKind::ExplicitCut),
        cue(51, 18, 10, PlanCueKind::Action),
    ];
    let mut planner = planner();
    let initial = planner.dry_run(&req).unwrap();
    for (index, at) in [(1, 9), (2, 10)] {
        planner
            .set_override(OverrideKeyframe {
                id: OverrideKeyframeId(1),
                shot_id: initial.segments[index].shot_id,
                field: OverrideField::CutTiming,
                value: OverrideValue::CutTiming(frame(at)),
                frame_range: (frame(5), frame(24)),
            })
            .unwrap();
        assert!(matches!(
            planner.dry_run(&req),
            Err(anim_camera::CameraError::ShotConflict(_))
        ));
    }
    let id = initial.segments[2].shot_id;
    planner
        .set_override(OverrideKeyframe {
            id: OverrideKeyframeId(1),
            shot_id: id,
            field: OverrideField::CutTiming,
            value: OverrideValue::CutTiming(frame(22)),
            frame_range: (frame(5), frame(24)),
        })
        .unwrap();
    let moved = planner.dry_run(&req).unwrap();
    assert_eq!(moved.segments[2].start, frame(22));
    assert_eq!(moved.segments[2].shot_id, id);
}

#[test]
fn incremental_replan_matches_full_and_keeps_unchanged_shot_identities() {
    let (doc, scene) = fixture();
    let mut incremental = CommandProcessor::new(doc.clone());
    let mut p = planner();
    let cues = vec![
        cue(1, 8, 0, PlanCueKind::ExplicitCut),
        cue(2, 20, 0, PlanCueKind::ExplicitCut),
        cue(3, 32, 0, PlanCueKind::ExplicitCut),
        cue(4, 44, 0, PlanCueKind::ExplicitCut),
    ];
    let mut initial = input(incremental.document(), scene);
    initial.cues = cues.clone();
    p.run(&initial, &mut incremental).unwrap();
    let before = p.segments.clone();

    let mut request = input(incremental.document(), scene);
    request.cues = cues;
    for sample in &mut request.samples[20..32] {
        let actor = sample.subjects.get_mut(&NodeId::from_u128(ACTOR)).unwrap();
        let delta = DVec3::new(4.0, 3.0, 0.0);
        actor.origin += delta;
        actor.min += delta;
        actor.max += delta;
    }
    let mut fresh = CommandProcessor::new(incremental.document().clone());
    let mut full = planner();
    full.replan_all(&request, &mut fresh).unwrap();
    p.replan_from(
        ReplanToken {
            id: Default::default(),
            affected_start: frame(20),
            affected_end: frame(32),
            reason: "position edit".into(),
        },
        &request,
        &mut incremental,
    )
    .unwrap();

    assert_eq!(p.plan_query(), full.plan_query());
    assert_eq!(incremental.document(), fresh.document());
    assert_eq!(&p.segments[..2], &before[..2]);
    assert_eq!(&p.segments[3..], &before[3..]);
    assert_ne!(p.segments[2].camera_solution, before[2].camera_solution);
    assert_eq!(p.segments[2].id, before[2].id);
}
