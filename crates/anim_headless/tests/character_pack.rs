use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("json parent")).expect("create json directory");
    fs::write(path, serde_json::to_vec_pretty(value).expect("serialize json"))
        .expect("write json");
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read json")).expect("parse json")
}

fn write_minimal_pack(root: &Path) {
    fs::create_dir_all(root.join("reference")).expect("reference directory");
    fs::create_dir_all(root.join("rigs/side_combat")).expect("rig directory");
    fs::create_dir_all(root.join("masters")).expect("master directory");
    fs::create_dir_all(root.join("assets")).expect("asset directory");

    let reference = [30, 60, 90, 255].repeat(8 * 8);
    fs::write(
        root.join("reference/turnaround.png"),
        anim_test_support::png::png_rgba8_srgb(8, 8, &reference),
    )
    .expect("turnaround");
    fs::write(
        root.join("reference/expression.png"),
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
    for y in 0..96 {
        for x in 0..32 {
            let asset_index = ((y * 32 + x) * 4) as usize;
            asset[asset_index..asset_index + 4].copy_from_slice(&[90, 120, 150, 255]);
        }
    }
    fs::write(
        root.join("masters/upper_torso.png"),
        anim_test_support::png::png_rgba8(64, 128, &master),
    )
    .expect("master");
    fs::write(
        root.join("assets/upper_torso.png"),
        anim_test_support::png::png_rgba8_srgb(32, 96, &asset),
    )
    .expect("asset");

    write_json(
        &root.join("pack.json"),
        &json!({
            "schema_version": 2,
            "character_id": "cli_test_character",
            "default_rig": "side_combat",
            "rigs": [{"rig_id": "side_combat", "path": "rigs/side_combat", "view": "side", "facing": "+x"}],
            "mirror_policy": "mirror_ok",
            "alpha_mode": "straight",
            "reference": {"turnaround": "reference/turnaround.png", "expression": "reference/expression.png"},
        }),
    );
    write_json(
        &root.join("rigs/side_combat/master_spec.json"),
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
        &root.join("rigs/side_combat/trim_table.json"),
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

fn run_validator(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(root)
        .arg("validate-character-pack")
        .args(args)
        .output()
        .expect("run validator")
}

#[test]
fn full_pack_cli_reports_a_deterministic_pass() {
    let directory = tempfile::tempdir().expect("tempdir");
    write_minimal_pack(directory.path());
    let first = run_validator(directory.path(), &["--pack", "."]);
    let second = run_validator(directory.path(), &["--pack", "."]);
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert!(second.status.success(), "{}", String::from_utf8_lossy(&second.stderr));
    assert_eq!(first.stdout, second.stdout, "validator report is not deterministic");
    let report: Value = serde_json::from_slice(&first.stdout).expect("report json");
    assert_eq!(report["status"], "pass");
    assert_eq!(report["mode"], "pack");
    assert_eq!(report["certification"], "full_pack");
    assert_eq!(report["image_count"], 1);
    assert_eq!(report["atlas"]["images"], 1);
    assert_eq!(report["atlas"]["pages"], 1);
}

#[test]
fn semantic_failure_prints_json_and_exits_one() {
    let directory = tempfile::tempdir().expect("tempdir");
    write_minimal_pack(directory.path());
    let path = directory.path().join("pack.json");
    let mut value = read_json(&path);
    value["alpha_mode"] = json!("premultiplied");
    write_json(&path, &value);
    let output = run_validator(directory.path(), &["--pack", "."]);
    assert!(!output.status.success());
    let report: Value =
        serde_json::from_slice(&output.stdout).expect("failure report json");
    assert_eq!(report["status"], "fail");
    assert!(report["errors"]
        .as_array()
        .expect("errors array")
        .iter()
        .any(|error| error.as_str().is_some_and(|text| text.contains("alpha_mode"))));
    assert!(String::from_utf8_lossy(&output.stderr).contains("validation failed"));
}

#[test]
fn unknown_schema_field_exits_one() {
    let directory = tempfile::tempdir().expect("tempdir");
    write_minimal_pack(directory.path());
    let path = directory.path().join("pack.json");
    let mut value = read_json(&path);
    value["unexpected"] = json!(true);
    write_json(&path, &value);
    let output = run_validator(directory.path(), &["--pack", "."]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("parse") && stderr.contains("pack.json"),
        "unexpected stderr: {stderr}"
    );
}

#[test]
fn itachi_legacy_trim_table_passes_real_alpha_crop_and_atlas_checks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = run_validator(
        &root,
        &[
            "--trim-table",
            "benchmarks/scenes/level3_walk_jump_landing/trim_table.json",
            "--root",
            ".",
        ],
    );
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report: Value = serde_json::from_slice(&output.stdout).expect("report json");
    assert_eq!(report["status"], "pass");
    assert_eq!(report["mode"], "legacy_trim_table");
    assert_eq!(report["certification"], "asset_integrity_only");
    assert_eq!(report["image_count"], 26);
    assert_eq!(report["atlas"]["images"], 26);
    assert_eq!(report["atlas"]["pages"], 1);
    assert!(report["atlas"]["width"].as_u64().expect("atlas width") <= 4096);
    assert!(report["atlas"]["height"].as_u64().expect("atlas height") <= 4096);
    for check in ["alpha_hygiene", "source_crop", "trim_registration", "atlas"] {
        assert_eq!(report["checks"][check]["status"], "pass", "{check} failed");
    }
    assert_eq!(report["checks"]["framing"]["status"], "skip");
}

#[test]
fn validator_rejects_ambiguous_input_modes() {
    let directory = tempfile::tempdir().expect("tempdir");
    let output = run_validator(directory.path(), &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("provide exactly one"));
}

#[test]
fn legacy_mode_requires_a_root() {
    let directory = tempfile::tempdir().expect("tempdir");
    let table = directory.path().join("trim_table.json");
    fs::write(&table, b"{}").expect("write table");
    let output = run_validator(
        directory.path(),
        &["--trim-table", table.to_str().expect("table path")],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("provide exactly one"));
}
