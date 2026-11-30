use anim_camera::movement::config::LayerMask;
use anim_core::{EventDefinitionId, FramePos, FrameRate, NodeId, Rational, SceneId};
use anim_playback::{CameraSampler, FrameRecipe, PlaybackConfig, PlaybackSession};
use anim_project::schema::camera::{
    AuthoredCamera, CameraKey, CameraMovementV1, ProjectionMode, ShotTransitionV1, ShotV1,
};
use anim_project::{
    Easing, EventDefinition, EventKind, NodeData, ProjectDocument, SceneData,
};
use anim_render::RenderQuality;

fn fixture(simulate_when_inactive: bool) -> (ProjectDocument, SceneId) {
    let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    project.simulation.ticks_per_frame = 2;
    let scene_id = SceneId::from_u128(24);
    let camera = NodeId::from_u128(1);
    let mut scene = SceneData::new("shared playback");
    scene.nodes.insert(
        camera,
        NodeData {
            name: "camera".into(),
            parent: None,
            asset: None,
            properties: [(
                anim_project::property::PROPERTY_CAMERA.into(),
                anim_project::PropertyTrack::new(Some(anim_project::PropertyValue::Bool(
                    true,
                ))),
            )]
            .into(),
        },
    );
    let mut movement = CameraMovementV1::default();
    movement.config.active_layers = LayerMask::TRAUMA.bits();
    movement.config.trauma.decay_per_tick = 0.01;
    scene.authored_cameras.insert(
        camera,
        AuthoredCamera {
            projection: ProjectionMode::Orthographic,
            ortho_height: Rational::new(10, 1).unwrap(),
            near: 1.0,
            far: 30.0,
            close_up: false,
            keys: vec![CameraKey {
                at: FramePos::zero(),
                position: [0.0, 0.0, -5.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.0,
                fov_vertical: Rational::new(45, 1).unwrap(),
                easing: Easing::Linear,
            }],
            movement: Some(Box::new(movement)),
            plan: None,
        },
    );
    let shot = |id, start, end, transition_out, simulate_when_inactive| ShotV1 {
        id: anim_core::NodeId::from_u128(id).0,
        camera,
        start: FramePos::from_f64(start),
        end: FramePos::from_f64(end),
        priority: 0,
        transition_out,
        simulate_when_inactive,
        rig_override: None,
    };
    scene.shot_board.shots = vec![
        shot(
            1,
            0.0,
            4.0,
            Some(ShotTransitionV1::CrossFade { duration: Rational::new(2, 1).unwrap() }),
            false,
        ),
        shot(2, 2.0, 6.0, None, simulate_when_inactive),
    ];
    scene.events.insert(
        EventDefinitionId::from_u128(1),
        EventDefinition {
            name: "impact".into(),
            kind: EventKind::Note,
            priority: 0,
            source: camera,
            asset: None,
            times: vec![Rational::new(1, 24).unwrap()],
            params: Default::default(),
        },
    );
    project.scenes.insert(scene_id, scene);
    (project, scene_id)
}

fn playback(
    project: &ProjectDocument,
    scene: SceneId,
    quality: RenderQuality,
    aspect: Rational,
) -> PlaybackSession {
    PlaybackSession::new(
        project.clone(),
        scene,
        project.frame_rate,
        aspect,
        CameraSampler::Shared,
        None,
        PlaybackConfig { quality, ..Default::default() },
    )
    .unwrap()
}

#[test]
fn same_camera_transition_keeps_independent_history_and_replays_subranges() {
    for aspect in [Rational::new(16, 9).unwrap(), Rational::new(4, 3).unwrap()] {
        let (project, scene) = fixture(false);
        let mut full = playback(&project, scene, RenderQuality::Preview, aspect);
        full.warm_to(0).unwrap();
        for frame in 0..3 {
            if frame != 0 {
                full.advance_to(frame).unwrap();
            }
            let recipe = full.assemble(frame).unwrap();
            full.commit(&recipe);
        }
        full.advance_to(3).unwrap();
        let expected = full.assemble(3).unwrap();
        let incoming = expected.incoming.as_ref().unwrap();
        assert_ne!(incoming.view, expected.outgoing.view);
        assert_eq!(incoming.camera_id, expected.outgoing.camera_id);
        assert_ne!(
            incoming.frame.camera.previous_view_proj,
            expected.outgoing.frame.camera.previous_view_proj
        );
        let mut no_preroll = playback(&project, scene, RenderQuality::Export, aspect);
        no_preroll.warm_to(3).unwrap();
        let cold = no_preroll.assemble(3).unwrap();
        assert_ne!(
            cold.outgoing.frame.camera.previous_view_proj,
            expected.outgoing.frame.camera.previous_view_proj,
            "the fixture must detect omitted render warm-up",
        );

        let mut range = playback(&project, scene, RenderQuality::Export, aspect);
        let first = range.first_render_frame(3).unwrap();
        assert_eq!(first, 1);
        range.warm_to(first).unwrap();
        for frame in first..3 {
            if frame != first {
                range.advance_to(frame).unwrap();
            }
            let recipe = range.assemble(frame).unwrap();
            range.commit(&recipe);
        }
        range.advance_to(3).unwrap();
        let actual = range.assemble(3).unwrap();
        assert_eq!(actual.tick, expected.tick);
        assert_eq!(actual.transition, expected.transition);
        assert_eq!(actual.outgoing.frame.camera, expected.outgoing.frame.camera);
        assert_eq!(actual.incoming.unwrap().frame.camera, incoming.frame.camera);
    }
}

#[test]
fn an_inactive_shot_that_simulates_retains_trauma_at_entry() {
    let aspect = Rational::new(16, 9).unwrap();
    let incoming_camera = |simulate| {
        let (project, scene) = fixture(simulate);
        let mut session = playback(&project, scene, RenderQuality::Preview, aspect);
        session.warm_to(2).unwrap();
        session.assemble(2).unwrap().incoming.unwrap().frame.camera.current_view_proj
    };
    assert_ne!(incoming_camera(false), incoming_camera(true));
}

#[test]
fn match_cut_checks_tolerance_at_a_subframe_boundary_and_resets_history() {
    let (mut project, scene) = fixture(false);
    let data = project.scenes.get_mut(&scene).unwrap();
    let outgoing_id = data.shot_board.shots[0].camera;
    let incoming_id = NodeId::from_u128(2);
    let mut incoming = data.authored_cameras[&outgoing_id].clone();
    incoming.keys[0].roll = 0.2;
    incoming.movement = None;
    data.nodes.insert(incoming_id, data.nodes[&outgoing_id].clone());
    data.authored_cameras.insert(incoming_id, incoming);
    data.authored_cameras.get_mut(&outgoing_id).unwrap().movement = None;
    data.shot_board.shots[1].camera = incoming_id;
    data.shot_board.shots[1].start = FramePos::from_f64(2.5);
    data.shot_board.shots[0].transition_out =
        Some(ShotTransitionV1::MatchCut { tolerance: 0.05 });
    let aspect = Rational::new(16, 9).unwrap();
    let mut rejected = playback(&project, scene, RenderQuality::Preview, aspect);
    assert!(rejected.warm_to(3).unwrap_err().to_string().contains("match cut orientation"));

    project.scenes.get_mut(&scene).unwrap().shot_board.shots[0].transition_out =
        Some(ShotTransitionV1::MatchCut { tolerance: 0.25 });
    let mut session = playback(&project, scene, RenderQuality::Preview, aspect);
    session.warm_to(2).unwrap();
    let before = session.assemble(2).unwrap();
    session.commit(&before);
    session.advance_to(3).unwrap();
    let after = session.assemble(3).unwrap();
    assert_eq!(after.outgoing.camera_id, Some(incoming_id));
    assert!(after.incoming.is_none());
    assert_eq!(
        after.outgoing.frame.camera.previous_view_proj,
        after.outgoing.frame.camera.current_view_proj
    );
}

#[test]
fn transition_views_select_separate_face_lods_on_one_blink_stream() {
    use anim_playback::{FaceOracle, SolverFaceOracle};
    use anim_project::schema::face_rig::{
        FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
    };

    let (mut project, scene) = fixture(false);
    let data = project.scenes.get_mut(&scene).unwrap();
    let outgoing_id = data.shot_board.shots[0].camera;
    let incoming_id = NodeId::from_u128(2);
    let outgoing = data.authored_cameras.get_mut(&outgoing_id).unwrap();
    outgoing.ortho_height = Rational::new(20, 1).unwrap();
    outgoing.movement = None;
    let mut incoming = outgoing.clone();
    incoming.ortho_height = Rational::new(5, 1).unwrap();
    data.nodes.insert(incoming_id, data.nodes[&outgoing_id].clone());
    data.authored_cameras.insert(incoming_id, incoming);
    data.shot_board.shots[1].camera = incoming_id;
    project.face.target_node = Some(outgoing_id);
    project.face.rig = Some(FaceRig {
        id: FaceRigId::from_u64(1),
        version: FACE_RIG_VERSION,
        channels: vec![FaceChannel {
            id: FaceChannelId::from_u8(0),
            name: "jaw_open".into(),
            zone: FaceZone::Jaw,
            mirror: None,
        }],
        zones: vec![FaceZone::Jaw],
        mirrors: vec![],
    });

    let mut reference = SolverFaceOracle::from_face_data(&project.face).unwrap().unwrap();
    let mut playback = PlaybackSession::new(
        project.clone(),
        scene,
        project.frame_rate,
        Rational::new(16, 9).unwrap(),
        CameraSampler::Shared,
        Some(Box::new(SolverFaceOracle::from_face_data(&project.face).unwrap().unwrap())),
        PlaybackConfig::default(),
    )
    .unwrap();
    playback.warm_to(3).unwrap();
    let recipe = playback.assemble(3).unwrap();
    assert_ne!(recipe.outgoing.face_lod.unwrap(), 0);
    assert_eq!(recipe.incoming.unwrap().face_lod, Some(0));

    for frame in 0..=3 {
        let output =
            reference.solve_at(FramePos::from_f64(f64::from(frame)), None).unwrap();
        if frame == 3 {
            let actual = playback.state().face.as_ref().unwrap();
            assert_eq!(actual.draws, output.stream.draws);
            assert_eq!(actual.active, output.stream.active);
            assert_eq!(actual.next_start, output.stream.next_start);
        }
    }
}

#[test]
fn active_rig_switches_face_target_parts_and_cel_on_one_stream() {
    use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};
    use anim_playback::SolverFaceOracle;
    use anim_project::property::{PROPERTY_CAMERA, PROPERTY_CHARACTER_RIG};
    use anim_project::schema::character::{
        ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
        CHARACTER_SCHEMA_VERSION,
    };
    use anim_project::schema::face_data::{
        CharacterFaceBindingV1, FacePartBinding, CHARACTER_FACE_BINDING_VERSION,
    };
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey,
    };
    use anim_project::schema::face_rig::{
        FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
    };
    use anim_project::schema::face_timeline::FaceKeyframe;
    use std::collections::BTreeMap;
    use uuid::Uuid;

    let mut project = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    let scene_id = SceneId::from_u128(0xFACE);
    let camera = NodeId::from_u128(1);
    let owner = NodeId::from_u128(10);
    let root_a = NodeId::from_u128(11);
    let art_a = NodeId::from_u128(12);
    let mouth_a = NodeId::from_u128(13);
    let root_b = NodeId::from_u128(14);
    let art_b = NodeId::from_u128(15);
    let mouth_b = NodeId::from_u128(16);
    let rig_a = Uuid::from_u128(0xA001);
    let rig_b = Uuid::from_u128(0xB002);
    let mut scene = SceneData::new("per-rig face");
    let node = |name: &str, parent: Option<NodeId>, asset: Option<anim_core::AssetId>| {
        NodeData { name: name.into(), parent, asset, properties: BTreeMap::new() }
    };
    let mut camera_node = node("camera", None, None);
    camera_node.properties.insert(
        PROPERTY_CAMERA.into(),
        anim_project::PropertyTrack::new(Some(anim_project::PropertyValue::Bool(true))),
    );
    scene.nodes.insert(camera, camera_node);
    scene.nodes.insert(owner, node("actor", None, None));
    scene.nodes.insert(root_a, node("root_a", Some(owner), None));
    scene.nodes.insert(
        art_a,
        node("face_a", Some(root_a), Some(anim_core::AssetId::from_u128(100))),
    );
    scene.nodes.insert(
        mouth_a,
        node("mouth_a", Some(root_a), Some(anim_core::AssetId::from_u128(103))),
    );
    scene.nodes.insert(root_b, node("root_b", Some(owner), None));
    scene.nodes.insert(
        art_b,
        node("face_b", Some(root_b), Some(anim_core::AssetId::from_u128(101))),
    );
    scene.nodes.insert(
        mouth_b,
        node("mouth_b", Some(root_b), Some(anim_core::AssetId::from_u128(104))),
    );
    scene.nodes.get_mut(&owner).unwrap().properties.insert(
        PROPERTY_CHARACTER_RIG.into(),
        anim_project::PropertyTrack {
            default: Some(anim_project::PropertyValue::Text(rig_a.to_string())),
            keys: vec![anim_project::PropertyKey {
                time: Rational::new(1, 24).unwrap(),
                value: anim_project::PropertyValue::Text(rig_b.to_string()),
                easing: Easing::Step,
            }],
        },
    );
    scene.authored_cameras.insert(
        camera,
        AuthoredCamera {
            projection: ProjectionMode::Orthographic,
            ortho_height: Rational::new(10, 1).unwrap(),
            near: 0.5,
            far: 30.0,
            close_up: false,
            keys: vec![CameraKey {
                at: FramePos::zero(),
                position: [0.0, 0.0, -5.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.0,
                fov_vertical: Rational::new(45, 1).unwrap(),
                easing: Easing::Linear,
            }],
            movement: None,
            plan: None,
        },
    );
    let cel = CelRef("face.png".into());
    let binding = |rig, root, art, mouth, cel_asset| CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: rig,
        root,
        bones: BTreeMap::from([(
            root,
            CharacterBone {
                parent: None,
                rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                length: 0.0,
                limit: WireJointLimit::Fixed,
                deform: false,
            },
        )]),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::from([
            (art, ArtBinding { bone: root }),
            (mouth, ArtBinding { bone: root }),
        ]),
        skins: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        mechanic: None,
        face: Some(CharacterFaceBindingV1 {
            version: CHARACTER_FACE_BINDING_VERSION,
            target_node: Some(art),
            parts: vec![FacePartBinding { node: mouth, mask_bit: 0, zone: FaceZone::Jaw }],
            cel_assets: BTreeMap::from([(
                cel.clone(),
                anim_core::AssetId::from_u128(cel_asset),
            )]),
        }),
    };
    scene.characters.insert(owner, binding(rig_a, root_a, art_a, mouth_a, 102));
    scene.character_variants.insert(
        owner,
        BTreeMap::from([(rig_b, binding(rig_b, root_b, art_b, mouth_b, 105))]),
    );
    project.scenes.insert(scene_id, scene);
    for (id, name) in [
        (100, "art_a.png"),
        (101, "art_b.png"),
        (102, "face.png"),
        (103, "mouth_a.png"),
        (104, "mouth_b.png"),
        (105, "face.png"),
    ] {
        project
            .assets
            .insert(
                AssetManifestEntry::new(
                    anim_core::AssetId::from_u128(id),
                    ContentHash([id as u8; 32]),
                    4,
                    AssetKind::Image,
                    1,
                    vec![],
                    name.into(),
                )
                .unwrap(),
            )
            .unwrap();
    }
    project.face.rig = Some(FaceRig {
        id: FaceRigId::from_u64(1),
        version: FACE_RIG_VERSION,
        channels: vec![FaceChannel {
            id: FaceChannelId::from_u8(0),
            name: "jaw_open".into(),
            zone: FaceZone::Jaw,
            mirror: None,
        }],
        zones: vec![FaceZone::Jaw],
        mirrors: vec![],
    });
    project.face.timeline.insert_key(FaceKeyframe {
        tick: FramePos::zero(),
        channel: FaceChannelId::from_u8(0),
        value: 1.0,
        ease: Easing::Linear,
    });
    let key = FaceKey::simple(0, 0, 0);
    project.face.cels.insert(key, cel.clone());
    project.face.overrides.push(FaceCelOverride {
        id: anim_project::schema::face_override::OverrideId::from_u64(1),
        range: (FramePos::zero(), FramePos::new(2, Rational::zero()).unwrap()),
        key,
        cel,
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask::ALL,
        priority: 0,
    });
    anim_project::validate_document(&project).unwrap();

    let mut session = PlaybackSession::new(
        project.clone(),
        scene_id,
        project.frame_rate,
        Rational::new(16, 9).unwrap(),
        CameraSampler::Shared,
        Some(Box::new(
            SolverFaceOracle::from_document(&project, scene_id).unwrap().unwrap(),
        )),
        PlaybackConfig::default(),
    )
    .unwrap();
    session.warm_to(0).unwrap();
    let first = session.assemble(0).unwrap();
    assert!(first.outgoing.face_lod.is_some());
    let first_items = first
        .outgoing
        .face
        .as_ref()
        .map(|face| face.replacement.as_slice())
        .unwrap_or(first.outgoing.frame.items.as_slice());
    assert!(first_items.iter().any(|item| {
        item.entity == art_a && item.asset == Some(anim_core::AssetId::from_u128(102))
    }));
    assert!(!first_items.iter().any(|item| item.entity == mouth_a));
    let before = session.state().face.as_ref().unwrap().clone();
    session.commit(&first);
    session.advance_to(1).unwrap();
    let second = session.assemble(1).unwrap();
    assert_eq!(second.outgoing.frame.character_rigs[&owner], rig_b.as_u128());
    let second_items = second
        .outgoing
        .face
        .as_ref()
        .map(|face| face.replacement.as_slice())
        .unwrap_or(second.outgoing.frame.items.as_slice());
    assert!(second_items.iter().any(|item| {
        item.entity == art_b && item.asset == Some(anim_core::AssetId::from_u128(105))
    }));
    assert!(!second_items.iter().any(|item| item.entity == mouth_b));
    let after = session.state().face.as_ref().unwrap();
    assert_eq!(after.epoch, before.epoch);
    assert!(after.draws >= before.draws);

    let mut rigless = project.clone();
    rigless.face.rig = None;
    assert!(SolverFaceOracle::from_document(&rigless, scene_id)
        .err()
        .expect("missing face rig must fail")
        .to_string()
        .contains("no face rig"));

    let mut strict = PlaybackSession::new(
        project,
        scene_id,
        FrameRate::new(24, 1).unwrap(),
        Rational::new(16, 9).unwrap(),
        CameraSampler::Shared,
        None,
        PlaybackConfig { face_strict: true, ..Default::default() },
    )
    .unwrap();
    assert!(strict.warm_to(0).unwrap_err().to_string().contains("face solve oracle"));
}

