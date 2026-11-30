//! Task 08 decoded-pixel acceptance (blueprint complete-when): a solved rig
//! transform must move bound artwork in the exported pixels while an unbound
//! prop stays fixed. Removing the sim pose lookup would leave the marker at
//! its authored position in both phases and fail the movement assertion.

use std::path::{Path, PathBuf};
use std::process::Command;

fn ffmpeg_path() -> PathBuf {
    PathBuf::from("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffmpeg.exe")
}

fn run_export_raw(project: &Path, out: &Path, extra: &[&str]) -> (bool, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(root)
        .args(["export", "--project"])
        .arg(project)
        .args(["--output"])
        .arg(out)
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
            "--timeout",
            "120",
            "--overwrite",
        ])
        .args(extra)
        .output()
        .expect("run production binary");
    (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned())
}

use anim_project::schema::character::IkTargetKey;
use std::collections::BTreeMap;

fn add_solid_png(
    doc: &mut anim_project::ProjectDocument,
    root: &Path,
    id: u128,
    rgba: [u8; 4],
) {
    let pixels = rgba.repeat(16);
    let png = anim_test_support::png::png_rgba8(4, 4, &pixels);
    let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
    let asset_id = anim_core::AssetId::from_u128(id);
    doc.assets
        .insert(
            anim_assets::AssetManifestEntry::new(
                asset_id,
                hash,
                png.len() as u64,
                anim_assets::AssetKind::Image,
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
    std::fs::write(&object, &png).unwrap();
}

/// Build a project with: owner -> root_j -> b1 -> b2 -> eff, a cyan art child
/// on b1, and a cyan prop on owner. Returns (path, art_id, prop_id).
fn rigged_fixture(
    root: &Path,
) -> (std::path::PathBuf, anim_core::NodeId, anim_core::NodeId) {
    let mut doc =
        anim_test_support::scenes::build(anim_test_support::scenes::TestSceneId::TestA)
            .document;
    add_solid_png(&mut doc, root, 60, [0, 255, 255, 255]); // cyan marker
    add_solid_png(&mut doc, root, 61, [255, 0, 255, 255]); // magenta prop
    let scene_id = *doc.scenes.keys().next().unwrap();
    let scene = doc.scenes.get_mut(&scene_id).unwrap();
    scene.nodes.clear();
    scene.events.clear();
    scene.tracks.clear();
    scene.markers.clear();
    scene.springs.clear();
    scene.emitters.clear();
    scene.chains.clear();
    let owner = anim_core::NodeId::from_u128(100);
    let root_j = anim_core::NodeId::from_u128(101);
    let b1 = anim_core::NodeId::from_u128(102);
    let b2 = anim_core::NodeId::from_u128(103);
    let eff = anim_core::NodeId::from_u128(104);
    let art = anim_core::NodeId::from_u128(105);
    let prop = anim_core::NodeId::from_u128(106);
    let node = |parent| anim_project::NodeData {
        name: String::new(),
        parent,
        asset: None,
        properties: BTreeMap::new(),
    };
    scene.nodes.insert(owner, node(None));
    scene.nodes.insert(root_j, node(Some(owner)));
    scene.nodes.insert(b1, node(Some(root_j)));
    scene.nodes.insert(b2, node(Some(b1)));
    scene.nodes.insert(eff, node(Some(b2)));
    let mut art_node = node(Some(b1));
    art_node.asset = Some(anim_core::AssetId::from_u128(60));
    use anim_project::{Easing, PropertyKey, PropertyTrack, PropertyValue};
    art_node.properties.insert(
        anim_scene::hierarchy::PROPERTY_TRANSLATION_X.into(),
        PropertyTrack {
            default: Some(PropertyValue::Float(0.8)),
            keys: vec![PropertyKey {
                time: anim_core::Rational::zero(),
                value: PropertyValue::Float(0.8),
                easing: Easing::Linear,
            }],
        },
    );
    scene.nodes.insert(art, art_node);
    let mut prop_node = node(Some(owner));
    prop_node.asset = Some(anim_core::AssetId::from_u128(61));
    scene.nodes.insert(prop, prop_node);

    use anim_project::schema::character::*;
    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: uuid::Uuid::from_u128(900),
        root: root_j,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };
    let bone = |parent: Option<u128>, x: f64, len: f64, deform: bool| CharacterBone {
        parent: parent.map(anim_core::NodeId::from_u128),
        rest: BoneRest { x, y: 0.0, rotation: 0.0, depth: 0.0 },
        length: len,
        limit: if deform { WireJointLimit::Free } else { WireJointLimit::Fixed },
        deform,
    };
    binding.bones.insert(root_j, bone(None, 0.0, 0.0, false));
    binding.bones.insert(b1, bone(Some(101), 0.0, 1.0, true));
    binding.bones.insert(b2, bone(Some(102), 1.0, 1.0, true));
    binding.bones.insert(eff, bone(Some(103), 1.0, 0.5, true));
    let cid = uuid::Uuid::from_u128(901);
    binding.chains.insert(
        cid,
        IkChainSpec {
            bones: vec![b1, b2],
            effector: eff,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );
    binding.bindings.insert(art, ArtBinding { bone: b1 });
    // target set later per phase
    scene.characters.insert(owner, binding);

    let path = root.join("project.anim.json");
    std::fs::write(&path, anim_project::canonical_json(&doc).unwrap()).unwrap();
    (path, art, prop)
}

fn set_target(root: &Path, x: f64, y: f64) {
    let path = root.join("project.anim.json");
    let mut doc = anim_project::load_document(&path).unwrap();
    let scene_id = *doc.scenes.keys().next().unwrap();
    let scene = doc.scenes.get_mut(&scene_id).unwrap();
    let binding = scene.characters.values_mut().next().unwrap();
    let cid = *binding.chains.keys().next().unwrap();
    binding.targets.insert(
        cid,
        vec![IkTargetKey {
            at: anim_core::FramePos::from_f64(0.0),
            x,
            y,
            orientation: 0.0,
            weight: 1.0,
            node: None,
        }],
    );
    std::fs::write(&path, anim_project::canonical_json(&doc).unwrap()).unwrap();
}

fn two_rig_fixture(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    use anim_core::{FramePos, FrameRate, NodeId, ProjectId, Rational, SceneId};
    use anim_project::property::{PROPERTY_CHARACTER_RIG, PROPERTY_Z};
    use anim_project::schema::character::{
        ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
        CHARACTER_SCHEMA_VERSION,
    };
    use anim_project::schema::face_data::{
        CharacterFaceBindingV1, FacePartBinding, CHARACTER_FACE_BINDING_VERSION,
    };
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey,
        OverrideId,
    };
    use anim_project::schema::face_rig::{
        FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
    };
    use anim_project::{
        Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue,
        SceneData,
    };

    let mut doc = ProjectDocument::with_id(
        ProjectId::from_u128(0x5201),
        FrameRate::new(24, 1).unwrap(),
    );
    add_solid_png(&mut doc, root, 70, [0, 255, 255, 255]);
    add_solid_png(&mut doc, root, 71, [255, 0, 255, 255]);
    add_solid_png(&mut doc, root, 72, [255, 255, 255, 128]);
    add_solid_png(&mut doc, root, 73, [0, 255, 0, 255]);
    add_solid_png(&mut doc, root, 74, [255, 255, 0, 255]);
    add_solid_png(&mut doc, root, 75, [255, 0, 0, 128]);
    let mut scene = SceneData::new("two-angle pixel acceptance");
    let owner = NodeId::from_u128(200);
    let root_a = NodeId::from_u128(210);
    let art_a = NodeId::from_u128(211);
    let mouth_a = NodeId::from_u128(212);
    let root_b = NodeId::from_u128(220);
    let art_b = NodeId::from_u128(221);
    let mouth_b = NodeId::from_u128(222);
    let rig_a = uuid::Uuid::from_u128(0xA001);
    let rig_b = uuid::Uuid::from_u128(0xB002);
    let node = |parent: Option<NodeId>, asset: Option<anim_core::AssetId>| NodeData {
        name: String::new(),
        parent,
        asset,
        properties: BTreeMap::new(),
    };
    let mut owner_node = node(None, None);
    owner_node.properties.insert(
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
    scene.nodes.insert(owner, owner_node);
    scene.nodes.insert(root_a, node(Some(owner), None));
    scene.nodes.insert(root_b, node(Some(owner), None));
    let mut art_node_a = node(Some(root_a), Some(anim_core::AssetId::from_u128(70)));
    art_node_a
        .properties
        .insert(PROPERTY_Z.into(), PropertyTrack::new(Some(PropertyValue::Float(1.0))));
    let mut art_node_b = node(Some(root_b), Some(anim_core::AssetId::from_u128(71)));
    art_node_b
        .properties
        .insert(PROPERTY_Z.into(), PropertyTrack::new(Some(PropertyValue::Float(1.0))));
    scene.nodes.insert(art_a, art_node_a);
    scene.nodes.insert(art_b, art_node_b);
    scene
        .nodes
        .insert(mouth_a, node(Some(root_a), Some(anim_core::AssetId::from_u128(73))));
    scene
        .nodes
        .insert(mouth_b, node(Some(root_b), Some(anim_core::AssetId::from_u128(74))));
    let cel = CelRef("solid72.png".into());
    let binding = |root: NodeId, art: NodeId, mouth: NodeId, rig: uuid::Uuid, cel_asset| {
        CharacterBinding {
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
                parts: vec![FacePartBinding {
                    node: mouth,
                    mask_bit: 0,
                    zone: FaceZone::Jaw,
                }],
                cel_assets: BTreeMap::from([(
                    cel.clone(),
                    anim_core::AssetId::from_u128(cel_asset),
                )]),
            }),
        }
    };
    scene.characters.insert(owner, binding(root_a, art_a, mouth_a, rig_a, 72));
    scene.character_variants.insert(
        owner,
        BTreeMap::from([(rig_b, binding(root_b, art_b, mouth_b, rig_b, 75))]),
    );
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
    let key = FaceKey::simple(0, 0, 0);
    doc.face.cels.insert(key, cel.clone());
    doc.face.overrides.push(FaceCelOverride {
        id: OverrideId::from_u64(1),
        range: (FramePos::zero(), FramePos::new(2, Rational::zero()).unwrap()),
        key,
        cel,
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask::ALL,
        priority: 0,
    });
    let scene_id = SceneId::from_u128(0x5202);
    doc.scenes.insert(scene_id, scene);
    let switched = root.join("switched.anim.json");
    anim_project::save_atomic(&doc, &switched).unwrap();

    let mut reference = doc.clone();
    let scene = reference.scenes.get_mut(&scene_id).unwrap();
    let mut variant =
        scene.character_variants.remove(&owner).unwrap().remove(&rig_b).unwrap();
    variant.face.as_mut().unwrap().cel_assets.clear();
    scene.characters.insert(owner, variant);
    scene.nodes.remove(&root_a);
    scene.nodes.remove(&art_a);
    scene.nodes.remove(&mouth_a);
    scene.nodes.get_mut(&owner).unwrap().properties.remove(PROPERTY_CHARACTER_RIG);
    // Resolve the standalone control by its distinct manifest name so the
    // reference stays independent of the rig-qualified lookup under test.
    let standalone_cel = CelRef("solid75.png".into());
    reference.face.cels.insert(key, standalone_cel.clone());
    reference.face.overrides[0].cel = standalone_cel;
    let standalone = root.join("standalone.anim.json");
    anim_project::save_atomic(&reference, &standalone).unwrap();
    (switched, standalone)
}

