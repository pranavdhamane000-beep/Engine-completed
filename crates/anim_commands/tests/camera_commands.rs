use anim_commands::envelope::CommandEnvelope;
use anim_commands::{registry, CommandProcessor};
use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::camera::{AuthoredCamera, CameraKey, ProjectionMode};
use anim_project::{
    canonical_json, Easing, NodeData, ProjectDocument, PropertyTrack, PropertyValue,
    SceneData,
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
        projection: ProjectionMode::Orthographic,
        ortho_height: Rational::new(10, 1).unwrap(),
        near: 0.1,
        far: 100.0,
        close_up: false,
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
