#![allow(dead_code)]

use anim_camera::authored::camera_stream_id;
use anim_camera::choreography::{
    ActionAwareCameraPlanner, ChoreographyConfig, PlanCue, PlanCueKind, PlanInput,
    PlanSample, PlanSubject,
};
use anim_camera::CameraId;
use anim_core::{FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_project::schema::camera::{AuthoredCamera, CameraKey, ProjectionMode};
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyTrack, PropertyValue, SceneData,
};
use glam::DVec3;

pub const CAMERA: u128 = 1;
pub const ACTOR: u128 = 2;
pub const PARTNER: u128 = 3;

pub fn frame(n: i64) -> FramePos {
    FramePos::new(n, Rational::zero()).unwrap()
}

pub fn ratio(num: i128, den: i128) -> Rational {
    Rational::new(num, den).unwrap()
}

pub fn fixture() -> (ProjectDocument, SceneId) {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    let scene_id = SceneId::from_u128(25);
    let mut scene = SceneData::new("planning fixture");
    for (id, name) in [(CAMERA, "camera"), (ACTOR, "actor"), (PARTNER, "partner")] {
        scene.nodes.insert(
            NodeId::from_u128(id),
            NodeData {
                name: name.into(),
                parent: None,
                asset: None,
                properties: if id == CAMERA {
                    [(
                        anim_project::property::PROPERTY_CAMERA.into(),
                        PropertyTrack::new(Some(PropertyValue::Bool(true))),
                    )]
                    .into()
                } else {
                    Default::default()
                },
            },
        );
    }
    scene.authored_cameras.insert(
        NodeId::from_u128(CAMERA),
        AuthoredCamera {
            projection: ProjectionMode::Perspective,
            ortho_height: ratio(10, 1),
            near: 0.1,
            far: 100.0,
            close_up: false,
            movement: None,
            plan: None,
            keys: vec![CameraKey {
                at: frame(0),
                position: [0.0, 0.0, -10.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.0,
                fov_vertical: ratio(45, 1),
                easing: Easing::Linear,
            }],
        },
    );
    doc.scenes.insert(scene_id, scene);
    (doc, scene_id)
}

pub fn input(doc: &ProjectDocument, scene: SceneId) -> PlanInput {
    let camera_node = NodeId::from_u128(CAMERA);
    let data = &doc.scenes[&scene];
    let subjects = [(ACTOR, -3.0), (PARTNER, 3.0)].map(|(id, x)| {
        let origin = DVec3::new(x, 0.0, 0.0);
        let half_size = DVec3::new(1.0, 1.5, 0.25);
        (
            NodeId::from_u128(id),
            PlanSubject { origin, min: origin - half_size, max: origin + half_size },
        )
    });
    PlanInput {
        project: doc.project_id,
        revision: doc.revision,
        scene,
        camera_node,
        camera: data.authored_cameras[&camera_node].clone(),
        shot_board: data.shot_board.clone(),
        aspect: ratio(16, 9),
        start: frame(0),
        end: frame(60),
        samples: (0..60)
            .map(|n| PlanSample {
                at: frame(n),
                subjects: subjects.into(),
                visible_characters: [NodeId::from_u128(ACTOR), NodeId::from_u128(PARTNER)]
                    .into(),
            })
            .collect(),
        cues: Vec::new(),
    }
}

pub fn planner() -> ActionAwareCameraPlanner {
    ActionAwareCameraPlanner::new(
        CameraId(camera_stream_id(NodeId::from_u128(CAMERA))),
        ChoreographyConfig { min_cut_gap_frames: 4, ..Default::default() },
    )
}

pub fn cue(id: u128, at: i64, priority: i32, kind: PlanCueKind) -> PlanCue {
    PlanCue {
        id,
        at: frame(at),
        until: frame(at + 3),
        priority,
        kind,
        primary: (kind != PlanCueKind::ExplicitCut).then(|| NodeId::from_u128(ACTOR)),
        secondary: (kind == PlanCueKind::Contact).then(|| NodeId::from_u128(PARTNER)),
        beat: None,
    }
}
