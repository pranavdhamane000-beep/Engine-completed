//! WP22 Tier 3 (ADR-0023): the GPU-consumed layout text is GENERATED from
//! the Rust types, proven on the REAL composed source.
//!
//! Division of labor with the frozen oracle:
//!   * `tests/wgsl_layout.rs` parses the shader FILES (raw text + the
//!     ALPHA_KIND header for the three alpha-decoding shaders) and pins
//!     every mirrored block against `size_of!`/`offset_of!` — which is why
//!     the files must KEEP their hand-typed blocks.
//!   * THIS file calls `device::wgsl_source::composed_shader_source` — the
//!     exact text `passes::Pipelines::build` hands to wgpu — and pins the
//!     SAME spans/offsets there. The mirrors can drift into neither: the
//!     files' copies are checked by the oracle, and the GPU only ever sees
//!     what this file verifies.

use anim_render::device::wgsl_source::{
    compose, composed_shader_source, GeneratedBlock, MainShader,
};
use anim_render::device::{
    CameraBlock, CameraGeometryBytes, OutputParamsBytes, PostParamsBytes,
};
use anim_render::instance::wgsl_gen::{corner_table_text, emit_struct, WgslMember, WgslTy};
use anim_render::instance::{InstanceData, QUAD_VERTICES};
use std::mem::{offset_of, size_of};

#[derive(Debug, PartialEq)]
struct WgslStruct {
    name: String,
    span: u32,
    members: Vec<(String, u32)>,
}

