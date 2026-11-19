// transparent.wgsl — sorted transparent forward pass (spec §15.6, §15.7).
//
// Depth-TEST without depth writes; NO normals/velocity writes in the
// initial material contract (limitation documented, §15.6). Blending is
// pipeline-selected:
//   over  : One / OneMinusSrcAlpha  (ALPHA_KIND_STRAIGHT, ALPHA_KIND_PREMULTIPLIED)
//   additive: One / One             (ALPHA_KIND_ADDITIVE; rgb carries coverage)
// Kind values are the GENERATED ALPHA_KIND table, not literals here.

// MIRROR PIN (WP22 Tier 3, ADR-0023): the GPU never consumes the hand-typed
// blocks below — module creation substitutes the GENERATED layout text
// (device::wgsl_source) over them. Layout truth lives in the Rust structs
// (device::CameraBlock / instance::InstanceData); the frozen layout test
// (tests/wgsl_layout.rs) still checks these mirrors against the Rust types.
struct CameraBlockT {
    current: mat4x4<f32>,
};

// MIRROR PIN (ADR-0023): substituted with GENERATED text at module creation;
// hand edits here cannot reach the GPU.
struct InstanceT {
    current: mat4x4<f32>,
    previous: mat4x4<f32>,
    tint: vec4<f32>,
    // atlas sub-rectangle [u0, v0, u1, v1]; layout shared with ordered_2d.wgsl
    uv_rect: vec4<f32>,
    // x: alpha_kind, y/z/w: unused here (particles carry no artwork yet)
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraBlockT;
@group(1) @binding(0) var<storage, read> instances: array<InstanceT>;

// MIRROR PIN (ADR-0023): substituted with the GENERATED corner table
// (instance::QUAD_VERTICES) at module creation; hand edits here cannot reach
// the GPU.
const CORNERS_T: array<vec4<f32>, 4> = array<vec4<f32>, 4>(
    vec4<f32>(-1.0, -1.0, 0.0, 1.0),
    vec4<f32>(1.0, -1.0, 0.0, 1.0),
    vec4<f32>(-1.0, 1.0, 0.0, 1.0),
    vec4<f32>(1.0, 1.0, 0.0, 1.0),
);

struct VOutT {
    @builtin(position) clip: vec4<f32>,
    @location(0) tint: vec4<f32>,
    @location(1) flags: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOutT {
    let inst = instances[ii];
    var out: VOutT;
    out.clip = cam.current * (inst.current * CORNERS_T[vi]);
    out.tint = inst.tint;
    out.flags = inst.flags;
    return out;
}

struct FragT {
    @location(0) color: vec4<f32>,
};

@fragment
fn fs_main(in: VOutT) -> FragT {
    var color = in.tint;
    if (in.flags.x >= ALPHA_KIND_STRAIGHT - 0.5 && in.flags.x < ALPHA_KIND_STRAIGHT + 0.5) {
        // straight-authored transparent: decode to premultiplied
        color = vec4<f32>(color.rgb * color.a, color.a);
    }
    // premultiplied and additive pass through unchanged
    var out: FragT;
    out.color = color;
    return out;
}
