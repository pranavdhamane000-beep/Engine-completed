use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("json parent")).expect("create json directory");
    fs::write(path, serde_json::to_vec_pretty(value).expect("serialize json"))
        .expect("write json");
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read json")).expect("parse json")
}

fn write_pack(root: &Path) {
    let pack = root.join("pack");
    fs::create_dir_all(pack.join("reference")).expect("reference directory");
    fs::create_dir_all(pack.join("rigs/side_combat")).expect("rig directory");
    fs::create_dir_all(pack.join("masters")).expect("master directory");
    fs::create_dir_all(pack.join("assets")).expect("asset directory");

    let reference = [20, 40, 60, 255].repeat(8 * 8);
    fs::write(
        pack.join("reference/turnaround.png"),
        anim_test_support::png::png_rgba8_srgb(8, 8, &reference),
    )
    .expect("turnaround");
    fs::write(
        pack.join("reference/expression.png"),
        anim_test_support::png::png_rgba8_srgb(8, 8, &reference),
    )
    .expect("expression");

    let mut master = vec![0; 64 * 128 * 4];
    let mut asset = vec![0; 32 * 96 * 4];
    for y in 16..112 {
        for x in 16..48 {
            let master_index = ((y * 64 + x) * 4) as usize;
            master[master_index..master_index + 4].copy_from_slice(&[90, 120, 150, 255]);
        }
    }
    for pixel in asset.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[90, 120, 150, 255]);
    }
    fs::write(
        pack.join("masters/upper_torso.png"),
        anim_test_support::png::png_rgba8(64, 128, &master),
    )
    .expect("master");
    fs::write(
        pack.join("assets/upper_torso.png"),
        anim_test_support::png::png_rgba8_srgb(32, 96, &asset),
    )
    .expect("asset");

    write_json(
        &pack.join("pack.json"),
        &json!({
            "schema_version": 2,
            "character_id": "persistence_test_character",
            "default_rig": "side_combat",
            "rigs": [{"rig_id": "side_combat", "path": "rigs/side_combat", "view": "side", "facing": "+x"}],
            "mirror_policy": "mirror_ok",
            "alpha_mode": "straight",
            "reference": {"turnaround": "reference/turnaround.png", "expression": "reference/expression.png"},
        }),
    );
    write_json(
        &pack.join("rigs/side_combat/master_spec.json"),
        &json!({
            "schema_version": 2,
            "rig_id": "side_combat",
            "canvas": [64, 128],
            "root_origin_px": [32, 128],
            "ground_y_px": 120,
            "rotation_sign": -1,
            "reference_viewport": [128, 128],
            "reference_clip_scale": 0.5,
            "reference_ground_offset_px": 5,
            "reference_jump_lift_screen_px": 2,
            "parts": [{"name": "upper_torso", "parent": "character_root", "pivot_px": [32, 64], "length_px": 16, "z": 1, "swap_group": null, "neutral": true, "articulated": true, "persistent": false}],
            "joint_limits": {"upper_torso": {"min_deg": -30, "max_deg": 30}},
            "key_cels": [],
        }),
    );
    write_json(
        &pack.join("rigs/side_combat/trim_table.json"),
        &json!({
            "schema_version": 1,
            "rig_id": "side_combat",
            "canvas": [64, 128],
            "viewport": [128, 128],
            "view_height_world": 10,
            "units_per_pixel": 0.078125,
            "parts": [{
                "part": "upper_torso",
                "source": "masters/upper_torso.png",
                "asset": "assets/upper_torso.png",
                "canvas": [64, 128],
                "trim": [16, 16, 32, 96],
                "pivot": [32, 64],
                "opaque_pixels": 3072,
                "offset_px": [0, 0],
                "scale_units": [2.5, 7.5],
            }],
        }),
    );
}

fn add_second_rig(root: &Path) {
    let pack = root.join("pack");
    let source = pack.join("rigs/side_combat");
    let destination = pack.join("rigs/rear_3q");
    fs::create_dir_all(&destination).expect("second rig directory");
    for name in ["master_spec.json", "trim_table.json"] {
        fs::copy(source.join(name), destination.join(name)).expect("copy second rig file");
        let path = destination.join(name);
        let mut value = read_json(&path);
        value["rig_id"] = json!("rear_3q");
        write_json(&path, &value);
    }
    let manifest_path = pack.join("pack.json");
    let mut manifest = read_json(&manifest_path);
    manifest["rigs"].as_array_mut().expect("rigs").push(json!({
        "rig_id": "rear_3q",
        "path": "rigs/rear_3q",
        "view": "rear",
        "facing": "+x",
    }));
    write_json(&manifest_path, &manifest);
}

fn run_import(root: &Path, output: &Path, asset_root: &Path, overwrite: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_anim_headless"));
    command
        .current_dir(root)
        .arg("import-character-pack")
        .arg("--pack")
        .arg("pack")
        .arg("--output")
        .arg(output)
        .arg("--asset-root")
        .arg(asset_root)
        .arg("--fps")
        .arg("24/1");
    if overwrite {
        command.arg("--overwrite");
    }
    command.output().expect("run character-pack import")
}

fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).expect("import report json")
}

#[test]
fn import_persists_verified_assets_before_atomic_project_save() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let output = root.join("nested/project.anim.json");
    let asset_root = output.parent().expect("output parent").to_path_buf();
    let first = run_import(root, &output, &asset_root, false);
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    let first_report = report(&first);
    assert_eq!(first_report["status"], "pass");
    assert_eq!(first_report["assets"], 1);
    assert_eq!(first_report["objects"], 1);
    assert_eq!(first_report["atlas"]["pages"], 1);
    assert!(first_report["atlas"]["width"].as_u64().expect("atlas width") <= 4096);
    assert!(first_report["atlas"]["height"].as_u64().expect("atlas height") <= 4096);
    assert_eq!(first_report["overwritten"], false);
    assert!(output.exists());

    let document = anim_project::load_document(&output).expect("load imported project");
    assert_eq!(document.assets.records.len(), 1);
    assert_eq!(document.scenes.len(), 1);
    let store = anim_assets::AssetStore::new(&asset_root);
    let ids: Vec<_> = document.assets.records.keys().copied().collect();
    anim_assets::AssetResolver::new(&store, &document.assets)
        .verify_all(&ids)
        .expect("verify persisted assets");

    let original = fs::read(&output).expect("saved document");
    let refused = run_import(root, &output, &asset_root, false);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("already exists"));
    assert_eq!(fs::read(&output).expect("unchanged document"), original);

    let repeated = run_import(root, &output, &asset_root, true);
    assert!(repeated.status.success(), "{}", String::from_utf8_lossy(&repeated.stderr));
    assert_eq!(report(&repeated)["overwritten"], true);
    assert_eq!(fs::read(&output).expect("deterministic document"), original);
}

#[test]
fn omitting_rig_imports_every_rig_on_one_switchable_actor() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    add_second_rig(root);
    let output = root.join("project.anim.json");
    let result = run_import(root, &output, root, false);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let report = report(&result);
    assert_eq!(report["rigs"], json!(["side_combat", "rear_3q"]));
    assert_eq!(report["assets"], 2);
    assert_eq!(report["objects"], 1);

    let mut document =
        anim_project::load_document(&output).expect("load multi-rig project");
    let scene_id = *document.scenes.keys().next().expect("scene id");
    let scene = document.scenes.get(&scene_id).unwrap();
    assert_eq!(scene.characters.len(), 1);
    let owner = *scene.characters.keys().next().unwrap();
    assert_eq!(scene.character_variants[&owner].len(), 1);
    let default = &scene.characters[&owner];
    let variant = scene.character_variants[&owner].values().next().unwrap();
    let default_art = *default.bindings.keys().next().unwrap();
    let variant_art = *variant.bindings.keys().next().unwrap();
    let default_rig_id = default.rig_id;
    let variant_rig_id = variant.rig_id;
    let front = anim_scene::SceneEvaluator::evaluate_frame(&document, scene_id, 0).unwrap();
    assert!(front.nodes.iter().find(|node| node.id == default_art).unwrap().visible);
    assert!(!front.nodes.iter().find(|node| node.id == variant_art).unwrap().visible);
    let mut context = anim_sim::SimulationContext::build(document.clone(), scene_id, 0, 4)
        .expect("compile imported multi-rig actor");
    let initial = context.initial().expect("solve imported default rig");
    assert_eq!(initial.character.as_ref().unwrap()[0].rig_id, Some(default_rig_id));

    let selector = document
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .nodes
        .get_mut(&owner)
        .unwrap()
        .properties
        .get_mut(anim_project::property::PROPERTY_CHARACTER_RIG)
        .unwrap();
    selector.upsert_key(anim_project::PropertyKey {
        time: anim_core::Rational::new(1, 24).unwrap(),
        value: anim_project::PropertyValue::Text(variant_rig_id.to_string()),
        easing: anim_project::Easing::Step,
    });
    let rear = anim_scene::SceneEvaluator::evaluate_frame(&document, scene_id, 1).unwrap();
    assert!(!rear.nodes.iter().find(|node| node.id == default_art).unwrap().visible);
    assert!(rear.nodes.iter().find(|node| node.id == variant_art).unwrap().visible);
}

#[test]
fn repeated_imports_to_new_locations_are_byte_deterministic() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let first_output = root.join("first/project.anim.json");
    let second_output = root.join("second/project.anim.json");
    let first = run_import(
        root,
        &first_output,
        first_output.parent().expect("first parent"),
        false,
    );
    let second = run_import(
        root,
        &second_output,
        second_output.parent().expect("second parent"),
        false,
    );
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert!(second.status.success(), "{}", String::from_utf8_lossy(&second.stderr));
    assert_eq!(
        fs::read(&first_output).expect("first document"),
        fs::read(&second_output).expect("second document")
    );
    assert_eq!(report(&first)["project_id"], report(&second)["project_id"]);
    assert_eq!(report(&first)["scene_id"], report(&second)["scene_id"]);
    assert_eq!(report(&first)["document_hash"], report(&second)["document_hash"]);
}