/// Parse a COMPOSED shader source. This is not a mirror of module
/// creation - it IS the text module creation passes to wgpu
/// (`composed_shader_source`); if it does not parse, the renderer itself
/// cannot build.
fn parse(label: &str, src: &str) -> wgpu::naga::Module {
    wgpu::naga::front::wgsl::parse_str(src).unwrap_or_else(|e| {
        panic!(
            "{label}: COMPOSED shader failed to parse ({e}) - the renderer \
             would fail the same way; a layout test that cannot parse reports \
             nothing"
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
        "{label}: no WGSL struct named `{want}` in the COMPOSED source - the \
            generator dropped or renamed a definition, and a missing struct \
            must fail loudly rather than skip"
    );
}

/// The one comparison every layout assertion below reduces to.
fn assert_layout(
    what: &str,
    rust_size: usize,
    rust_offsets: &[(&str, usize)],
    wgsl: &WgslStruct,
    wgsl_members: &[(&str, u32)],
) {
    assert_eq!(
        rust_size, wgsl.span as usize,
        "{what}: Rust writes {rust_size} bytes, the COMPOSED WGSL `{}` declares \
         {} - the generator produced a block the Rust struct does not fill",
        wgsl.name, wgsl.span
    );
    assert_eq!(
        wgsl_members.len(),
        rust_offsets.len(),
        "{what}: field count differs (Rust {}, WGSL {}) - the generator dropped \
         or invented a member",
        rust_offsets.len(),
        wgsl_members.len()
    );
    for ((rname, roff), (wname, woff)) in rust_offsets.iter().zip(wgsl_members.iter()) {
        assert_eq!(
            (*rname, *roff as u32),
            (*wname, *woff),
            "{what}: field `{rname}` sits at Rust offset {roff} but the COMPOSED \
             WGSL offset is {woff} - the generator emitted a different order \
             than the Rust struct's measured layout"
        );
    }
}

/// Pull the four `vec4<f32>(...)` rows out of a generated corner table in
/// the composed source (same token contract as the oracle's scanner).
fn corner_values(label: &str, src: &str, name: &str) -> Vec<[f32; 4]> {
    let start = src.find(&format!("const {name}:")).unwrap_or_else(|| {
        panic!("{label}: no generated `{name}` table in the composed source")
    });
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
        let row = [
            vals.next().expect("4 components"),
            vals.next().expect("4 components"),
            vals.next().expect("4 components"),
            vals.next().expect("4 components"),
        ];
        rows.push(row);
        rest = &rest[j..];
    }
    assert_eq!(rows.len(), 4, "{label}: `{name}` must hold 4 corners");
    rows
}

/// Every block header the composer must have substituted, counted. The
/// ALPHA_KIND header contributes one on the three alpha-decoding shaders;
/// each substituted layout block contributes one.
fn generated_marker_count(shader: MainShader) -> usize {
    match shader {
        MainShader::Scene | MainShader::Transparent => 4,
        MainShader::Ordered2D => 5,
        MainShader::Face | MainShader::Post | MainShader::Output => 2,
    }
}

#[test]
fn every_composed_shader_substitutes_every_generated_block() {
    for shader in [
        MainShader::Scene,
        MainShader::Ordered2D,
        MainShader::Transparent,
        MainShader::Face,
        MainShader::Post,
        MainShader::Output,
    ] {
        let text = composed_shader_source(shader);
        let found = text.matches("GENERATED by anim_render::").count();
        assert_eq!(
            found,
            generated_marker_count(shader),
            "{shader:?}: {} GENERATED markers in the composed source, expected \
             {} - substitution ran the wrong number of times (a missing marker \
             means a hand-typed mirror reached the GPU; an extra one means a \
             block was substituted twice)",
            found,
            generated_marker_count(shader)
        );
    }
}

#[test]
fn composed_scene_layouts_match_the_rust_structs() {
    let text = composed_shader_source(MainShader::Scene);
    let module = parse("scene (composed)", &text);

    assert_layout(
        "camera uniform",
        size_of::<CameraBlock>(),
        &[
            ("current", offset_of!(CameraBlock, current)),
            ("previous", offset_of!(CameraBlock, previous)),
        ],
        &struct_of("scene (composed)", &module, "CameraBlock"),
        &[("current", 0), ("previous", 64)],
    );
    assert_layout(
        "instance buffer",
        size_of::<InstanceData>(),
        &[
            ("current", offset_of!(InstanceData, current)),
            ("previous", offset_of!(InstanceData, previous)),
            ("tint", offset_of!(InstanceData, tint)),
            // WP23 Slice E0: the atlas rectangle. This table lives HERE as well as in
            // tests/wgsl_layout.rs, which duplicates the very truth this file exists to
            // single-source - recorded as ADR-0027 residual 6 rather than left implicit.
            ("uv_rect", offset_of!(InstanceData, uv_rect)),
            ("flags", offset_of!(InstanceData, flags)),
        ],
        &struct_of("scene (composed)", &module, "Instance"),
        &[
            ("current", 0),
            ("previous", 64),
            ("tint", 128),
            ("uv_rect", 144),
            ("flags", 160),
        ],
    );

    // Exactly one definition of each block survives substitution.
    assert_eq!(text.matches("struct CameraBlock {").count(), 1);
    assert_eq!(text.matches("struct Instance {").count(), 1);
    assert_eq!(text.matches("const CORNERS:").count(), 1);

    assert_eq!(corner_values("scene (composed)", &text, "CORNERS"), QUAD_VERTICES.to_vec());
}

#[test]
fn composed_prefix_views_and_their_shaders_match_the_rust_structs() {
    for (shader, camera_name, instance_name, corners_name) in [
        (MainShader::Ordered2D, "CameraBlock2D", "Instance2D", "CORNERS2D"),
        (MainShader::Transparent, "CameraBlockT", "InstanceT", "CORNERS_T"),
    ] {
        let text = composed_shader_source(shader);
        let module = parse("prefix-view shader (composed)", &text);

        // 64-byte PREFIX view of CameraBlock: `current` only, at offset 0.
        let camera = struct_of("prefix-view shader (composed)", &module, camera_name);
        assert_eq!(
            camera.span, 64,
            "{camera_name}: the composed view is {}/64 bytes - the prefix \
             relationship with the bound 128-byte buffer would break",
            camera.span
        );
        assert_eq!(
            camera.members,
            vec![("current".to_string(), 0u32)],
            "{camera_name}: prefix view members changed"
        );

        assert_layout(
            "instance buffer",
            size_of::<InstanceData>(),
            &[
                ("current", offset_of!(InstanceData, current)),
                ("previous", offset_of!(InstanceData, previous)),
                ("tint", offset_of!(InstanceData, tint)),
                // WP23 Slice E0: the atlas rectangle. This table lives HERE as well as in
                // tests/wgsl_layout.rs, which duplicates the very truth this file exists to
                // single-source - recorded as ADR-0027 residual 6 rather than left implicit.
                ("uv_rect", offset_of!(InstanceData, uv_rect)),
                ("flags", offset_of!(InstanceData, flags)),
            ],
            &struct_of("prefix-view shader (composed)", &module, instance_name),
            &[
                ("current", 0),
                ("previous", 64),
                ("tint", 128),
                ("uv_rect", 144),
                ("flags", 160),
            ],
        );

        assert_eq!(
            corner_values("prefix-view shader (composed)", &text, corners_name),
            QUAD_VERTICES.to_vec()
        );
    }
}

#[test]
fn composed_post_and_output_param_layouts_match_the_rust_structs() {
    let text = composed_shader_source(MainShader::Post);
    let module = parse("post (composed)", &text);
    assert_layout(
        "post params",
        size_of::<PostParamsBytes>(),
        &[
            ("p0", offset_of!(PostParamsBytes, p0)),
            ("p1", offset_of!(PostParamsBytes, p1)),
            ("p2", offset_of!(PostParamsBytes, p2)),
            ("p3", offset_of!(PostParamsBytes, p3)),
        ],
        &struct_of("post (composed)", &module, "PostParams"),
        &[("p0", 0), ("p1", 4), ("p2", 8), ("p3", 12)],
    );
    assert_eq!(
        corner_values("post (composed)", &text, "FS_CORNERS"),
        QUAD_VERTICES.to_vec()
    );

    let text = composed_shader_source(MainShader::Output);
    let module = parse("output (composed)", &text);
    assert_layout(
        "output params",
        size_of::<OutputParamsBytes>(),
        &[
            ("transfer_manual", offset_of!(OutputParamsBytes, transfer_manual)),
            ("pad_y", offset_of!(OutputParamsBytes, pad_y)),
            ("pad_z", offset_of!(OutputParamsBytes, pad_z)),
            ("pad_w", offset_of!(OutputParamsBytes, pad_w)),
        ],
        &struct_of("output (composed)", &module, "OutputParams"),
        &[("transfer_manual", 0), ("pad_y", 4), ("pad_z", 8), ("pad_w", 12)],
    );
    assert_eq!(
        corner_values("output (composed)", &text, "OUT_CORNERS"),
        QUAD_VERTICES.to_vec()
    );
}

// ————————————————————— controls: the generator core —————————————————————

fn member(name: &'static str, ty: WgslTy, rust_offset: usize) -> WgslMember {
    WgslMember { name, ty, rust_offset, doc: None }
}

/// The emitter must order members by MEASURED offset, not argument order,
/// and a different measured layout must move the emitted offsets.
#[test]
fn control_emitted_member_order_follows_measured_offsets() {
    let ascending = emit_struct(
        "Synth",
        "test::Synth",
        128,
        &[member("first", WgslTy::Mat4x4F32, 0), member("second", WgslTy::Mat4x4F32, 64)],
    );
    let reversed_args = emit_struct(
        "Synth",
        "test::Synth",
        128,
        &[member("second", WgslTy::Mat4x4F32, 64), member("first", WgslTy::Mat4x4F32, 0)],
    );
    assert_eq!(
        ascending, reversed_args,
        "argument order changed the emitted text - the emitter follows its \
         arguments instead of the measured offsets"
    );
    let module = parse("synth-ascending", &ascending);
    let synth = struct_of("synth-ascending", &module, "Synth");
    assert_eq!(
        synth.members,
        vec![("first".to_string(), 0u32), ("second".to_string(), 64)],
        "the emitter did not follow the measured offsets"
    );

    // A different measured layout must MOVE the emitted offsets.
    let tighter = emit_struct(
        "SynthTight",
        "test::SynthTight",
        32,
        &[member("first", WgslTy::Vec4F32, 0), member("second", WgslTy::Vec4F32, 16)],
    );
    let module = parse("synth-tight", &tighter);
    let synth = struct_of("synth-tight", &module, "SynthTight");
    assert_eq!(
        synth.members,
        vec![("first".to_string(), 0u32), ("second".to_string(), 16u32)],
        "the emitted offsets did not move with the measured layout"
    );
}

#[test]
#[should_panic(expected = "IMPLICIT PADDING")]
fn control_a_gap_needs_implicit_padding_and_is_refused() {
    emit_struct(
        "Gapped",
        "test::Gapped",
        160,
        &[member("a", WgslTy::Mat4x4F32, 0), member("b", WgslTy::Mat4x4F32, 96)],
    );
}

#[test]
#[should_panic(expected = "cannot resolve two")]
fn control_duplicate_offsets_are_refused() {
    emit_struct(
        "Doubled",
        "test::Doubled",
        64,
        &[member("a", WgslTy::Mat4x4F32, 0), member("b", WgslTy::Vec4F32, 0)],
    );
}

#[test]
#[should_panic(expected = "trailing padding")]
fn control_rust_size_mismatch_is_refused() {
    emit_struct(
        "Short",
        "test::Short",
        129,
        &[member("a", WgslTy::Mat4x4F32, 0), member("b", WgslTy::Mat4x4F32, 64)],
    );
}

#[test]
#[should_panic(expected = "not 16-aligned")]
fn control_an_unaligned_vec4_is_refused() {
    // Five f32 fill 0..20; the vec4 at 20 is CONTIGUOUS but WGSL uniform
    // layout would move it to the next 16-byte boundary - the generator
    // must refuse rather than emit text that parses to a different layout
    // than the Rust struct.
    emit_struct(
        "Unaligned",
        "test::Unaligned",
        36,
        &[
            member("a", WgslTy::ScalarF32, 0),
            member("b", WgslTy::ScalarF32, 4),
            member("c", WgslTy::ScalarF32, 8),
            member("d", WgslTy::ScalarF32, 12),
            member("e", WgslTy::ScalarF32, 16),
            member("late", WgslTy::Vec4F32, 20),
        ],
    );
}

#[test]
#[should_panic(expected = "leading pad")]
fn control_a_first_member_off_zero_is_refused() {
    emit_struct(
        "Offset",
        "test::Offset",
        16,
        &[member("a", WgslTy::ScalarF32, 4), member("b", WgslTy::ScalarF32, 8)],
    );
}

#[test]
#[should_panic(expected = "16-byte uniform struct alignment")]
fn control_a_span_not_16_multiple_is_refused() {
    emit_struct(
        "Narrow",
        "test::Narrow",
        8,
        &[member("a", WgslTy::ScalarF32, 0), member("b", WgslTy::ScalarF32, 4)],
    );
}

#[test]
#[should_panic(expected = "4-corner")]
fn control_a_wrong_corner_count_is_refused() {
    corner_table_text("BadCorners", &[[-1.0, -1.0, 0.0, 1.0], [1.0, -1.0, 0.0, 1.0]]);
}

#[test]
#[should_panic(expected = "non-finite")]
fn control_a_non_finite_corner_is_refused() {
    corner_table_text(
        "NaNCorners",
        &[
            [-1.0, -1.0, 0.0, 1.0],
            [1.0, -1.0, 0.0, 1.0],
            [-1.0, 1.0, 0.0, 1.0],
            [f32::NAN, 1.0, 0.0, 1.0],
        ],
    );
}

// ————————————————————— controls: the composer —————————————————————

#[test]
#[should_panic(expected = "not found")]
fn control_a_missing_mirror_block_fails_the_build() {
    compose(
        "missing-block",
        "// no CameraBlock here\nfn f() {}\n",
        &[GeneratedBlock {
            name: "CameraBlock",
            is_struct: true,
            text: "struct CameraBlock {};\n".to_string(),
        }],
    );
}

#[test]
#[should_panic(expected = "no closing")]
fn control_an_unclosed_mirror_block_fails_the_build() {
    compose(
        "unclosed-block",
        "struct CameraBlock {\n    current: mat4x4<f32>,\n",
        &[GeneratedBlock {
            name: "CameraBlock",
            is_struct: true,
            text: "struct CameraBlock {};\n".to_string(),
        }],
    );
}

/// Substitution must REPLACE the mirror, not pass it through: the composed
/// text carries the GENERATED provenance marker and loses the exact
/// hand-typed snippet.
#[test]
fn control_substitution_replaces_the_mirror_text() {
    let mirror = "struct CameraBlock2D {\n    current: mat4x4<f32>,\n};\n";
    let composed = compose(
        "substitution-proof",
        mirror,
        &[GeneratedBlock {
            name: "CameraBlock2D",
            is_struct: true,
            text: anim_render::device::wgsl_source::camera_block_2d(),
        }],
    );
    assert!(
        composed.contains("GENERATED by anim_render::"),
        "the composed text has no GENERATED marker - substitution did not run \
         and this control would be vacuous"
    );
    assert!(
        !composed.contains(mirror),
        "the hand-typed mirror survived composition - the GPU could consume an \
         ungenerated layout"
    );
}

/// The real reader is exercised too: reorder the two member lines inside
/// the COMPOSED scene source and the measured offsets must move. Proves
/// this file's parser reports positions from the text rather than echoing
/// the expected list.
#[test]
fn control_the_parser_reports_offsets_from_the_composed_source() {
    let text = composed_shader_source(MainShader::Scene);
    let swapped = text.replace(
        "    // column-major current view-projection\n    \
         current: mat4x4<f32>, // Rust offset 0\n    \
         // column-major previous view-projection (velocity)\n    \
         previous: mat4x4<f32>, // Rust offset 64\n",
        "    // column-major previous view-projection (velocity)\n    \
         previous: mat4x4<f32>, // Rust offset 0\n    \
         // column-major current view-projection\n    \
         current: mat4x4<f32>, // Rust offset 64\n",
    );
    assert_ne!(
        swapped, text,
        "the synthetic reorder did not apply - this control would pass without \
         testing anything (and it means the generated camera block's text \
         changed shape, so update the pattern)"
    );
    let module = parse("swapped-composed-scene", &swapped);
    let camera = struct_of("swapped-composed-scene", &module, "CameraBlock");
    assert_eq!(camera.span, 128, "reordering must not change the total size");
    assert_eq!(
        camera.members,
        vec![("previous".to_string(), 0u32), ("current".to_string(), 64)],
        "the parser reported the ORIGINAL offsets for reordered fields - it is \
         not reading the composed text"
    );
}

#[test]
fn camera_geometry_uniform_matches_the_rust_layout() {
    let module = parse("camera geometry", &composed_shader_source(MainShader::Ordered2D));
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
