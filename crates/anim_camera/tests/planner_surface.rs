mod common;

use anim_camera::authored::sample_authored_camera;
use anim_camera::choreography::{
    OverrideField, OverrideKeyframe, OverrideKeyframeId, OverrideValue, PlanCueKind, ShotId,
};
use anim_commands::{registry::command_from_value, CommandProcessor};
use anim_core::NodeId;
use common::*;

#[test]
fn proposal_is_read_only_and_publishes_once_through_undo_redo_and_reopen() {
    let (document, scene) = fixture();
    let mut processor = CommandProcessor::new(document.clone());
    let mut planner = planner();
    planner
        .set_override(OverrideKeyframe {
            id: OverrideKeyframeId(4),
            shot_id: ShotId(0),
            field: OverrideField::Fov,
            value: OverrideValue::Fov(ratio(60, 1)),
            frame_range: (frame(14), frame(18)),
        })
        .unwrap();

    let mut request = input(processor.document(), scene);
    request.cues.push(cue(55, 9, 10, PlanCueKind::Contact));
    let plan_before = planner.clone();
    let proposal = planner.dry_run(&request).unwrap();
    assert_eq!(planner, plan_before);
    assert_eq!(processor.document(), &document);
    assert_eq!(processor.undo_depth(), 0);

    let camera = serde_json::to_value(&proposal.camera).unwrap();
    let wire = serde_json::json!({
        "type": "set_camera", "scene_id": scene, "node_id": request.camera_node, "camera": camera
    });
    assert!(
        matches!(command_from_value(&wire).unwrap(), anim_commands::Command::SetCamera { camera: Some(ref track), .. } if track == &proposal.camera)
    );
    planner.apply_proposal(proposal.clone(), &mut processor).unwrap();
    assert_eq!(processor.undo_depth(), 1);
    assert_eq!(planner.plan_query(), &proposal.segments);
    assert_eq!(processor.document().scenes[&scene].shot_board, proposal.shot_board);
    let track = &processor.document().scenes[&scene].authored_cameras[&request.camera_node];
    assert_eq!(track, &proposal.camera);
    for (at, expected) in [(13, 45), (14, 60), (17, 60), (18, 45), (60, 45)] {
        assert_eq!(
            sample_authored_camera(track, frame(at), request.aspect)
                .unwrap()
                .params
                .fov_vertical,
            ratio(expected, 1)
        );
    }
    assert_eq!(track.keys, request.camera.keys, "base track changes outside its plan");

    let bytes = anim_project::canonical_json(processor.document()).unwrap();
    let reopened: anim_project::ProjectDocument = serde_json::from_slice(&bytes).unwrap();
    anim_project::schema::validate_document(&reopened).unwrap();
    let mut reopened_input = input(&reopened, scene);
    reopened_input.cues = request.cues.clone();
    let reopened_plan = common::planner().dry_run(&reopened_input).unwrap();
    assert_eq!(reopened_plan.camera, proposal.camera);
    assert_eq!(reopened_plan.shot_board, proposal.shot_board);

    processor.undo().unwrap();
    assert_eq!(processor.document().scenes[&scene], document.scenes[&scene]);
    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene], reopened.scenes[&scene]);
    let mut refreshed = input(processor.document(), scene);
    refreshed.cues = request.cues;
    let revision = processor.document().revision;
    planner.run(&refreshed, &mut processor).unwrap();
    assert_eq!(processor.document().revision, revision, "identical plan added an edit");
    assert_eq!(processor.undo_depth(), 1);
}

#[test]
fn stale_and_invalid_proposals_leave_both_processor_and_planner_unchanged() {
    let (document, scene) = fixture();
    let mut processor = CommandProcessor::new(document.clone());
    let mut planner = planner();
    let request = input(&document, scene);
    let mut broken = planner.dry_run(&request).unwrap();
    broken.shot_board.shots[0].camera = NodeId::from_u128(100);
    let before = planner.clone();
    assert!(planner.apply_proposal(broken, &mut processor).is_err());
    assert_eq!(planner, before);
    assert_eq!(processor.document(), &document);
    assert_eq!(processor.undo_depth(), 0);

    planner.run(&request, &mut processor).unwrap();
    let committed = processor.document().clone();
    let before = planner.clone();
    assert!(planner
        .run(&request, &mut processor)
        .unwrap_err()
        .to_string()
        .contains("revision"));
    assert_eq!(processor.document(), &committed);
    assert_eq!(planner, before);
}

#[test]
fn protected_fields_are_typed_and_clear_only_the_requested_channel() {
    let mut planner = planner();
    for (id, shot, field, value) in [
        (1, 10, OverrideField::Fov, OverrideValue::Fov(ratio(59, 1))),
        (2, 10, OverrideField::OrthoSize, OverrideValue::OrthoSize(ratio(5, 1))),
        (3, 20, OverrideField::Fov, OverrideValue::Fov(ratio(50, 1))),
        (1, 10, OverrideField::Fov, OverrideValue::Fov(ratio(60, 1))),
    ] {
        planner
            .set_override(OverrideKeyframe {
                id: OverrideKeyframeId(id),
                shot_id: ShotId(shot),
                field,
                value,
                frame_range: (frame(1), frame(8)),
            })
            .unwrap();
    }
    assert_eq!(
        planner.overrides[&OverrideKeyframeId(1)].value,
        OverrideValue::Fov(ratio(60, 1))
    );
    let mut mismatched = planner.overrides[&OverrideKeyframeId(1)].clone();
    mismatched.field = OverrideField::Position;
    assert!(planner.set_override(mismatched).is_err());
    planner.clear_override(ShotId(10), OverrideField::Fov);
    assert_eq!(
        planner.overrides.keys().copied().collect::<Vec<_>>(),
        vec![OverrideKeyframeId(2), OverrideKeyframeId(3)]
    );
}
