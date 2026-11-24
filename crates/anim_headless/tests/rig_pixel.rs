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
