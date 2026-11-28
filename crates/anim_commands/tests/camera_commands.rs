use anim_commands::envelope::CommandEnvelope;
use anim_commands::{registry, CommandProcessor};
use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::camera::{
    AuthoredCamera, CameraKey, CameraMovementV1, ProjectionMode, ShotBoardV1,
    ShotTransitionV1, ShotV1,
};
use anim_project::{
    canonical_json, load_document, save_atomic, Easing, NodeData, ProjectDocument,
    PropertyTrack, PropertyValue, SceneData,
};

#[test]
fn camera_command_round_trips_and_rejects_invalid_tracks_atomically() {
    let mut document = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    let scene_id = SceneId::from_u128(1);
    let node_id = NodeId::from_u128(2);
    let mut scene = SceneData::new("camera");
    scene.nodes.insert(
        node_id,
        NodeData {
            name: "camera".into(),
            parent: None,
            asset: None,
            properties: [(
                anim_project::property::PROPERTY_CAMERA.into(),
                PropertyTrack { default: Some(PropertyValue::Bool(true)), keys: vec![] },
            )]
            .into(),
        },
    );
    document.scenes.insert(scene_id, scene.clone());
    let legacy = canonical_json(&document).unwrap();
    assert!(!String::from_utf8_lossy(&legacy).contains("authored_cameras"));
    let decoded = serde_json::from_slice(&legacy).unwrap();
    assert_eq!(canonical_json(&decoded).unwrap(), legacy);

    let mut processor = CommandProcessor::new(document);
    let key = CameraKey {
        at: FramePos::from_f64(0.0),
        position: [0.0, 0.0, -5.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        roll: 0.0,
        fov_vertical: Rational::new(45, 1).unwrap(),
        easing: Easing::Linear,
    };
    let mut camera = AuthoredCamera {
        plan: None,
        projection: ProjectionMode::Orthographic,
        ortho_height: Rational::new(10, 1).unwrap(),
        near: 0.1,
        far: 100.0,
        close_up: false,
        movement: None,
        keys: vec![key.clone(), CameraKey { at: FramePos::from_f64(2.0), ..key.clone() }],
    };
    let command = |node_id: NodeId, camera: &AuthoredCamera| {
        registry::command_from_value(&serde_json::json!({
            "type": "set_camera", "scene_id": scene_id, "node_id": node_id, "camera": camera,
        })).unwrap()
    };
    let apply = |processor: &mut CommandProcessor, node_id, camera: &AuthoredCamera| {
        processor.apply(CommandEnvelope::new(
            processor.document(),
            "set camera",
            vec![command(node_id, camera)],
        ))
    };
    apply(&mut processor, node_id, &camera).unwrap();
    let authored = canonical_json(processor.document()).unwrap();
    let decoded: ProjectDocument = serde_json::from_slice(&authored).unwrap();
    assert_eq!(decoded.scenes[&scene_id].authored_cameras[&node_id], camera);
    assert_eq!(canonical_json(&decoded).unwrap(), authored);
    let saved_scene = decoded.scenes[&scene_id].clone();
    processor.undo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], scene);
    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], saved_scene);

    let before = canonical_json(processor.document()).unwrap();
    assert!(apply(&mut processor, NodeId::from_u128(99), &camera).is_err());
    camera.near = camera.far;
    assert!(apply(&mut processor, node_id, &camera).is_err());
    camera.near = 0.1;
    camera.keys[1] = key;
    assert!(apply(&mut processor, node_id, &camera).is_err());
    assert_eq!(canonical_json(processor.document()).unwrap(), before);
}

