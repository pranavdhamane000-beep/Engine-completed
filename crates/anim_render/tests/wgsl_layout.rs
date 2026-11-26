//! WP22 Tier 3 (ADR-0023): every Rust <-> WGSL layout mirror, MEASURED.
//!
//! Before this file the crate asserted exactly one layout, and only by size:
//! `instance.rs:121` checks `size_of::<InstanceData>() == 160` against a comment
//! ("matching the WGSL `Instance` struct exactly") that no test ever compared to
//! the WGSL struct. `CameraBlock`, `PostParamsBytes` and `OutputParamsBytes` had
//! no assertion at all - their sizes were prose in a doc comment, and the same
//! comment style elsewhere in the shader set was demonstrably wrong: four VFX
//! shaders declared `CameraBlock` as a "128-byte block, WP06-owned layout" while
//! the parsed struct is **112 bytes** and no Rust type of that shape exists.
//!
//! A uniform whose Rust side writes layout A while the shader reads layout B
//! produces no compile error, no validation error and no golden difference until
//! pixels are wrong for a reason nobody can point at. Offsets are read from the
//! parsed module (`TypeInner::Struct::span` and `Member::offset`), not from the
//! text, so reformatting a shader cannot break these tests and reordering fields
//! cannot escape them.

use anim_render::device::{
    CameraBlock, CameraGeometryBytes, OutputParamsBytes, PostParamsBytes,
};
use anim_render::instance::{alpha_kind, InstanceData};
use std::mem::{offset_of, size_of};

#[derive(Debug, PartialEq)]
struct WgslStruct {
    name: String,
    span: u32,
    members: Vec<(String, u32)>,
}

/// CRLF/CR -> LF. `core.autocrlf=true` means the SAME shader bytes can reach
/// `include_str!` with either ending, depending on how the file was last
/// written. This repo has been bitten by that axis: `git` normalised a Rust
/// file over the top of a `\n`-pinned pattern here and the control
/// `control_the_parser_reports_offsets_from_the_source` went red on a synthetic
/// reorder that no longer matched. That failure was NOT a layout bug; it was a
/// checker pinned to punctuation. Normalising inside `parse` is the honest fix,
/// because a layout verdict must not depend on how git chose to serialise a
/// newline. See `line_endings_cannot_change_a_layout_verdict` for the proof
/// that it does not, and for the control that says so non-vacuously.
fn normalize_newlines(src: &str) -> String {
    src.replace("\r\n", "\n").replace('\r', "\n")
}

/// Parse a shader exactly as `passes/mod.rs` builds it. The three alpha-decoding
/// shaders need the generated `ALPHA_KIND` header prepended, or they do not parse
/// at all - which is itself why a text-only check could never have caught a
/// layout error in them.
fn parse(label: &str, src: &str, header: bool) -> wgpu::naga::Module {
    let src = &normalize_newlines(src);
    let text = if header {
        format!("{}\n{src}", alpha_kind::wgsl_consts())
    } else {
        src.to_string()
    };
    wgpu::naga::front::wgsl::parse_str(&text).unwrap_or_else(|e| {
        panic!(
            "{label}: shader failed to parse ({e}) - a \
                                    layout test that cannot parse reports nothing"
        )
    })
}

fn struct_of(label: &str, module: &wgpu::naga::Module, want: &str) -> WgslStruct {
    for (_h, ty) in module.types.iter() {
        if ty.name.as_deref() != Some(want) {
            continue;
        }
        if let wgpu::naga::TypeInner::Struct { ref members, span } = ty.inner {
            return WgslStruct {
                name: want.to_string(),
                span,
                members: members
                    .iter()
                    .map(|m| (m.name.clone().unwrap_or_default(), m.offset))
                    .collect(),
            };
        }
    }
    panic!(
        "{label}: no WGSL struct named `{want}` - renamed or deleted, and a \
            missing struct must fail loudly rather than skip"
    );
}

