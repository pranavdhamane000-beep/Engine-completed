// particle_billboard.wgsl — WP14 particle pass (spec §29).
//
// Draws particles as camera-facing billboard quads. Each particle is four
// VfxVertex entries (quad corners, anim_vfx::particles::packet); the
// vertex_index selects the corner. The corner positions are already
// expanded CPU-side, so the vertex shader is a pure transform.
//
// Layout (must match anim_vfx::gpu_abi::VfxVertex — 32 bytes):
//   position: vec2<f32>  @offset 0
//   color:    vec4<f32>  @offset 8
//   size:     f32        @offset 24
//   pad:      f32        @offset 28

struct VfxVertex {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) size: f32,
    @location(3) pad: f32,
}

struct CameraBlock {
    view_proj: mat4x4<f32>,
    // ... 128-byte block, WP06-owned layout.
    extra: vec4<f32>,
    extra2: vec4<f32>,
    extra3: vec4<f32>,
};

@group(0) @binding(0) var<uniform> camera: CameraBlock;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(v: VfxVertex) -> VsOut {
    let world = vec4<f32>(v.position, 0.0, 1.0);
    var out: VsOut;
    out.clip = camera.view_proj * world;
    out.color = vec4<f32>(v.color.rgb * v.color.a, v.color.a);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Premultiplied linear alpha (WP06 contract).
    return in.color;
}
