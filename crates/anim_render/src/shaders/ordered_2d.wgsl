// ordered_2d.wgsl — explicit 2D layer composition (spec §15.6).
//
// Unlit blended 2D content drawn in PROJECT LAYER ORDER (the CPU's
// stable total sort decides draw order; this pass is painter's
// algorithm). Blended 2D items do NOT write auxiliary normals or
// velocity (documented limitation §15.6). Depth-test (LessEqual, no
// write) against earlier opaque content; equal-depth coplanar 2D ties
// PASS so the draw order (sort) governs.
//
// flags.x alpha kinds come from the GENERATED ALPHA_KIND table
// (instance.rs::alpha_kind::wgsl_consts, prepended at module
// creation): ALPHA_KIND_STRAIGHT decodes rgb *= a; ALPHA_KIND
// PREMULTIPLIED is passthrough with blend One / OneMinusSrcAlpha.

// MIRROR PIN (WP22 Tier 3, ADR-0023): the GPU never consumes the hand-typed
// blocks below — module creation substitutes the GENERATED layout text
// (device::wgsl_source) over them. Layout truth lives in the Rust structs
// (device::CameraBlock / instance::InstanceData); the frozen layout test
// (tests/wgsl_layout.rs) still checks these mirrors against the Rust types.
struct CameraBlock2D {
    current: mat4x4<f32>,
};

// MIRROR PIN (ADR-0023): substituted with GENERATED text at module creation;
// hand edits here cannot reach the GPU.
struct Instance2D {
    current: mat4x4<f32>,
    previous: mat4x4<f32>, // unused here; layout shared with scene.wgsl
    tint: vec4<f32>,
    // atlas sub-rectangle [u0, v0, u1, v1]; unused when has_texture is 0
    uv_rect: vec4<f32>,
    // x: alpha_kind, y: alpha-test cutoff (unused), z: velocity_valid,
    // w: has_texture
    flags: vec4<f32>,
};

// Replaced by the generated CameraGeometryBytes layout at module creation.
struct CameraGeometry {
    previous: mat4x4<f32>,
    positive_depth: vec4<f32>,
    history: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraBlock2D;
@group(1) @binding(0) var<storage, read> instances: array<Instance2D>;

// WP23 Slice E0: the artwork atlas. One texture, one sampler, one binding
// for the whole frame - texture.rs explains why a padded atlas instead of
// per-instance texture pointers. flags.w decides whether it is read at all, so
// an item with no asset draws exactly the pixels it drew before these lines.
@group(2) @binding(0) var atlas: texture_2d<f32>;
@group(2) @binding(1) var atlas_sampler: sampler;
@group(3) @binding(0) var<uniform> geometry: CameraGeometry;

// MIRROR PIN (ADR-0023): substituted with the GENERATED corner table
// (instance::QUAD_VERTICES) at module creation; hand edits here cannot reach
// the GPU.
const CORNERS2D: array<vec4<f32>, 4> = array<vec4<f32>, 4>(
    vec4<f32>(-1.0, -1.0, 0.0, 1.0),
    vec4<f32>(1.0, -1.0, 0.0, 1.0),
    vec4<f32>(-1.0, 1.0, 0.0, 1.0),
    vec4<f32>(1.0, 1.0, 0.0, 1.0),
);

struct VOut2D {
    @builtin(position) clip: vec4<f32>,
    @location(0) tint: vec4<f32>,
    @location(1) flags: vec4<f32>,
    // xy: this fragment's atlas coordinate (already inset by half a texel),
    // zw: the same coordinate inside the sprite, kept for an un-premultiply.
    @location(2) atlas_uv: vec4<f32>,
};

fn quad_vertex(vi: u32, ii: u32) -> VOut2D {
    let inst = instances[ii];
    var out: VOut2D;
    out.clip = cam.current * (inst.current * CORNERS2D[vi]);
    out.tint = inst.tint;
    out.flags = inst.flags;
    let local_uv = CORNERS2D[vi].xy * 0.5 + vec2<f32>(0.5, 0.5);
    out.atlas_uv = vec4<f32>(mix(inst.uv_rect.xy, inst.uv_rect.zw, local_uv), local_uv);
    return out;
}

fn mesh_vertex(current: vec3<f32>, local_uv: vec2<f32>, ii: u32) -> VOut2D {
    let inst = instances[ii];
    var out: VOut2D;
    out.clip = cam.current * vec4<f32>(current, 1.0);
    out.tint = inst.tint;
    out.flags = inst.flags;
    out.atlas_uv = vec4<f32>(mix(inst.uv_rect.xy, inst.uv_rect.zw, local_uv), local_uv);
    return out;
}

fn ribbon_vertex(world: vec3<f32>, opacity: f32, ii: u32) -> VOut2D {
    let inst = instances[ii];
    var out: VOut2D;
    out.clip = cam.current * vec4<f32>(world, 1.0);
    out.tint = inst.tint * opacity;
    out.flags = inst.flags;
    out.atlas_uv = vec4<f32>(0.0);
    return out;
}

struct Frag2D {
    @location(0) color: vec4<f32>,
};

struct ArtworkSample {
    tint: vec4<f32>,
    flags: vec4<f32>,
    uv: vec2<f32>,
};

fn artwork_color(in: ArtworkSample) -> vec4<f32> {
    var color = in.tint;
    if (in.flags.w > 0.5) {
        // Artwork. The authored tint multiplies the sampled texel, and the texel
        // carries the sprite's own alpha. textureSampleLevel with an explicit
        // level 0 keeps the result independent of the sampler's mip settings and
        // of derivative quads, which a 1x1 default atlas would otherwise make
        // observable at the pixel level.
        color = color * textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0);
    }
    if (in.flags.x >= ALPHA_KIND_STRAIGHT - 0.5 && in.flags.x < ALPHA_KIND_STRAIGHT + 0.5) {
        // straight-authored: decode to premultiplied
        color = vec4<f32>(color.rgb * color.a, color.a);
    }
    return color;
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut2D {
    return quad_vertex(vi, ii);
}

@vertex
fn vs_mesh(
    @location(0) current: vec3<f32>,
    @location(1) previous: vec3<f32>,
    @location(2) local_uv: vec2<f32>,
    @builtin(instance_index) ii: u32,
) -> VOut2D {
    return mesh_vertex(current, local_uv, ii);
}

@vertex
fn vs_ribbon(
    @location(0) world: vec3<f32>,
    @location(1) opacity: f32,
    @builtin(instance_index) ii: u32,
) -> VOut2D {
    return ribbon_vertex(world, opacity, ii);
}

@fragment
fn fs_main(in: VOut2D) -> Frag2D {
    return Frag2D(artwork_color(ArtworkSample(in.tint, in.flags, in.atlas_uv.xy)));
}

struct GeometryVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) current_clip: vec4<f32>,
    @location(1) previous_clip: vec4<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) flags: vec4<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) depth: f32,
};