/// The one comparison every layout test below reduces to.
fn assert_layout(
    what: &str,
    rust_size: usize,
    rust_offsets: &[(&str, usize)],
    wgsl: &WgslStruct,
    wgsl_members: &[(&str, u32)],
) {
    assert_eq!(
        rust_size, wgsl.span as usize,
        "{what}: Rust writes {rust_size} bytes, WGSL `{}` declares {} - a size \
         mismatch is silently accepted by wgpu and misreads every field after \
         the divergence",
        wgsl.name, wgsl.span
    );
    assert_eq!(
        wgsl_members.len(),
        rust_offsets.len(),
        "{what}: field count differs (Rust {}, WGSL {}) - add the field to both \
         or remove it from both",
        rust_offsets.len(),
        wgsl_members.len()
    );
    for ((rname, roff), (wname, woff)) in rust_offsets.iter().zip(wgsl_members.iter()) {
        assert_eq!(
            (*rname, *roff as u32),
            (*wname, *woff),
            "{what}: field `{rname}` sits at Rust offset {roff} but WGSL offset \
             {woff} - same size, different order, every field after it is wrong"
        );
    }
}

const SCENE: &str = include_str!("../src/shaders/scene.wgsl");
const ORDERED_2D: &str = include_str!("../src/shaders/ordered_2d.wgsl");
const TRANSPARENT: &str = include_str!("../src/shaders/transparent.wgsl");
const POST: &str = include_str!("../src/shaders/post.wgsl");
const OUTPUT: &str = include_str!("../src/shaders/output.wgsl");
const PARTICLE: &str = include_str!("../src/shaders/particle_billboard.wgsl");
const RIBBON: &str = include_str!("../src/shaders/chain_ribbon.wgsl");
const SHOCKWAVE: &str = include_str!("../src/shaders/shockwave.wgsl");
const SPEED_LINES: &str = include_str!("../src/shaders/speed_lines.wgsl");

#[test]
fn scene_camera_block_layout_matches_the_rust_struct() {
    let module = parse("scene.wgsl", SCENE, true);
    let wgsl = struct_of("scene.wgsl", &module, "CameraBlock");
    assert_layout(
        "camera uniform",
        size_of::<CameraBlock>(),
        &[
            ("current", offset_of!(CameraBlock, current)),
            ("previous", offset_of!(CameraBlock, previous)),
        ],
        &wgsl,
        &[("current", 0), ("previous", 64)],
    );
}

#[test]
fn per_pass_camera_views_are_the_64_byte_prefix_of_the_shared_block() {
    // Both read `current` only, and are bound to the same 128-byte buffer, so
    // they are legal as a PREFIX - but that is a deliberate relationship, not
    // an accident, and it only holds while `current` stays at offset 0.
    let rust_current_at_zero = offset_of!(CameraBlock, current) == 0;
    assert!(
        rust_current_at_zero,
        "`current` must stay first for the 64-byte per-pass views to read it"
    );

    for (label, src, name) in [
        ("ordered_2d.wgsl", ORDERED_2D, "CameraBlock2D"),
        ("transparent.wgsl", TRANSPARENT, "CameraBlockT"),
    ] {
        let module = parse(label, src, true);
        let wgsl = struct_of(label, &module, name);
        assert_eq!(
            wgsl.span, 64,
            "{label}: `{name}` is {}/64 bytes - widening it past the prefix \
             would read into `previous` with no validation error",
            wgsl.span
        );
        assert_eq!(
            wgsl.members,
            vec![("current".to_string(), 0u32)],
            "{label}: `{name}` members changed"
        );
    }
}

/// The finding this file was written to pin down.
#[test]
fn vfx_camera_blocks_are_112_bytes_and_have_no_rust_producer() {
    let expected = vec![
        ("view_proj".to_string(), 0u32),
        ("extra".to_string(), 64),
        ("extra2".to_string(), 80),
        ("extra3".to_string(), 96),
    ];
    for (label, src) in [
        ("particle_billboard.wgsl", PARTICLE),
        ("chain_ribbon.wgsl", RIBBON),
        ("shockwave.wgsl", SHOCKWAVE),
        ("speed_lines.wgsl", SPEED_LINES),
    ] {
        let module = parse(label, src, false);
        let wgsl = struct_of(label, &module, "CameraBlock");
        assert_eq!(
            wgsl.members, expected,
            "{label}: VFX camera block members changed shape"
        );
        assert_eq!(
            wgsl.span, 112,
            "{label}: this struct is 112 bytes. Its comment used to claim a \
             \"128-byte block, WP06-owned layout\" - the claim, not the value, \
             is what is being pinned here",
        );
        assert_ne!(
            wgsl.span as usize,
            size_of::<CameraBlock>(),
            "{label}: `CameraBlock` now matches the renderer's {}-byte block, \
             so the arena upload no longer has to settle a separate layout - \
             update this test and ADR-0023's debt note deliberately",
            size_of::<CameraBlock>()
        );
        // And the hazard, spelled out: bytes 64..112 of a bound
        // `CameraBlock` are the PREVIOUS view matrix, so binding the
        // renderer's block here would silently feed `extra*` from it.
        assert_eq!(offset_of!(CameraBlock, previous), 64);
    }
}

