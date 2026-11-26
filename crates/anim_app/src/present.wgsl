// Fullscreen presentation blit from RenderedScene.texture into the window surface.
//
// RenderedScene.texture is Rgba8UnormSrgb, so sampling it hardware-decodes sRGB
// to linear. When the swapchain surface is sRGB-aware (encode_srgb == 0.0), the
// hardware encodes linear -> sRGB once on write. When the swapchain surface is
// linear (encode_srgb == 1.0), this shader encodes linear -> sRGB once manually.
// `scale` applies letterbox/pillarbox aspect fitting around the centered quad.

struct PresentParams {
    scale: vec2<f32>,
    encode_srgb: f32,
    pad: f32,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> params: PresentParams;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let corners = array<vec2<f32>, 4>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0,  1.0),
    );
    let uvs = array<vec2<f32>, 4>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
    );
    var out: VsOut;
    out.clip = vec4<f32>(corners[vi] * params.scale, 0.0, 1.0);
    out.uv = uvs[vi];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(src_tex, src_sampler, in.uv);
    let lin = clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (params.encode_srgb > 0.5) {
        let srgb = select(
            lin * 12.92,
            1.055 * pow(lin, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055),
            vec3<bool>(lin > vec3<f32>(0.0031308)),
        );
        return vec4<f32>(srgb, c.a);
    }
    return vec4<f32>(lin, c.a);
}