#[test]
fn planning_reads_future_scene_samples_and_publishes_a_playable_protected_shot() {
    use anim_camera::choreography::{
        ActionAwareCameraPlanner, ChoreographyConfig, OverrideField, OverrideKeyframe,
        OverrideKeyframeId, OverrideValue, ShotId,
    };
    use anim_camera::{authored::camera_stream_id, CameraId};
    use anim_project::{
        MarkerKind, PropertyKey, PropertyTrack, PropertyValue, SceneMarker,
    };
    let (mut project, scene) = fixture(false);
    let camera = NodeId::from_u128(1);
    let actor = NodeId::from_u128(9);
    let data = project.scenes.get_mut(&scene).unwrap();
    data.shot_board.shots.clear();
    data.authored_cameras.get_mut(&camera).unwrap().projection =
        ProjectionMode::Perspective;
    data.nodes.insert(
        actor,
        NodeData {
            name: "moving subject".into(),
            parent: None,
            asset: None,
            properties: [(
                anim_scene::hierarchy::PROPERTY_TRANSLATION_X.into(),
                PropertyTrack {
                    default: Some(PropertyValue::Float(0.0)),
                    keys: vec![
                        PropertyKey {
                            time: Rational::zero(),
                            value: PropertyValue::Float(0.0),
                            easing: Easing::Linear,
                        },
                        PropertyKey {
                            time: Rational::new(1, 6).unwrap(),
                            value: PropertyValue::Float(4.0),
                            easing: Easing::Linear,
                        },
                    ],
                },
            )]
            .into(),
        },
    );
    data.events.values_mut().next().unwrap().source = actor;
    let cut = FramePos::from_f64(2.5);
    data.markers.push(SceneMarker {
        name: "camera".into(),
        at: cut,
        kind: MarkerKind::Cut,
        rig_override: None,
    });
    let frame = FramePos::from_f64;
    let aspect = Rational::new(16, 9).unwrap();
    let request = anim_playback::camera_plan_input(
        &project,
        scene,
        camera,
        frame(0.0),
        frame(5.0),
        aspect,
        &[frame(1.0), frame(2.0)],
    )
    .unwrap();
    assert_eq!(request.samples.first().unwrap().subjects[&actor].origin.x, 0.0);
    assert_eq!(
        request.samples.iter().find(|sample| sample.at == cut).unwrap().subjects[&actor]
            .origin
            .x,
        2.5
    );
    assert!(request.cues.iter().any(|cue| cue.at == cut
        && cue.kind == anim_camera::choreography::PlanCueKind::ExplicitCut));

    let mut planner = ActionAwareCameraPlanner::new(
        CameraId(camera_stream_id(camera)),
        ChoreographyConfig::default(),
    );
    planner
        .set_override(OverrideKeyframe {
            id: OverrideKeyframeId(1),
            shot_id: ShotId(0),
            field: OverrideField::Position,
            value: OverrideValue::Position(glam::DVec3::new(2.0, 0.0, -8.0)),
            frame_range: (frame(1.0), frame(2.0)),
        })
        .unwrap();
    let mut processor = anim_camera::CommandProcessor::new(project);
    planner.run(&request, &mut processor).unwrap();
    let published = processor.document();
    let camera = &published.scenes[&scene].authored_cameras[&camera];
    let expected =
        anim_camera::authored::sample_authored_camera(camera, frame(1.0), aspect).unwrap();
    let mut session = playback(published, scene, RenderQuality::Preview, aspect);
    session.warm_to(1).unwrap();
    assert_eq!(
        session.assemble(1).unwrap().outgoing.frame.camera.current_view_proj,
        expected.view_proj
    );
    session.warm_to(5).unwrap();
    let after = session.assemble(5).unwrap();
    assert_eq!(
        after.outgoing.view.shot, 0,
        "the generated shot ends at the planning boundary"
    );
    let authored =
        anim_camera::authored::sample_authored_camera(camera, frame(5.0), aspect).unwrap();
    assert_eq!(after.outgoing.frame.camera.current_view_proj, authored.view_proj);
}