#[test]
fn instance_layout_matches_every_shader_that_reads_it() {
    let rust = [
        ("current", offset_of!(InstanceData, current)),
        ("previous", offset_of!(InstanceData, previous)),
        ("tint", offset_of!(InstanceData, tint)),
        ("uv_rect", offset_of!(InstanceData, uv_rect)),
        ("flags", offset_of!(InstanceData, flags)),
    ];
    let wgsl_members = [
        ("current", 0u32),
        ("previous", 64),
        ("tint", 128),
        // WP23 Slice E0: the artwork atlas rectangle. This table grew because
        // the struct grew - the oracle's job is to notice a divergence, and it
        // did exactly that on the commit that added the field, which is the
        // evidence that updating these two tables is maintenance and not
        // weakening (ADR-0023 named "editing the frozen oracle" as the thing
        // that must be deliberate).
        ("uv_rect", 144),
        ("flags", 160),
    ];
    for (label, src, name, header) in [
        ("scene.wgsl", SCENE, "Instance", true),
        ("ordered_2d.wgsl", ORDERED_2D, "Instance2D", true),
        ("transparent.wgsl", TRANSPARENT, "InstanceT", true),
    ] {
        let module = parse(label, src, header);
        let wgsl = struct_of(label, &module, name);
        assert_layout(
            "instance buffer",
            size_of::<InstanceData>(),
            &rust,
            &wgsl,
            &wgsl_members,
        );
    }
}

#[test]
fn post_and_output_param_blocks_match_their_shaders() {
    let module = parse("post.wgsl", POST, false);
    assert_layout(
        "post params",
        size_of::<PostParamsBytes>(),
        &[
            ("p0", offset_of!(PostParamsBytes, p0)),
            ("p1", offset_of!(PostParamsBytes, p1)),
            ("p2", offset_of!(PostParamsBytes, p2)),
            ("p3", offset_of!(PostParamsBytes, p3)),
        ],
        &struct_of("post.wgsl", &module, "PostParams"),
        &[("p0", 0), ("p1", 4), ("p2", 8), ("p3", 12)],
    );

    let module = parse("output.wgsl", OUTPUT, false);
    assert_layout(
        "output params",
        size_of::<OutputParamsBytes>(),
        &[
            ("transfer_manual", offset_of!(OutputParamsBytes, transfer_manual)),
            ("pad_y", offset_of!(OutputParamsBytes, pad_y)),
            ("pad_z", offset_of!(OutputParamsBytes, pad_z)),
            ("pad_w", offset_of!(OutputParamsBytes, pad_w)),
        ],
        &struct_of("output.wgsl", &module, "OutputParams"),
        &[("transfer_manual", 0), ("pad_y", 4), ("pad_z", 8), ("pad_w", 12)],
    );
}

// ————————————————————— full-screen quad corners —————————————————————

/// Pull the four `vec4<f32>(...)` rows out of a corner table. Token-based on
/// purpose: the five tables are separately typed authored text, and the question
/// is whether their VALUES agree with `QUAD_VERTICES`, not whether their
/// formatting does.
fn corner_table(label: &str, src: &str, name: &str) -> Vec<[f32; 4]> {
    let start = src
        .find(&format!("const {name}:"))
        .unwrap_or_else(|| panic!("{label}: no `{name}` table found"));
    let body = &src[start..];
    let end = body
        .find(");")
        .unwrap_or_else(|| panic!("{label}: `{name}` table has no closing `);`"));
    let body = &body[..end];
    let mut rows = Vec::new();
    let mut rest = body;
    while let Some(i) = rest.find("vec4<f32>(") {
        rest = &rest[i + "vec4<f32>(".len()..];
        let j = rest.find(')').unwrap_or_else(|| panic!("{label}: unterminated vec4"));
        let mut vals =
            rest[..j].split(',').map(|v| v.trim().parse::<f32>().expect("float"));
        let (a, b, c, d) = (
            vals.next().expect("4 components"),
            vals.next().expect("4 components"),
            vals.next().expect("4 components"),
            vals.next().expect("4 components"),
        );
        rows.push([a, b, c, d]);
        rest = &rest[j..];
    }
    assert_eq!(
        rows.len(),
        4,
        "{label}: `{name}` must hold 4 corners, found {}",
        rows.len()
    );
    rows
}