fn geometry_vertex(sprite: VOut2D, world: vec4<f32>, previous: vec4<f32>) -> GeometryVertex {
    var flags = sprite.flags;
    flags.z *= geometry.history.x;
    return GeometryVertex(sprite.clip, sprite.clip, geometry.previous * previous,
        sprite.tint, flags, sprite.atlas_uv.xy, dot(geometry.positive_depth, world));
}

@vertex
fn vs_geometry(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> GeometryVertex {
    let instance = instances[ii];
    let corner = CORNERS2D[vi];
    return geometry_vertex(quad_vertex(vi, ii), instance.current * corner, instance.previous * corner);
}

@vertex
fn vs_mesh_geometry(
    @location(0) current: vec3<f32>,
    @location(1) previous: vec3<f32>,
    @location(2) local_uv: vec2<f32>,
    @builtin(instance_index) ii: u32,
) -> GeometryVertex {
    return geometry_vertex(mesh_vertex(current, local_uv, ii), vec4<f32>(current, 1.0), vec4<f32>(previous, 1.0));
}

@vertex
fn vs_ribbon_geometry(
    @location(0) world: vec3<f32>,
    @location(1) opacity: f32,
    @builtin(instance_index) ii: u32,
) -> GeometryVertex {
    var vertex = geometry_vertex(ribbon_vertex(world, opacity, ii), vec4<f32>(world, 1.0), vec4<f32>(world, 1.0));
    vertex.flags.z = 0.0;
    return vertex;
}

struct GeometryTargets {
    @location(0) depth: f32,
    @location(1) velocity: vec4<f32>,
};

fn camera_geometry(in: GeometryVertex) -> GeometryTargets {
    var out = GeometryTargets(0.0, vec4<f32>(0.0));
    if (in.depth > 0.0) {
        out.depth = in.depth;
        if (in.flags.z > 0.5 && in.current_clip.w > 0.0 && in.previous_clip.w > 0.0) {
            let current_ndc = in.current_clip.xy / in.current_clip.w;
            let previous_ndc = in.previous_clip.xy / in.previous_clip.w;
            // The screen-space convention is current UV minus previous UV.
            let velocity = (current_ndc - previous_ndc) * vec2<f32>(0.5, -0.5);
            if (all(abs(velocity) <= vec2<f32>(65504.0))) {
                out.velocity = vec4<f32>(velocity, 1.0, 0.0);
            }
        }
    }
    return out;
}

@fragment
fn fs_geometry(in: GeometryVertex) -> GeometryTargets {
    // Same atlas sampling and effective alpha as the ordered color pass.
    if (artwork_color(ArtworkSample(in.tint, in.flags, in.uv)).a <= 0.0) {
        discard;
    }
    return camera_geometry(in);
}

@fragment
fn fs_opaque_geometry(in: GeometryVertex) -> GeometryTargets {
    // Opaque MRT uses tint coverage and the same authored alpha-test cutoff.
    if ((in.flags.x < ALPHA_KIND_STRAIGHT - 0.5 && in.flags.y > 0.0 && in.tint.a < in.flags.y)
        || in.tint.a <= 0.0) {
        discard;
    }
    return camera_geometry(in);
}