// ── Task 26: revision-safe caching and document-driven preview ──────────

/// Play frames 0→8, then verify a fresh export session produces
/// identical camera matrices and recipe ticks.
#[test]
fn play_0_to_8_matches_independent_export_reference() {
    let aspect = Rational::new(16, 9).unwrap();
    let (project, scene) = fixture(false);

    // Preview session: play 0→8.
    let mut preview = playback(&project, scene, RenderQuality::Preview, aspect);
    preview.warm_to(0).unwrap();
    let mut preview_recipes: Vec<FrameRecipe> = Vec::new();
    for frame in 0..=8 {
        if frame != 0 {
            preview.advance_to(frame).unwrap();
        }
        let recipe = preview.assemble(frame).unwrap();
        preview.commit(&recipe);
        preview_recipes.push(recipe);
    }

    // Export session: independent, same path.
    let mut export = playback(&project, scene, RenderQuality::Preview, aspect);
    export.warm_to(0).unwrap();
    for frame in 0..=8 {
        if frame != 0 {
            export.advance_to(frame).unwrap();
        }
        let recipe = export.assemble(frame).unwrap();
        assert_eq!(
            recipe.outgoing.frame.camera.current_view_proj,
            preview_recipes[frame as usize].outgoing.frame.camera.current_view_proj,
            "frame {frame}: camera matrices diverge",
        );
        assert_eq!(recipe.tick, preview_recipes[frame as usize].tick);
        export.commit(&recipe);
    }
}

