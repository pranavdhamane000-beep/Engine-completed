// Blend two complete scene renders before the common post chain.
// Both textures contain linear, premultiplied RGBA; alpha mixes with color.
// These two mirror blocks are replaced by the shared generated layout.
struct PostParams {
    p0: f32,
    p1: f32,
    p2: f32,
    p3: f32,
};

const FS_CORNERS: array<vec4<f32>, 4> = array<vec4<f32>, 4>(
    vec4<f32>(-1.0, -1.0, 0.0, 1.0),
    vec4<f32>(1.0, -1.0, 0.0, 1.0),
    vec4<f32>(-1.0, 1.0, 0.0, 1.0),
    vec4<f32>(1.0, 1.0, 0.0, 1.0),
);

@group(0) @binding(0) var<uniform> params: PostParams;
@group(1) @binding(0) var base: texture_2d<f32>;
@group(2) @binding(0) var replacement: texture_2d<f32>;

@vertex
fn vs_fullscreen(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    return FS_CORNERS[vertex];
}

// Incoming-view weight in [0, 1]. Mode lives in p1 so the historical face
// crossfade (mode 0, weight in p0) keeps its exact arithmetic:
//   0 - uniform crossfade (p0)
//   1 - linear wipe, left to right, edge at p2
//   2 - radial wipe, hard circle growing from the centre, radius p2
//   3 - iris wipe, feathered circle growing from the centre, radius p2
// Endpoints are exact for every shape: progress 0 shows only the outgoing
// view, progress 1 only the incoming one.
fn incoming_weight(position: vec4<f32>) -> f32 {
    let mode = params.p1;
    if (mode < 0.5) {
        return params.p0;
    }
    let size = vec2<f32>(textureDimensions(base, 0));
    let uv = position.xy / size;
    let progress = clamp(params.p2, 0.0, 1.0);
    if (progress <= 0.0) {
        return 0.0;
    }
    if (progress >= 1.0) {
        return 1.0;
    }
    if (mode < 1.5) {
        return select(0.0, 1.0, uv.x <= progress);
    }
    // Reach the corners at progress 1: half-diagonal of the unit square.
    let radius = progress * 0.70710678;
    let distance_from_centre = distance(uv, vec2<f32>(0.5, 0.5));
    if (mode < 2.5) {
        return select(0.0, 1.0, distance_from_centre <= radius);
    }
    let feather = 0.01;
    return clamp((radius - distance_from_centre) / feather + 0.5, 0.0, 1.0);
}

@fragment
fn fs_mix(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    return mix(textureLoad(base, pixel, 0), textureLoad(replacement, pixel, 0), incoming_weight(position));
}
