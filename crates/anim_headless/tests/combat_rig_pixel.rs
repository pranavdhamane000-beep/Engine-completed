use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};
use anim_core::{AssetId, FramePos, FrameRate, NodeId, ProjectId, Rational, SceneId};
use anim_project::property::{PROPERTY_CAMERA, PROPERTY_CHARACTER_RIG, PROPERTY_Z};
use anim_project::schema::camera::{AuthoredCamera, CameraKey, ProjectionMode};
use anim_project::schema::character::{
    BoneRest, CharacterBinding, CharacterBone, SocketLocal, SocketSpec, WireJointLimit,
    WireSocketKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::schema::combat::*;
use anim_project::{
    Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use uuid::Uuid;

const OWNER: u128 = 200;
const ROOT_A: u128 = 210;
const ART_A: u128 = 211;
const ROOT_B: u128 = 220;
const ART_B: u128 = 221;
const PROP: u128 = 230;
const CAMERA: u128 = 240;
const PARTICIPANT: u128 = 300;
const WEAPON: u128 = 301;
const ANCHOR: u128 = 302;
const GRIP: u128 = 303;
const SEQUENCE: u128 = 304;
const ACTION: u128 = 305;
const LOGICAL_HAND: u128 = 200;
const HAND_A: u128 = 211;
const HAND_B: u128 = 221;
const RIG_A: u128 = 0xA100;
const RIG_B: u128 = 0xB200;

fn ffmpeg_path() -> PathBuf {
    PathBuf::from("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffmpeg.exe")
}

fn add_solid_png(doc: &mut ProjectDocument, root: &Path, id: u128, rgba: [u8; 4]) {
    let pixels = rgba.repeat(16);
    let png = anim_test_support::png::png_rgba8(4, 4, &pixels);
    let hash = ContentHash(*blake3::hash(&png).as_bytes());
    let asset_id = AssetId::from_u128(id);
    doc.assets
        .insert(
            AssetManifestEntry::new(
                asset_id,
                hash,
                png.len() as u64,
                AssetKind::Image,
                1,
                vec![],
                format!("solid{id}.png"),
            )
            .unwrap(),
        )
        .unwrap();
    let store = anim_assets::AssetStore::new(root);
    let object = store.object_path(&hash);
    std::fs::create_dir_all(object.parent().unwrap()).unwrap();
    std::fs::write(object, png).unwrap();
}

fn node(parent: Option<NodeId>, asset: Option<AssetId>) -> NodeData {
    NodeData { name: String::new(), parent, asset, properties: BTreeMap::new() }
}

fn binding(root: NodeId, art: NodeId, hand: Uuid, rig: Uuid) -> CharacterBinding {
    CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: rig,
        root,
        bones: BTreeMap::from([(
            root,
            CharacterBone {
                parent: None,
                rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                length: 1.0,
                limit: WireJointLimit::Free,
                deform: true,
            },
        )]),
        sockets: BTreeMap::from([(
            hand,
            SocketSpec {
                bone: root,
                local: SocketLocal {
                    x: 0.0,
                    y: 1.0,
                    rotation: 0.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    depth: 0.0,
                },
                kind: WireSocketKind::Hand { is_left: false },
            },
        )]),
        bindings: BTreeMap::from([(art, art_binding(root))]),
        skins: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        mechanic: None,
        face: None,
    }
}

fn art_binding(bone: NodeId) -> anim_project::schema::character::ArtBinding {
    anim_project::schema::character::ArtBinding { bone }
}

fn mapping(rig: Uuid, hand: Uuid) -> CombatRigBindingV1 {
    CombatRigBindingV1 {
        version: COMBAT_RIG_BINDING_VERSION,
        rig_id: rig,
        hand_sockets: BTreeMap::from([(Uuid::from_u128(LOGICAL_HAND), hand)]),
        bones: BTreeMap::new(),
    }
}

fn fixture(root: &Path) -> (PathBuf, PathBuf) {
    let mut doc = ProjectDocument::with_id(
        ProjectId::from_u128(0xC001),
        FrameRate::new(24, 1).unwrap(),
    );
    add_solid_png(&mut doc, root, 70, [0, 255, 255, 255]);
    add_solid_png(&mut doc, root, 71, [255, 0, 255, 255]);
    add_solid_png(&mut doc, root, 72, [255, 255, 255, 255]);
    let mut scene = SceneData::new("multi-rig combat pixels");
    let owner = NodeId::from_u128(OWNER);
    let root_a = NodeId::from_u128(ROOT_A);
    let art_a = NodeId::from_u128(ART_A);
    let root_b = NodeId::from_u128(ROOT_B);
    let art_b = NodeId::from_u128(ART_B);
    let prop = NodeId::from_u128(PROP);
    let camera = NodeId::from_u128(CAMERA);
    let rig_a = Uuid::from_u128(RIG_A);
    let rig_b = Uuid::from_u128(RIG_B);
    let hand_a = Uuid::from_u128(HAND_A);
    let hand_b = Uuid::from_u128(HAND_B);
    let participant = Uuid::from_u128(PARTICIPANT);
    let weapon = Uuid::from_u128(WEAPON);
    let grip = Uuid::from_u128(GRIP);

    scene.nodes.insert(owner, node(None, None));
    scene.nodes.insert(root_a, node(Some(owner), None));
    scene.nodes.insert(root_b, node(Some(owner), None));
    let mut art_node_a = node(Some(root_a), Some(AssetId::from_u128(70)));
    art_node_a
        .properties
        .insert(PROPERTY_Z.into(), PropertyTrack::new(Some(PropertyValue::Float(1.0))));
    let mut art_node_b = node(Some(root_b), Some(AssetId::from_u128(71)));
    art_node_b
        .properties
        .insert(PROPERTY_Z.into(), PropertyTrack::new(Some(PropertyValue::Float(1.0))));
    let mut prop_node = node(None, Some(AssetId::from_u128(72)));
    prop_node
        .properties
        .insert(PROPERTY_Z.into(), PropertyTrack::new(Some(PropertyValue::Float(2.0))));
    scene.nodes.insert(art_a, art_node_a);
    scene.nodes.insert(art_b, art_node_b);
    scene.nodes.insert(prop, prop_node);
    scene.nodes.get_mut(&owner).unwrap().properties.insert(
        PROPERTY_CHARACTER_RIG.into(),
        PropertyTrack {
            default: Some(PropertyValue::Text(rig_a.to_string())),
            keys: vec![PropertyKey {
                time: Rational::new(1, 24).unwrap(),
                value: PropertyValue::Text(rig_b.to_string()),
                easing: Easing::Step,
            }],
        },
    );
    scene.characters.insert(owner, binding(root_a, art_a, hand_a, rig_a));
    scene
        .character_variants
        .insert(owner, BTreeMap::from([(rig_b, binding(root_b, art_b, hand_b, rig_b))]));

    let mut camera_node = node(None, None);
    camera_node.properties.insert(
        PROPERTY_CAMERA.into(),
        PropertyTrack::new(Some(PropertyValue::Bool(true))),
    );
    scene.nodes.insert(camera, camera_node);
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
    scene.combat.participants.insert(
        participant,
        WireParticipant { id: participant, entity: owner, rig: rig_a, root_override: None },
    );
    scene.combat.weapons.insert(
        weapon,
        WireWeapon {
            id: weapon,
            entity: prop,
            owner: participant,
            anchors: vec![WireWeaponAnchor {
                socket: Uuid::from_u128(ANCHOR),
                offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            }],
            collision: Vec::new(),
            trail: WireTrailSpec::default(),
            tip: [1.0, 0.0],
        },
    );
    scene.combat.grips.insert(
        grip,
        WireGripDefinition {
            id: grip,
            weapon,
            anchor: Uuid::from_u128(ANCHOR),
            hand: Uuid::from_u128(LOGICAL_HAND),
            offset: WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend: Rational::zero(),
        },
    );
    scene.combat.sequences.insert(
        Uuid::from_u128(SEQUENCE),
        WireCombatSequence {
            id: Uuid::from_u128(SEQUENCE),
            participants: vec![participant],
            actions: BTreeMap::from([(
                Uuid::from_u128(ACTION),
                WireActionRecord {
                    id: Uuid::from_u128(ACTION),
                    participant,
                    weapon,
                    start: FramePos::zero(),
                    duration: Rational::new(2, 1).unwrap(),
                    kind: WireWeaponAction::Ready,
                },
            )]),
            contacts: BTreeMap::new(),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );
    scene.combat.weapon_tracks.insert(
        weapon,
        WireWeaponTrack {
            weapon,
            state: WireAttachState::Attached { grip },
            action: WireWeaponAction::Idle,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
        },
    );
    scene.combat.rig_bindings.insert(
        participant,
        BTreeMap::from([(rig_a, mapping(rig_a, hand_a)), (rig_b, mapping(rig_b, hand_b))]),
    );
    let scene_id = SceneId::from_u128(0xC002);
    doc.scenes.insert(scene_id, scene);
    let switched = root.join("switched.anim.json");
    anim_project::save_atomic(&doc, &switched).unwrap();

    let mut reference = doc.clone();
    let scene = reference.scenes.get_mut(&scene_id).unwrap();
    let variant = scene.character_variants.remove(&owner).unwrap().remove(&rig_b).unwrap();
    scene.characters.insert(owner, variant);
    scene.nodes.remove(&root_a);
    scene.nodes.remove(&art_a);
    scene.nodes.get_mut(&owner).unwrap().properties.remove(PROPERTY_CHARACTER_RIG);
    scene.combat.participants.get_mut(&participant).unwrap().rig = rig_b;
    scene.combat.grips.get_mut(&grip).unwrap().hand = hand_b;
    scene.combat.rig_bindings.clear();
    let standalone = root.join("standalone.anim.json");
    anim_project::save_atomic(&reference, &standalone).unwrap();
    (switched, standalone)
}

fn run_export(project: &Path, output: &Path) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(root)
        .args(["export", "--project"])
        .arg(project)
        .args(["--output"])
        .arg(output)
        .args([
            "--frames",
            "0..2",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--quality",
            "high",
            "--alpha",
            "keep",
            "--audio",
            "none",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

fn decode(path: &Path) -> Vec<u8> {
    let result = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    result.stdout
}

fn frame_difference(a: &[u8], b: &[u8], frame: usize) -> (usize, u8) {
    const FRAME_BYTES: usize = 64 * 48 * 4;
    let start = frame * FRAME_BYTES;
    let end = start + FRAME_BYTES;
    let (a_pixels, a_tail) = a[start..end].as_chunks::<4>();
    let (b_pixels, b_tail) = b[start..end].as_chunks::<4>();
    assert!(a_tail.is_empty() && b_tail.is_empty());
    let mut changed = 0;
    let mut maximum = 0;
    for (left, right) in a_pixels.iter().zip(b_pixels) {
        if left != right {
            changed += 1;
        }
        for (x, y) in left.iter().zip(right) {
            maximum = maximum.max(x.abs_diff(*y));
        }
    }
    (changed, maximum)
}

#[test]
fn multi_rig_combat_switch_matches_standalone_reference_pixels() {
    let directory = tempfile::tempdir().unwrap();
    let (switched, standalone) = fixture(directory.path());
    let switched_output = directory.path().join("switched.mov");
    let standalone_output = directory.path().join("standalone.mov");
    run_export(&switched, &switched_output);
    run_export(&standalone, &standalone_output);
    let switched_pixels = decode(&switched_output);
    let standalone_pixels = decode(&standalone_output);
    assert_eq!(switched_pixels.len(), 2 * 64 * 48 * 4);
    assert_eq!(standalone_pixels.len(), switched_pixels.len());
    let before = frame_difference(&switched_pixels, &standalone_pixels, 0);
    assert!(
        before.0 > 0 && before.1 > 0,
        "fixture must distinguish rig A from rig B: {before:?}"
    );
    let after = frame_difference(&switched_pixels, &standalone_pixels, 1);
    assert_eq!(after, (0, 0), "mapped combat frame must match standalone rig B: {after:?}");
}