#[test]
fn advanced_camera_and_shot_board_commands_persist_undo_and_invalidate_revision() {
    let mut document = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    let scene_id = SceneId::from_u128(101);
    let camera_node = NodeId::from_u128(102);
    let subject = NodeId::from_u128(103);
    let mut scene = SceneData::new("advanced camera");
    for (node, name, is_camera) in
        [(camera_node, "camera", true), (subject, "subject", false)]
    {
        let mut properties = std::collections::BTreeMap::new();
        if is_camera {
            properties.insert(
                anim_project::property::PROPERTY_CAMERA.into(),
                PropertyTrack { default: Some(PropertyValue::Bool(true)), keys: vec![] },
            );
        }
        scene.nodes.insert(
            node,
            NodeData { name: name.into(), parent: None, asset: None, properties },
        );
    }
    document.scenes.insert(scene_id, scene.clone());
    let mut processor = CommandProcessor::new(document);
    let initial_revision = processor.document().revision;
    let mut movement = CameraMovementV1::default();
    movement.config.active_layers = 1;
    movement.subjects.primary = Some(subject);
    movement.config.orbital.center_node = Some(subject);
    let camera = AuthoredCamera {
        plan: None,
        projection: ProjectionMode::Perspective,
        ortho_height: Rational::new(10, 1).unwrap(),
        near: 0.1,
        far: 100.0,
        close_up: true,
        movement: Some(Box::new(movement)),
        keys: vec![CameraKey {
            at: FramePos::zero(),
            position: [0.0, 0.0, -5.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            roll: 0.2,
            fov_vertical: Rational::new(50, 1).unwrap(),
            easing: Easing::Smooth,
        }],
    };
    let set_camera = registry::command_from_value(&serde_json::json!({
        "type": "set_camera",
        "scene_id": scene_id,
        "node_id": camera_node,
        "camera": camera,
    }))
    .unwrap();
    let outcome = processor
        .apply(CommandEnvelope::new(
            processor.document(),
            "set advanced camera",
            vec![set_camera],
        ))
        .unwrap();
    assert_eq!(outcome.new_revision, initial_revision.checked_add(1).unwrap());
    assert_eq!(
        processor.document().scenes[&scene_id].authored_cameras[&camera_node],
        camera
    );

    let board = ShotBoardV1 {
        version: 1,
        shots: vec![ShotV1 {
            id: NodeId::from_u128(104).0,
            camera: camera_node,
            start: FramePos::new(0, Rational::zero()).unwrap(),
            end: FramePos::new(12, Rational::zero()).unwrap(),
            priority: 3,
            transition_out: Some(ShotTransitionV1::CrossFade {
                duration: Rational::new(2, 1).unwrap(),
            }),
            simulate_when_inactive: true,
            rig_override: None,
        }],
    };
    let set_board = registry::command_from_value(&serde_json::json!({
        "type": "set_shot_board",
        "scene_id": scene_id,
        "board": board,
    }))
    .unwrap();
    let before_board = processor.document().revision;
    let outcome = processor
        .apply(CommandEnvelope::new(
            processor.document(),
            "set shot board",
            vec![set_board],
        ))
        .unwrap();
    assert_eq!(outcome.new_revision, before_board.checked_add(1).unwrap());
    assert_eq!(processor.document().scenes[&scene_id].shot_board, board);

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("camera.anim.json");
    save_atomic(processor.document(), &path).unwrap();
    let reopened = load_document(&path).unwrap();
    assert_eq!(reopened.scenes[&scene_id].authored_cameras[&camera_node], camera);
    assert_eq!(reopened.scenes[&scene_id].shot_board, board);
    assert_eq!(
        canonical_json(&reopened).unwrap(),
        canonical_json(processor.document()).unwrap()
    );

    let scene_with_board = processor.document().scenes[&scene_id].clone();
    processor.undo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id].shot_board, scene.shot_board);
    processor.redo().unwrap();
    assert_eq!(processor.document().scenes[&scene_id], scene_with_board);

    let before_invalid = canonical_json(processor.document()).unwrap();
    let revision_before_invalid = processor.document().revision;
    let mut invalid_camera = camera.clone();
    invalid_camera.movement.as_mut().unwrap().config.orbital.radius = 0.0;
    let invalid = registry::command_from_value(&serde_json::json!({
        "type": "set_camera",
        "scene_id": scene_id,
        "node_id": camera_node,
        "camera": invalid_camera,
    }))
    .unwrap();
    assert!(processor
        .apply(CommandEnvelope::new(processor.document(), "invalid camera", vec![invalid],))
        .is_err());
    let mut invalid_board = board.clone();
    invalid_board.shots[0].camera = NodeId::from_u128(999);
    let invalid = registry::command_from_value(&serde_json::json!({
        "type": "set_shot_board",
        "scene_id": scene_id,
        "board": invalid_board,
    }))
    .unwrap();
    assert!(processor
        .apply(CommandEnvelope::new(
            processor.document(),
            "invalid shot board",
            vec![invalid],
        ))
        .is_err());
    assert_eq!(canonical_json(processor.document()).unwrap(), before_invalid);
    assert_eq!(processor.document().revision, revision_before_invalid);
}