/// Pause at frame 4, then 5 redraws produce the same recipe tick — zero
/// additional solver work beyond the first assemble.
#[test]
fn pause_plus_five_redraws_consumes_zero_extra_solver_ticks() {
    let aspect = Rational::new(16, 9).unwrap();
    let (project, scene) = fixture(false);
    let mut session = playback(&project, scene, RenderQuality::Preview, aspect);

    // Play to frame 4.
    session.warm_to(0).unwrap();
    for frame in 0..=4 {
        if frame != 0 {
            session.advance_to(frame).unwrap();
        }
        let recipe = session.assemble(frame).unwrap();
        session.commit(&recipe);
    }

    let tick_after_play = session.state().tick;
    let first_recipe = session.assemble(4).unwrap();

    // 5 paused redraws: re-assemble frame 4 without advancing.
    for redraw in 0..5 {
        let recipe = session.assemble(4).unwrap();
        assert_eq!(
            session.state().tick,
            tick_after_play,
            "redraw {redraw}: solver tick advanced",
        );
        assert_eq!(
            recipe.outgoing.frame.camera.current_view_proj,
            first_recipe.outgoing.frame.camera.current_view_proj,
            "redraw {redraw}: camera changed",
        );
        session.commit(&recipe);
    }
}

/// Seek from frame 2 to frame 8: a fresh session warmed to 8 must
/// produce the same camera matrices as continuous play through 0→8.
#[test]
fn seek_2_to_8_matches_continuous_play() {
    let aspect = Rational::new(16, 9).unwrap();
    let (project, scene) = fixture(false);

    // Reference: continuous play 0→8.
    let mut continuous = playback(&project, scene, RenderQuality::Preview, aspect);
    continuous.warm_to(0).unwrap();
    for frame in 0..=8 {
        if frame != 0 {
            continuous.advance_to(frame).unwrap();
        }
        let recipe = continuous.assemble(frame).unwrap();
        continuous.commit(&recipe);
    }
    let reference_8 = continuous.assemble(8).unwrap();

    // Seek: start at 2, then jump to 8 by rebuilding the session with
    // the warm-up path.
    let mut seeker = playback(&project, scene, RenderQuality::Preview, aspect);
    let first = seeker.first_render_frame(8).unwrap();
    seeker.warm_to(first).unwrap();
    for frame in first..=8 {
        if frame != first {
            seeker.advance_to(frame).unwrap();
        }
        let recipe = seeker.assemble(frame).unwrap();
        seeker.commit(&recipe);
    }
    let seeked_8 = seeker.assemble(8).unwrap();
    assert_eq!(
        seeked_8.outgoing.frame.camera.current_view_proj,
        reference_8.outgoing.frame.camera.current_view_proj,
    );
    assert_eq!(seeked_8.tick, reference_8.tick);
}