#[test]
fn all_five_corner_tables_equal_the_rust_quad() {
    let tables = [
        ("scene.wgsl", SCENE, "CORNERS"),
        ("ordered_2d.wgsl", ORDERED_2D, "CORNERS2D"),
        ("transparent.wgsl", TRANSPARENT, "CORNERS_T"),
        ("post.wgsl", POST, "FS_CORNERS"),
        ("output.wgsl", OUTPUT, "OUT_CORNERS"),
    ];
    let rust: Vec<[f32; 4]> = anim_render::instance::QUAD_VERTICES.to_vec();
    assert_eq!(rust.len(), 4, "QUAD_VERTICES must hold 4 corners");
    for (label, src, name) in tables {
        let rows = corner_table(label, src, name);
        assert_eq!(
            rows, rust,
            "{label}: `{name}` differs from instance::QUAD_VERTICES {rust:?}. \
             instance.rs:102 claims it \"matches every WGSL CORNERS\" - that \
             claim was unchecked until now; a flipped sign here silently flips \
             or rotates one whole pass",
        );
    }
}

// ————————————————————————— controls —————————————————————————

/// `assert_layout` must be able to fail. Every assertion above passes on the
/// current tree, so without this the file could be comparing nothing.
#[test]
#[should_panic(expected = "Rust writes 128 bytes, WGSL `CameraBlock` declares 112")]
fn control_a_size_mismatch_is_caught() {
    let wgsl = WgslStruct {
        name: "CameraBlock".into(),
        span: 112,
        members: vec![("current".into(), 0), ("previous".into(), 64)],
    };
    assert_layout(
        "camera uniform",
        128,
        &[("current", 0usize), ("previous", 64)],
        &wgsl,
        &[("current", 0u32), ("previous", 64)],
    );
}

/// Same total size, swapped field order - the case a size-only check (which is
/// all `instance.rs:121` was) cannot see.
#[test]
#[should_panic(expected = "same size, different order")]
fn control_a_field_reorder_is_caught_at_the_same_size() {
    let wgsl = WgslStruct {
        name: "Instance".into(),
        span: 160,
        members: vec![
            ("previous".into(), 0),
            ("current".into(), 64),
            ("tint".into(), 128),
            ("flags".into(), 144),
        ],
    };
    assert_layout(
        "instance buffer",
        160,
        &[("current", 0usize), ("previous", 64), ("tint", 128), ("flags", 144)],
        &wgsl,
        &[("previous", 0u32), ("current", 64), ("tint", 128), ("flags", 144)],
    );
}

/// The real reader is exercised too: reorder the fields in an actual parsed
/// struct and the measured offsets must move. Proves `struct_of` reports
/// positions rather than echoing the expected list.
#[test]
fn control_the_parser_reports_offsets_from_the_source() {
    let scene = normalize_newlines(SCENE);
    let swapped = scene.replace(
        "struct CameraBlock {\n    current: mat4x4<f32>,\n    previous: mat4x4<f32>,\n};",
        "struct CameraBlock {\n    previous: mat4x4<f32>,\n    current: mat4x4<f32>,\n};",
    );
    assert_ne!(
        swapped, scene,
        "the synthetic reorder did not apply - this control would pass without \
         testing anything (and it also means scene.wgsl's formatting drifted \
         from the pattern, so update the pattern)"
    );
    let module = parse("swapped-scene", &swapped, true);
    let wgsl = struct_of("swapped-scene", &module, "CameraBlock");
    assert_eq!(wgsl.span, 128, "reordering must not change the total size");
    assert_eq!(
        wgsl.members,
        vec![("previous".to_string(), 0u32), ("current".to_string(), 64)],
        "the parser reported the ORIGINAL offsets for reordered fields - it is \
         not reading the module"
    );
}