fn decode_frames_rgba(path: &Path) -> Vec<u8> {
    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output()
        .unwrap();
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    decoded.stdout
}

fn frame_pixel_difference(a: &[u8], b: &[u8], frame: usize) -> (usize, u8) {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    const FRAME_BYTES: usize = WIDTH * HEIGHT * 4;
    let start = frame * FRAME_BYTES;
    let end = start + FRAME_BYTES;
    let a = &a[start..end];
    let b = &b[start..end];
    let (a_pixels, a_tail) = a.as_chunks::<4>();
    let (b_pixels, b_tail) = b.as_chunks::<4>();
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

/// Mean row of cyan (G>120,B>120,R<80) or magenta (R>120,B>120,G<80) pixels.
fn centroid(project: &Path, workdir: &Path, label: &str, cyan: bool) -> (f64, usize) {
    let destination = workdir.join(format!("{label}.mov"));
    let (ok, err) = run_export_raw(project, &destination, &[]);
    assert!(ok, "{label}: export failed: {err}");
    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-map", "0:v:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    let (rows, tail) = decoded.stdout.as_chunks::<4>();
    assert!(tail.is_empty());
    let (mut sum, mut count) = (0u64, 0usize);
    for (i, px) in rows.iter().enumerate() {
        let row = (i / 64) % 48;
        let hit = if cyan {
            px[1] > 120 && px[2] > 120 && px[0] < 80
        } else {
            px[0] > 120 && px[2] > 120 && px[1] < 80
        };
        if hit {
            sum += row as u64;
            count += 1;
        }
    }
    assert!(count > 0, "{label}: no {} pixels", if cyan { "cyan" } else { "magenta" });
    (sum as f64 / count as f64, count)
}

#[test]
fn solved_rig_transform_moves_bound_artwork_in_pixels() {
    let directory = tempfile::tempdir().unwrap();
    let (project, _art, _prop) = rigged_fixture(directory.path());

    // Phase A: target close to authored pose.
    set_target(directory.path(), 1.4, 0.2);
    let (a_art, _) = centroid(&project, directory.path(), "poseA-art", true);
    let (a_prop, _) = centroid(&project, directory.path(), "poseA-prop", false);

    // Phase B: ONLY the IK target changes.
    set_target(directory.path(), 0.4, 1.4);
    let (b_art, _) = centroid(&project, directory.path(), "poseB-art", true);
    let (b_prop, _) = centroid(&project, directory.path(), "poseB-prop", false);

    // The bound art marker must move with the solved joint.
    let art_delta = (b_art - a_art).abs();
    assert!(
        art_delta > 1.0,
        "bound art did not follow the solved rig: art A={a_art} B={b_art}"
    );
    // The unbound prop must stay put (authored transform unchanged).
    let prop_delta = (b_prop - a_prop).abs();
    assert!(prop_delta < 1.0, "unbound prop moved: A={a_prop} B={b_prop}");
}

#[test]
fn switched_rig_face_frame_matches_standalone_reference_pixels() {
    let directory = tempfile::tempdir().unwrap();
    let (switched, standalone) = two_rig_fixture(directory.path());
    let switched_output = directory.path().join("switched.mov");
    let standalone_output = directory.path().join("standalone.mov");
    let (switched_ok, switched_error) = run_export_raw(&switched, &switched_output, &[]);
    assert!(switched_ok, "switched export failed: {switched_error}");
    let (standalone_ok, standalone_error) =
        run_export_raw(&standalone, &standalone_output, &[]);
    assert!(standalone_ok, "standalone export failed: {standalone_error}");

    let switched_pixels = decode_frames_rgba(&switched_output);
    let standalone_pixels = decode_frames_rgba(&standalone_output);
    let expected_bytes = 2 * 64 * 48 * 4;
    assert_eq!(switched_pixels.len(), expected_bytes);
    assert_eq!(standalone_pixels.len(), expected_bytes);

    let before_switch = frame_pixel_difference(&switched_pixels, &standalone_pixels, 0);
    assert!(
        before_switch.0 > 0 && before_switch.1 > 0,
        "the pre-switch frame must differ from the standalone variant: {before_switch:?}"
    );
    let after_switch = frame_pixel_difference(&switched_pixels, &standalone_pixels, 1);
    assert_eq!(
        after_switch,
        (0, 0),
        "the switched frame must exactly match the standalone variant: {after_switch:?}"
    );
}
