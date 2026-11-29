//! Production §44 / Task 28 scene generators for the remaining four Level 3
//! scenarios:
//!   - `level3_basic_weapon_attack`
//!   - `level3_two_character_exchange`
//!   - `level3_dodge_roll_expression`
//!   - `level3_cinematic_reaction`
//!
//! Each generator writes deterministic `project.anim.json`, `manifest.json`,
//! `review.json` (explicitly `pending_human_review`), and BLAKE3 content-addressed
//! PNG/WAV assets into `benchmarks/scenes/<name>/`.

use anim_assets::{AssetKind, AssetManifestEntry, AssetStore};
use anim_core::{
    AssetId, EmitterSettings, EventDefinitionId, FramePos, FrameRate, NodeId, Rational,
    SceneId, SpringEdge, SpringEdgeId,
};
use anim_project::schema::camera::{
    AuthoredCamera, CameraKey, ProjectionMode, ShotTransitionV1, ShotV1,
};
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, SocketLocal, SocketSpec, WireJointLimit,
    WireSocketKind,
};
use anim_project::schema::combat::{
    WireActionRecord, WireArcKey, WireAttachState, WireAttackerPoint, WireCombatSequence,
    WireContactMarker, WireGripDefinition, WireLocalTransform, WireParticipant,
    WireReactionEvent, WireReactionKind, WireReactionMotion, WireTargetPoint,
    WireTrailSpec, WireWeapon, WireWeaponAction, WireWeaponAnchor, WireWeaponTrack,
};
use anim_project::schema::face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey, OverrideId,
};
use anim_project::schema::face_rig::{
    FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
};
use anim_project::{
    Easing, EventDefinition, EventKind, NodeData, ProjectDocument, PropertyKey,
    PropertyTrack, PropertyValue, SceneData,
};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;
use uuid::Uuid;

const FPS_NUM: u32 = 24;
const FPS_DEN: u32 = 1;
const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;

fn solid_rgba_png(w: u32, h: u32, r: u8, g: u8, b: u8, a: u8) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let border = x < 2 || y < 2 || x + 2 >= w || y + 2 >= h;
            if border {
                pixels.extend_from_slice(&[255, 255, 255, a]);
            } else {
                pixels.extend_from_slice(&[r, g, b, a]);
            }
        }
    }
    crate::png::png_rgba8(w, h, &pixels)
}

fn tone_wav_48k(duration_ms: u32, freq_hz: f32, amp: f32) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec).expect("wav writer");
        let total = (48_000 * duration_ms) / 1000;
        for i in 0..total {
            let t = i as f32 / 48_000.0;
            let env = 1.0 - (i as f32 / total as f32);
            let sample =
                ((2.0 * std::f32::consts::PI * freq_hz * t).sin() * amp * env * 32767.0)
                    as i16;
            writer.write_sample(sample).expect("left");
            writer.write_sample(sample).expect("right");
        }
        writer.finalize().expect("finalize wav");
    }
    cursor.into_inner()
}

fn import_bytes(
    dir: &Path,
    doc: &mut ProjectDocument,
    id: AssetId,
    name: &str,
    kind: AssetKind,
    bytes: &[u8],
) -> Result<AssetManifestEntry, String> {
    let mut hasher = anim_assets::hash::StreamingHasher::new();
    hasher.update(bytes);
    let hash = hasher.finalize();
    let store = AssetStore::new(dir);
    let object_path = store.object_path(&hash);
    if let Some(parent) = object_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create asset dir: {e}"))?;
    }
    std::fs::write(&object_path, bytes).map_err(|e| format!("write asset {name}: {e}"))?;
    let entry = AssetManifestEntry::new(
        id,
        hash,
        bytes.len() as u64,
        kind,
        1,
        Vec::new(),
        name.to_string(),
    )
    .map_err(|e| format!("entry {name}: {e}"))?;
    store.verify(&entry).map_err(|e| format!("verify {name}: {e}"))?;
    doc.assets.insert(entry.clone()).map_err(|e| format!("manifest insert {name}: {e}"))?;
    Ok(entry)
}