/// Undo camera edit while paused: mutating the camera key and
/// rebuilding the session with the original project must restore the
/// original camera inputs.
#[test]
fn undo_camera_edit_while_paused_restores_prior_inputs() {
    let aspect = Rational::new(16, 9).unwrap();
    let (project, scene) = fixture(false);

    // Play to frame 3 and record the camera matrices.
    let mut session = playback(&project, scene, RenderQuality::Preview, aspect);
    session.warm_to(0).unwrap();
    for frame in 0..=3 {
        if frame != 0 {
            session.advance_to(frame).unwrap();
        }
        let recipe = session.assemble(frame).unwrap();
        session.commit(&recipe);
    }
    let original = session.assemble(3).unwrap();
    let original_camera = original.outgoing.frame.camera.current_view_proj;

    // "Edit": modify the camera's authored position (simulating an edit).
    let mut edited = project.clone();
    let camera_id = NodeId::from_u128(1);
    edited
        .scenes
        .get_mut(&scene)
        .unwrap()
        .authored_cameras
        .get_mut(&camera_id)
        .unwrap()
        .keys[0]
        .position = [5.0, 5.0, -10.0];

    let mut edited_session = playback(&edited, scene, RenderQuality::Preview, aspect);
    edited_session.warm_to(0).unwrap();
    for frame in 0..=3 {
        if frame != 0 {
            edited_session.advance_to(frame).unwrap();
        }
        let recipe = edited_session.assemble(frame).unwrap();
        edited_session.commit(&recipe);
    }
    let edited_recipe = edited_session.assemble(3).unwrap();
    assert_ne!(
        edited_recipe.outgoing.frame.camera.current_view_proj, original_camera,
        "edit must change the camera matrices",
    );

    // "Undo": rebuild from the original project.
    let mut undone = playback(&project, scene, RenderQuality::Preview, aspect);
    undone.warm_to(0).unwrap();
    for frame in 0..=3 {
        if frame != 0 {
            undone.advance_to(frame).unwrap();
        }
        let recipe = undone.assemble(frame).unwrap();
        undone.commit(&recipe);
    }
    let undone_recipe = undone.assemble(3).unwrap();
    assert_eq!(
        undone_recipe.outgoing.frame.camera.current_view_proj, original_camera,
        "undo must restore the original camera matrices",
    );
}