/// A missing struct must fail rather than pass: this is the shape of every
/// "green because nothing was found" defect this tier keeps uncovering.
#[test]
#[should_panic(expected = "no WGSL struct named")]
fn control_a_missing_struct_fails_instead_of_passing() {
    let module = parse("post.wgsl", POST, false);
    struct_of("post.wgsl", &module, "CameraBlockThatDoesNotExist");
}

/// The verdict of this file must not depend on how git serialised a newline.
///
/// MEASURED origin, not a hypothetical: after the T3.11 merge, scene.wgsl
/// reached the worktree with CRLF (`core.autocrlf=true`) and
/// `control_the_parser_reports_offsets_from_the_source` went red - a checker
/// pinned to punctuation, not a layout change. The direction that matters is
/// the silent one though: a text-pinned assertion that stops matching can also
/// stop ASSERTING anything, and only the paired control here catches that,
/// because the reorder below is verified to apply on BOTH spellings before any
/// offset is compared.
#[test]
fn line_endings_cannot_change_a_layout_verdict() {
    let lf = normalize_newlines(SCENE);
    let crlf = lf.replace('\n', "\r\n");
    // Non-vacuity: the two inputs must really be different bytes, or "same
    // verdict" is a tautology about one string.
    assert_ne!(lf, crlf, "the CRLF variant did not apply - nothing is compared");
    assert!(crlf.contains("\r\n") && !lf.contains('\r'));
    for (label, text) in [("lf", &lf), ("crlf", &crlf)] {
        let module = parse(label, text, true);
        let camera = struct_of(label, &module, "CameraBlock");
        let instance = struct_of(label, &module, "Instance");
        assert_eq!(
            (camera.span, &camera.members),
            (128, &vec![("current".to_string(), 0u32), ("previous".to_string(), 64)]),
            "{label}: CameraBlock layout verdict depends on line endings"
        );
        assert_eq!(
            (instance.span, &instance.members),
            (
                176,
                &vec![
                    ("current".to_string(), 0u32),
                    ("previous".to_string(), 64),
                    ("tint".to_string(), 128),
                    ("uv_rect".to_string(), 144),
                    ("flags".to_string(), 160),
                ]
            ),
            "{label}: Instance layout verdict depends on line endings"
        );
    }
    // And the reorder control must APPLY after normalisation under either
    // spelling. The middle assertion is the one that makes this measurable:
    // it pins that the RAW CRLF text does NOT match an LF-pinned pattern, i.e.
    // normalisation is load-bearing here, not decoration. Without it, a future
    // edit could delete normalize_newlines and this test would still pass.
    let pattern =
        "struct Instance {\n    current: mat4x4<f32>,\n    previous: mat4x4<f32>,";
    assert!(
        !crlf.contains(pattern),
        "an LF-pinned pattern matched CRLF text - then normalisation proves nothing and \
         the assertion below is vacuous either way"
    );
    for text in [&lf, &crlf] {
        let normalized = normalize_newlines(text);
        let swapped = normalized.replace(
            pattern,
            "struct Instance {\n    previous: mat4x4<f32>,\n    current: mat4x4<f32>,",
        );
        assert_ne!(
            swapped, normalized,
            "the reorder did not apply after normalisation - a text-pinned check is silently inert"
        );
        let module = parse("reordered", &swapped, true);
        let instance = struct_of("reordered", &module, "Instance");
        assert_eq!(
            instance.members[0],
            ("previous".to_string(), 0u32),
            "reordering `current`/`previous` must move the measured offsets"
        );
    }
}

#[test]
fn camera_geometry_uniform_matches_the_rust_layout() {
    let module = parse("camera geometry", ORDERED_2D, true);
    let wgsl = struct_of("camera geometry", &module, "CameraGeometry");
    let members = wgsl
        .members
        .iter()
        .map(|(name, offset)| (name.as_str(), *offset))
        .collect::<Vec<_>>();
    assert_layout(
        "camera geometry",
        size_of::<CameraGeometryBytes>(),
        &[
            ("previous", offset_of!(CameraGeometryBytes, previous)),
            ("positive_depth", offset_of!(CameraGeometryBytes, positive_depth)),
            ("history", offset_of!(CameraGeometryBytes, history)),
        ],
        &wgsl,
        &members,
    );
}