fn add_ortho_camera(scene: &mut SceneData, cam_id: NodeId, ortho_height: i128) {
    scene.nodes.insert(
        cam_id,
        NodeData {
            name: "camera".into(),
            parent: None,
            asset: None,
            properties: [(
                anim_project::property::PROPERTY_CAMERA.into(),
                PropertyTrack::new(Some(PropertyValue::Bool(true))),
            )]
            .into(),
        },
    );
    scene.authored_cameras.insert(
        cam_id,
        AuthoredCamera {
            projection: ProjectionMode::Orthographic,
            ortho_height: Rational::new(ortho_height, 1).expect("ortho height"),
            near: 0.5,
            far: 50.0,
            close_up: false,
            keys: vec![CameraKey {
                at: FramePos::zero(),
                position: [0.0, 0.0, -10.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.0,
                fov_vertical: Rational::new(45, 1).expect("fov"),
                easing: Easing::Linear,
            }],
            movement: None,
            plan: None,
        },
    );
}

fn add_participant_rig(
    scene: &mut SceneData,
    participant: WireParticipant,
    bone: NodeId,
    socket: Option<Uuid>,
    name: &str,
    x: f64,
    asset: AssetId,
) {
    let owner = participant.entity;
    scene.nodes.insert(
        owner,
        NodeData {
            name: name.into(),
            parent: None,
            asset: Some(asset),
            properties: [(
                "translation_x".into(),
                PropertyTrack::new(Some(PropertyValue::Float(x))),
            )]
            .into(),
        },
    );
    scene.nodes.insert(
        bone,
        NodeData {
            name: format!("{name}_root"),
            parent: Some(owner),
            asset: None,
            properties: Default::default(),
        },
    );
    let mut sockets = BTreeMap::new();
    if let Some(socket_id) = socket {
        sockets.insert(
            socket_id,
            SocketSpec {
                bone,
                local: SocketLocal {
                    x: 0.6,
                    y: 0.2,
                    rotation: 0.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    depth: 0.0,
                },
                kind: WireSocketKind::Hand { is_left: false },
            },
        );
    }
    scene.characters.insert(
        owner,
        CharacterBinding {
            version: anim_project::schema::character::CHARACTER_SCHEMA_VERSION,
            rig_id: participant.rig,
            root: bone,
            bones: [(
                bone,
                CharacterBone {
                    parent: None,
                    rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                    length: 1.5,
                    limit: WireJointLimit::Free,
                    deform: true,
                },
            )]
            .into(),
            sockets,
            bindings: Default::default(),
            chains: Default::default(),
            targets: Default::default(),
            contacts: Default::default(),
            pelvis_correction_limit_world: 0.5,
            skins: BTreeMap::new(),
            mechanic: None,
            face: None,
        },
    );
    scene.combat.participants.insert(participant.id, participant);
}

struct SceneReview<'a> {
    frames: serde_json::Value,
    notes: &'a str,
}