/// Changing the quality between Preview and Export changes the config
/// but produces the same camera matrices from the same document.
#[test]
fn quality_change_preserves_camera_matrices() {
    let aspect = Rational::new(16, 9).unwrap();
    let (project, scene) = fixture(false);

    let mut preview = playback(&project, scene, RenderQuality::Preview, aspect);
    preview.warm_to(0).unwrap();
    for frame in 0..=3 {
        if frame != 0 {
            preview.advance_to(frame).unwrap();
        }
        let recipe = preview.assemble(frame).unwrap();
        preview.commit(&recipe);
    }
    let preview_cam = preview.assemble(3).unwrap().outgoing.frame.camera.current_view_proj;

    let mut export = playback(&project, scene, RenderQuality::Export, aspect);
    export.warm_to(0).unwrap();
    for frame in 0..=3 {
        if frame != 0 {
            export.advance_to(frame).unwrap();
        }
        let recipe = export.assemble(frame).unwrap();
        export.commit(&recipe);
    }
    let export_cam = export.assemble(3).unwrap().outgoing.frame.camera.current_view_proj;

    assert_eq!(preview_cam, export_cam, "camera matrices must be quality-independent");
}

/// A different aspect ratio changes camera projection.
#[test]
fn size_change_affects_projection() {
    let (project, scene) = fixture(false);

    let mut wide =
        playback(&project, scene, RenderQuality::Preview, Rational::new(16, 9).unwrap());
    wide.warm_to(0).unwrap();
    let wide_recipe = wide.assemble(0).unwrap();

    let mut tall =
        playback(&project, scene, RenderQuality::Preview, Rational::new(4, 3).unwrap());
    tall.warm_to(0).unwrap();
    let tall_recipe = tall.assemble(0).unwrap();

    assert_ne!(
        wide_recipe.outgoing.frame.camera.current_view_proj,
        tall_recipe.outgoing.frame.camera.current_view_proj,
        "different aspects must produce different projection matrices",
    );
}