#[test]
fn invalid_pack_does_not_create_assets_or_document() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let path = root.join("pack/pack.json");
    let mut value = read_json(&path);
    value["alpha_mode"] = json!("premultiplied");
    write_json(&path, &value);
    let output = root.join("project.anim.json");
    let asset_root = root.to_path_buf();
    let result = run_import(root, &output, &asset_root, false);
    assert!(!result.status.success());
    assert!(!output.exists());
    assert!(!asset_root.join("assets/objects").exists());
}

#[test]
fn missing_pack_asset_does_not_publish_a_document() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    fs::remove_file(root.join("pack/assets/upper_torso.png")).expect("remove asset");
    let output = root.join("project.anim.json");
    let asset_root = root.to_path_buf();
    let result = run_import(root, &output, &asset_root, false);
    assert!(!result.status.success());
    assert!(!output.exists());
    assert!(!asset_root.join("assets/objects").exists());
}

#[test]
fn asset_store_failure_does_not_publish_a_document() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let output = root.join("project.anim.json");
    let asset_root = root.to_path_buf();
    let blocker = root.join("assets");
    fs::write(&blocker, b"not a directory").expect("block store layout");
    let result = run_import(root, &output, &asset_root, false);
    assert!(!result.status.success());
    assert!(!output.exists());
    assert_eq!(fs::read(&blocker).expect("unchanged blocker"), b"not a directory");
}

#[test]
fn overwrite_refusal_happens_before_pack_validation_or_asset_writes() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let output = root.join("project.anim.json");
    fs::write(&output, b"original").expect("existing output");
    let path = root.join("pack/pack.json");
    let mut value = read_json(&path);
    value["alpha_mode"] = json!("premultiplied");
    write_json(&path, &value);
    let asset_root = root.to_path_buf();
    let result = run_import(root, &output, &asset_root, false);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("already exists"));
    assert_eq!(fs::read(&output).expect("unchanged output"), b"original");
    assert!(!asset_root.join("assets/objects").exists());
}

#[test]
fn asset_root_must_be_the_output_parent() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let output = root.join("project.anim.json");
    let asset_root = root.join("different-store");
    let result = run_import(root, &output, &asset_root, false);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("output document's parent"));
    assert!(!output.exists());
    assert!(!asset_root.exists());
}

#[test]
fn output_inside_the_asset_object_store_is_rejected() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let output = root.join("Assets/objects/project.anim.json");
    let asset_root = output.parent().expect("output parent").to_path_buf();
    let result = run_import(root, &output, &asset_root, false);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("must not be inside assets/objects"));
    assert!(!output.exists());
}

#[test]
fn output_cannot_overwrite_a_pack_input_even_with_overwrite() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let output = root.join("pack/assets/upper_torso.png");
    let asset_root = output.parent().expect("output parent").to_path_buf();
    let original = fs::read(&output).expect("input asset");
    let result = run_import(root, &output, &asset_root, true);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("overwrite a character-pack input"));
    assert_eq!(fs::read(&output).expect("unchanged input"), original);
}

#[test]
fn unselected_rig_inputs_are_protected_from_overwrite() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    add_second_rig(root);
    let output = root.join("pack/rigs/rear_3q/master_spec.json");
    let asset_root = output.parent().expect("output parent").to_path_buf();
    let original = fs::read(&output).expect("unselected rig input");
    let result = run_import(root, &output, &asset_root, true);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("overwrite a character-pack input"));
    assert_eq!(fs::read(&output).expect("unchanged unselected input"), original);
}

#[test]
fn unselected_rigs_are_validated_from_the_same_snapshot() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    add_second_rig(root);
    let path = root.join("pack/rigs/rear_3q/master_spec.json");
    let mut value = read_json(&path);
    value["schema_version"] = json!(99);
    write_json(&path, &value);
    let output = root.join("project.anim.json");
    let result = run_import(root, &output, root, false);
    assert!(!result.status.success());
    assert!(!output.exists());
    assert!(!root.join("assets/objects").exists());
}

#[test]
fn unknown_rig_is_rejected_without_output() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path();
    write_pack(root);
    let output = root.join("project.anim.json");
    let asset_root = root.to_path_buf();
    let result = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(root)
        .arg("import-character-pack")
        .arg("--pack")
        .arg("pack")
        .arg("--output")
        .arg(&output)
        .arg("--asset-root")
        .arg(&asset_root)
        .arg("--rig")
        .arg("missing")
        .output()
        .expect("run import");
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("absent from pack manifest"));
    assert!(!output.exists());
    assert!(!asset_root.join("assets/objects").exists());
}