fn write_scene_files(
    dir: &Path,
    doc: &ProjectDocument,
    scene_id_str: &str,
    title: &str,
    duration_frames: u64,
    audio_mode: &str,
    review: SceneReview<'_>,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json_bytes = anim_project::canonical_json(doc).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("project.anim.json"), json_bytes).map_err(|e| e.to_string())?;

    let scene = doc.scenes.values().next().ok_or("missing scene")?;
    let counts = scene.counts();
    let bones: usize = scene.characters.values().map(|c| c.bones.len()).sum();
    let manifest = serde_json::json!({
        "scene_id": scene_id_str,
        "title": title,
        "fps_num": FPS_NUM,
        "fps_den": FPS_DEN,
        "width": WIDTH,
        "height": HEIGHT,
        "duration_frames": duration_frames,
        "node_count": counts.nodes,
        "track_count": counts.tracks,
        "event_count": counts.events,
        "audio_mode": audio_mode,
        "resource_counts": {
            "meshes": scene.characters.values().map(|c| c.skins.len()).sum::<usize>(),
            "bones": bones,
            "particles": scene.emitters.len(),
            "lights": 0,
        },
        "ticks_per_frame": doc.simulation.ticks_per_frame,
        "review_frames": review.frames,
        "image_tolerance": 2,
        "pcm_tolerance": 0,
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let review = serde_json::json!({
        "schema_version": 1,
        "scene_id": scene_id_str,
        "status": "pending_human_review",
        "representative_art": true,
        "notes": review.notes,
        "approved_by": serde_json::Value::Null,
        "approved_utc": serde_json::Value::Null,
    });
    std::fs::write(
        dir.join("review.json"),
        serde_json::to_vec_pretty(&review).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Write `review.json` for the already-built `level3_walk_jump_landing` scene
/// and generate all four remaining Task 28 production scenes.
pub fn write_all_production_scenes(repo_root: &Path) -> Result<(), String> {
    let scenes_root = repo_root.join("benchmarks/scenes");

    let walk_review = serde_json::json!({
        "schema_version": 1,
        "scene_id": "Level3WalkJumpLanding",
        "status": "pending_human_review",
        "representative_art": false,
        "notes": "Contact acceptance complete (15 bones, 26 art bindings, 10 heel/toe spans). Independent production gate & human visual sign-off pending.",
        "approved_by": serde_json::Value::Null,
        "approved_utc": serde_json::Value::Null,
    });
    std::fs::write(
        scenes_root.join("level3_walk_jump_landing/review.json"),
        serde_json::to_vec_pretty(&walk_review).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    build_basic_weapon_attack(&scenes_root.join("level3_basic_weapon_attack"))?;
    build_two_character_exchange(&scenes_root.join("level3_two_character_exchange"))?;
    build_dodge_roll_expression(&scenes_root.join("level3_dodge_roll_expression"))?;
    build_cinematic_reaction(&scenes_root.join("level3_cinematic_reaction"))?;
    Ok(())
}

fn build_basic_weapon_attack(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::new(FrameRate::new(FPS_NUM, FPS_DEN).unwrap());
    doc.simulation.ticks_per_frame = 2;
    doc.simulation.gravity = [0.0; 3];

    let body_png = solid_rgba_png(64, 96, 60, 140, 220, 255);
    let blade_png = solid_rgba_png(96, 24, 230, 230, 250, 255);
    let spark_wav = tone_wav_48k(250, 660.0, 0.5);
    let body_asset = AssetId::from_u128(0x2801_0001);
    let blade_asset = AssetId::from_u128(0x2801_0002);
    let audio_asset = AssetId::from_u128(0x2801_0003);
    import_bytes(dir, &mut doc, body_asset, "fighter.png", AssetKind::Image, &body_png)?;
    import_bytes(dir, &mut doc, blade_asset, "blade.png", AssetKind::Image, &blade_png)?;
    import_bytes(dir, &mut doc, audio_asset, "clang.wav", AssetKind::Audio, &spark_wav)?;

    let scene_id = SceneId::from_u128(0x2801_1000);
    let mut scene = SceneData::new("Level 3 — Basic Weapon Attack");
    add_ortho_camera(&mut scene, NodeId::from_u128(0x2801_0100), 10);

    let owner = NodeId::from_u128(0x2801_0200);
    let bone = NodeId::from_u128(0x2801_0201);
    let rig = Uuid::from_u128(0x2801_0202);
    let participant = Uuid::from_u128(0x2801_0203);
    let socket = Uuid::from_u128(0x2801_0204);
    add_participant_rig(
        &mut scene,
        WireParticipant { id: participant, entity: owner, rig, root_override: None },
        bone,
        Some(socket),
        "attacker",
        -1.5,
        body_asset,
    );

    let prop = NodeId::from_u128(0x2801_0300);
    let emitter = NodeId::from_u128(0x2801_0301);
    let weapon = Uuid::from_u128(0x2801_0302);
    let grip = Uuid::from_u128(0x2801_0303);
    let anchor = Uuid::from_u128(0x2801_0304);
    let arc = Uuid::from_u128(0x2801_0305);
    let seq = Uuid::from_u128(0x2801_0306);
    let act_ready = Uuid::from_u128(0x2801_0307);
    let act_swing = Uuid::from_u128(0x2801_0308);
    let audio_ev = EventDefinitionId::from_u128(0x2801_0309);

    scene.nodes.insert(
        prop,
        NodeData {
            name: "blade".into(),
            parent: Some(owner),
            asset: Some(blade_asset),
            properties: [(
                "rotation".into(),
                PropertyTrack {
                    default: Some(PropertyValue::Float(-0.6)),
                    keys: vec![
                        PropertyKey {
                            time: Rational::new(10, 24).unwrap(),
                            value: PropertyValue::Float(-0.6),
                            easing: Easing::Linear,
                        },
                        PropertyKey {
                            time: Rational::new(28, 24).unwrap(),
                            value: PropertyValue::Float(1.4),
                            easing: Easing::Linear,
                        },
                    ],
                },
            )]
            .into(),
        },
    );
    scene.nodes.insert(
        emitter,
        NodeData {
            name: "contact_spark".into(),
            parent: Some(prop),
            asset: None,
            properties: [(
                anim_project::property::PROPERTY_EVENT_EMITTER.into(),
                PropertyTrack::new(Some(PropertyValue::Bool(true))),
            )]
            .into(),
        },
    );
    scene.emitters.insert(
        emitter,
        EmitterSettings {
            spawn_rate: 12.0,
            initial_speed: 3.0,
            lifetime_ticks: 24,
            size: 0.35,
        },
    );
    scene.combat.grips.insert(
        grip,
        WireGripDefinition {
            id: grip,
            weapon,
            anchor,
            hand: socket,
            offset: WireLocalTransform { x: 0.6, y: 0.2, rotation: 0.0, depth: 0.1 },
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend: Rational::new(1, 1).unwrap(),
        },
    );
    scene.combat.weapons.insert(
        weapon,
        WireWeapon {
            id: weapon,
            entity: prop,
            owner: participant,
            anchors: vec![WireWeaponAnchor {
                socket: anchor,
                offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            }],
            collision: Vec::new(),
            trail: WireTrailSpec {
                enabled: true,
                width: 0.35,
                fade: 0.85,
                max_points: 16,
                clear_on_detach: true,
                break_distance: None,
            },
            tip: [1.5, 0.0],
        },
    );
    scene.combat.arcs.insert(
        arc,
        vec![
            WireArcKey { at: FramePos::from_f64(10.0), angle: -0.6 },
            WireArcKey { at: FramePos::from_f64(28.0), angle: 1.4 },
        ],
    );
    scene.combat.weapon_tracks.insert(
        weapon,
        WireWeaponTrack {
            weapon,
            state: WireAttachState::Attached { grip },
            action: WireWeaponAction::Ready,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
        },
    );
    let mut actions = BTreeMap::new();
    actions.insert(
        act_ready,
        WireActionRecord {
            id: act_ready,
            participant,
            weapon,
            start: FramePos::zero(),
            duration: Rational::new(10, 1).unwrap(),
            kind: WireWeaponAction::Ready,
        },
    );
    actions.insert(
        act_swing,
        WireActionRecord {
            id: act_swing,
            participant,
            weapon,
            start: FramePos::from_f64(10.0),
            duration: Rational::new(20, 1).unwrap(),
            kind: WireWeaponAction::Swing { arc },
        },
    );
    scene.combat.sequences.insert(
        seq,
        WireCombatSequence {
            id: seq,
            participants: vec![participant],
            actions,
            contacts: BTreeMap::new(),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );
    scene.events.insert(
        audio_ev,
        EventDefinition {
            name: "blade_clang".into(),
            kind: EventKind::Cue,
            priority: 0,
            source: prop,
            asset: Some(audio_asset),
            times: vec![Rational::new(18, 24).unwrap()],
            params: [("gain".into(), PropertyValue::Float(0.6))].into(),
        },
    );

    doc.scenes.insert(scene_id, scene);
    write_scene_files(
        dir,
        &doc,
        "Level3BasicWeaponAttack",
        "Level 3 — Basic Weapon Attack",
        60,
        "pcm",
        SceneReview {
            frames: serde_json::json!({ "ready": 4, "swing_start": 12, "contact": 18, "follow_through": 30 }),
            notes: "Representative weapon attack scene with grip, trail, spark emitter, and contact audio cue.",
        },
    )
}

fn build_two_character_exchange(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::new(FrameRate::new(FPS_NUM, FPS_DEN).unwrap());
    doc.simulation.ticks_per_frame = 2;

    let a_png = solid_rgba_png(64, 96, 220, 80, 60, 255);
    let b_png = solid_rgba_png(64, 96, 60, 180, 120, 255);
    let a_asset = AssetId::from_u128(0x2802_0001);
    let b_asset = AssetId::from_u128(0x2802_0002);
    import_bytes(dir, &mut doc, a_asset, "actor_a.png", AssetKind::Image, &a_png)?;
    import_bytes(dir, &mut doc, b_asset, "actor_b.png", AssetKind::Image, &b_png)?;

    let scene_id = SceneId::from_u128(0x2802_1000);
    let mut scene = SceneData::new("Level 3 — Two-Character Exchange");
    add_ortho_camera(&mut scene, NodeId::from_u128(0x2802_0100), 10);

    let owner_a = NodeId::from_u128(0x2802_0200);
    let bone_a = NodeId::from_u128(0x2802_0201);
    let rig_a = Uuid::from_u128(0x2802_0202);
    let part_a = Uuid::from_u128(0x2802_0203);
    let sock_a = Uuid::from_u128(0x2802_0204);
    add_participant_rig(
        &mut scene,
        WireParticipant { id: part_a, entity: owner_a, rig: rig_a, root_override: None },
        bone_a,
        Some(sock_a),
        "actor_a",
        -2.0,
        a_asset,
    );

    let owner_b = NodeId::from_u128(0x2802_0300);
    let bone_b = NodeId::from_u128(0x2802_0301);
    let rig_b = Uuid::from_u128(0x2802_0302);
    let part_b = Uuid::from_u128(0x2802_0303);
    let sock_b = Uuid::from_u128(0x2802_0304);
    add_participant_rig(
        &mut scene,
        WireParticipant { id: part_b, entity: owner_b, rig: rig_b, root_override: None },
        bone_b,
        Some(sock_b),
        "actor_b",
        2.0,
        b_asset,
    );

    let w_a = Uuid::from_u128(0x2802_0400);
    let w_b = Uuid::from_u128(0x2802_0401);
    let prop_a = NodeId::from_u128(0x2802_0402);
    let prop_b = NodeId::from_u128(0x2802_0403);
    scene.nodes.insert(
        prop_a,
        NodeData {
            name: "gauntlet_a".into(),
            parent: Some(owner_a),
            asset: None,
            properties: Default::default(),
        },
    );
    scene.nodes.insert(
        prop_b,
        NodeData {
            name: "guard_b".into(),
            parent: Some(owner_b),
            asset: None,
            properties: Default::default(),
        },
    );
    scene.combat.weapons.insert(
        w_a,
        WireWeapon {
            id: w_a,
            entity: prop_a,
            owner: part_a,
            anchors: Vec::new(),
            collision: Vec::new(),
            trail: WireTrailSpec {
                enabled: false,
                width: 0.1,
                fade: 0.9,
                max_points: 4,
                clear_on_detach: true,
                break_distance: None,
            },
            tip: [1.0, 0.0],
        },
    );
    scene.combat.weapons.insert(
        w_b,
        WireWeapon {
            id: w_b,
            entity: prop_b,
            owner: part_b,
            anchors: Vec::new(),
            collision: Vec::new(),
            trail: WireTrailSpec {
                enabled: false,
                width: 0.1,
                fade: 0.9,
                max_points: 4,
                clear_on_detach: true,
                break_distance: None,
            },
            tip: [-1.0, 0.0],
        },
    );

    let arc = Uuid::from_u128(0x2802_0405);
    scene.combat.arcs.insert(
        arc,
        vec![
            WireArcKey { at: FramePos::from_f64(12.0), angle: -0.5 },
            WireArcKey { at: FramePos::from_f64(28.0), angle: 0.8 },
        ],
    );
    let seq_id = Uuid::from_u128(0x2802_0410);
    let act_a = Uuid::from_u128(0x2802_0411);
    let act_b = Uuid::from_u128(0x2802_0412);
    let contact_id = Uuid::from_u128(0x2802_0413);
    let mut actions = BTreeMap::new();
    actions.insert(
        act_a,
        WireActionRecord {
            id: act_a,
            participant: part_a,
            weapon: w_a,
            start: FramePos::from_f64(12.0),
            duration: Rational::new(16, 1).unwrap(),
            kind: WireWeaponAction::Swing { arc },
        },
    );
    actions.insert(
        act_b,
        WireActionRecord {
            id: act_b,
            participant: part_b,
            weapon: w_b,
            start: FramePos::from_f64(14.0),
            duration: Rational::new(18, 1).unwrap(),
            kind: WireWeaponAction::Block,
        },
    );
    let mut contacts = BTreeMap::new();
    contacts.insert(
        contact_id,
        WireContactMarker {
            id: contact_id,
            at: FramePos::from_f64(18.0),
            attacker: WireAttackerPoint {
                weapon: w_a,
                bone: bone_a.0,
                position: [0.5, 0.0],
            },
            target: WireTargetPoint {
                participant: part_b,
                bone: bone_b.0,
                position: [1.5, 0.0],
            },
            duration: Rational::new(4, 1).unwrap(),
            reaction: Some(WireReactionEvent {
                target: bone_b.0,
                kind: WireReactionKind::Block,
                intensity: 0.8,
                frame: FramePos::from_f64(18.0),
                motion: Some(WireReactionMotion::BoneAngles {
                    offsets: [(bone_b.0, 0.25)].into(),
                }),
                recovery: Some(Rational::new(12, 24).unwrap()),
            }),
            effect_cue: None,
            audio_cue: None,
        },
    );
    scene.combat.sequences.insert(
        seq_id,
        WireCombatSequence {
            id: seq_id,
            participants: vec![part_a, part_b],
            actions,
            contacts,
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );

    doc.scenes.insert(scene_id, scene);
    write_scene_files(
        dir,
        &doc,
        "Level3TwoCharacterExchange",
        "Level 3 — Two-Character Exchange",
        72,
        "none",
        SceneReview {
            frames: serde_json::json!({ "approach": 8, "contact": 18, "block_react": 22, "recovery": 42 }),
            notes: "Representative two-actor exchange with distinct participant IDs, synchronized contact, block and recovery.",
        },
    )
}

fn build_dodge_roll_expression(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::new(FrameRate::new(FPS_NUM, FPS_DEN).unwrap());
    doc.simulation.ticks_per_frame = 2;

    let body_png = solid_rgba_png(64, 96, 170, 90, 210, 255);
    let expr_png = solid_rgba_png(48, 48, 250, 210, 90, 255);
    let body_asset = AssetId::from_u128(0x2803_0001);
    let expr_asset = AssetId::from_u128(0x2803_0002);
    import_bytes(dir, &mut doc, body_asset, "roller.png", AssetKind::Image, &body_png)?;
    import_bytes(dir, &mut doc, expr_asset, "grimace.png", AssetKind::Image, &expr_png)?;

    let scene_id = SceneId::from_u128(0x2803_1000);
    let mut scene = SceneData::new("Level 3 — Dodge, Roll and Expression");
    add_ortho_camera(&mut scene, NodeId::from_u128(0x2803_0100), 8);

    let owner = NodeId::from_u128(0x2803_0200);
    let bone = NodeId::from_u128(0x2803_0201);
    let rig = Uuid::from_u128(0x2803_0202);
    let part = Uuid::from_u128(0x2803_0203);
    add_participant_rig(
        &mut scene,
        WireParticipant { id: part, entity: owner, rig, root_override: None },
        bone,
        None,
        "dodge_actor",
        0.0,
        body_asset,
    );
    if let Some(node) = scene.nodes.get_mut(&owner) {
        node.properties.insert(
            "rotation".into(),
            PropertyTrack {
                default: Some(PropertyValue::Float(0.0)),
                keys: vec![
                    PropertyKey {
                        time: Rational::new(10, 24).unwrap(),
                        value: PropertyValue::Float(0.0),
                        easing: Easing::Linear,
                    },
                    PropertyKey {
                        time: Rational::new(34, 24).unwrap(),
                        value: PropertyValue::Float(std::f64::consts::TAU),
                        easing: Easing::Linear,
                    },
                ],
            },
        );
    }

    doc.face.target_node = Some(owner);
    doc.face.rig = Some(FaceRig {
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
    let key = FaceKey::simple(1, 0, 0);
    doc.face.cels.insert(key, CelRef("grimace.png".into()));
    doc.face.insert_override(FaceCelOverride {
        id: OverrideId::from_u64(1),
        range: (FramePos::from_f64(18.0), FramePos::from_f64(36.0)),
        key,
        cel: CelRef("grimace.png".into()),
        layer: FaceCelLayer::Full,
        blend: FaceCelBlend::CrossFade { frames: Rational::new(4, 1).unwrap() },
        cull_mask: DeformMask::ALL,
        priority: 1,
    });

    doc.scenes.insert(scene_id, scene);
    write_scene_files(
        dir,
        &doc,
        "Level3DodgeRollExpression",
        "Level 3 — Dodge, Roll and Expression",
        60,
        "none",
        SceneReview {
            frames: serde_json::json!({ "launch": 10, "mid_roll": 22, "expression_peak": 27, "land": 38 }),
            notes: "Representative dodge-roll scene with full root turn and cross-faded expression override.",
        },
    )
}

fn build_cinematic_reaction(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::new(FrameRate::new(FPS_NUM, FPS_DEN).unwrap());
    doc.simulation.ticks_per_frame = 2;

    let bg_png = solid_rgba_png(128, 72, 30, 40, 70, 255);
    let mid_png = solid_rgba_png(64, 96, 80, 170, 230, 255);
    let fg_png = solid_rgba_png(48, 48, 240, 180, 70, 220);
    let cue_wav = tone_wav_48k(300, 440.0, 0.45);
    let bg_asset = AssetId::from_u128(0x2804_0001);
    let mid_asset = AssetId::from_u128(0x2804_0002);
    let fg_asset = AssetId::from_u128(0x2804_0003);
    let cue_asset = AssetId::from_u128(0x2804_0004);
    import_bytes(dir, &mut doc, bg_asset, "bg_layer.png", AssetKind::Image, &bg_png)?;
    import_bytes(dir, &mut doc, mid_asset, "hero.png", AssetKind::Image, &mid_png)?;
    import_bytes(dir, &mut doc, fg_asset, "fg_scarf.png", AssetKind::Image, &fg_png)?;
    import_bytes(dir, &mut doc, cue_asset, "reaction_cue.wav", AssetKind::Audio, &cue_wav)?;

    let scene_id = SceneId::from_u128(0x2804_1000);
    let mut scene = SceneData::new("Level 3 — Cinematic Reaction");

    let cam_wide = NodeId::from_u128(0x2804_0100);
    let cam_close = NodeId::from_u128(0x2804_0101);
    add_ortho_camera(&mut scene, cam_wide, 12);
    add_ortho_camera(&mut scene, cam_close, 5);
    scene.shot_board.shots = vec![
        ShotV1 {
            id: Uuid::from_u128(0x2804_0110),
            camera: cam_wide,
            start: FramePos::zero(),
            end: FramePos::from_f64(36.0),
            priority: 0,
            transition_out: Some(ShotTransitionV1::CrossFade {
                duration: Rational::new(8, 1).unwrap(),
            }),
            simulate_when_inactive: false,
            rig_override: None,
        },
        ShotV1 {
            id: Uuid::from_u128(0x2804_0111),
            camera: cam_close,
            start: FramePos::from_f64(28.0),
            end: FramePos::from_f64(72.0),
            priority: 0,
            transition_out: None,
            simulate_when_inactive: true,
            rig_override: None,
        },
    ];

    let bg = NodeId::from_u128(0x2804_0200);
    scene.nodes.insert(
        bg,
        NodeData {
            name: "background".into(),
            parent: None,
            asset: Some(bg_asset),
            properties: [(
                "depth".into(),
                PropertyTrack::new(Some(PropertyValue::Float(4.0))),
            )]
            .into(),
        },
    );

    let hero = NodeId::from_u128(0x2804_0201);
    let hero_bone = NodeId::from_u128(0x2804_0202);
    add_participant_rig(
        &mut scene,
        WireParticipant {
            id: Uuid::from_u128(0x2804_0204),
            entity: hero,
            rig: Uuid::from_u128(0x2804_0203),
            root_override: None,
        },
        hero_bone,
        None,
        "hero",
        0.0,
        mid_asset,
    );

    let scarf = NodeId::from_u128(0x2804_0205);
    scene.nodes.insert(
        scarf,
        NodeData {
            name: "scarf_follow_through".into(),
            parent: Some(hero),
            asset: Some(fg_asset),
            properties: [(
                "depth".into(),
                PropertyTrack::new(Some(PropertyValue::Float(-1.5))),
            )]
            .into(),
        },
    );
    scene.springs.insert(
        SpringEdgeId::from_u128(0x2804_0206),
        SpringEdge { a: hero, b: scarf, rest_length: 0.5, stiffness: 120.0 },
    );

    let cue = EventDefinitionId::from_u128(0x2804_0300);
    scene.events.insert(
        cue,
        EventDefinition {
            name: "reaction_cue".into(),
            kind: EventKind::Cue,
            priority: 0,
            source: hero,
            asset: Some(cue_asset),
            times: vec![Rational::new(32, 24).unwrap()],
            params: [("gain".into(), PropertyValue::Float(0.6))].into(),
        },
    );

    doc.scenes.insert(scene_id, scene);
    write_scene_files(
        dir,
        &doc,
        "Level3CinematicReaction",
        "Level 3 — Cinematic Reaction",
        72,
        "pcm",
        SceneReview {
            frames: serde_json::json!({ "wide": 10, "transition_mid": 32, "close_up": 48, "settled": 64 }),
            notes: "Representative cinematic reaction with 3 depth layers, spring follow-through, cross-fade camera transition, and timed audio cue.",
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "writes the four Task 28 production scenes and review records to benchmarks/scenes/"]
    fn generate_task28_production_scenes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        write_all_production_scenes(&root).expect("generate task 28 production scenes");
    }
}
