//! ADR-0022 item 24 (deferred half): motion-blur taps that leave the
//! frame were CLAMPED to the border pixel instead of being dropped
//! and their weights renormalized, so every blurred pixel near an
//! edge smeared a copy of the border color inward. The T2.f4
//! disclosure reserved this fix for its own commit with its own
//! golden reverification - this file is that proof.
//!
//! Construction: two MRT quads, white (columns 0..59) and black
//! (columns 60..63), both moving LEFT by 2.2 world units per tick.
//! Measured velocity: uv dx = 2.2 / (2 * 6.667) = 0.165 → 10.56
//! texels per full tap step. With steps = 4 (t = 0, 1/3, 2/3, 1),
//! the pixel at column 55 taps columns 55, 58.5, 62.0, and 65.6:
//!
//!   clamp model (HEAD):   65.6 clamps to column 63 (black) and
//!                         keeps its weight -> mean(W, W, B, B) = 0.50
//!   renorm model (fix):   tap dropped -> mean(W, W, B) ≈ 0.667
//!
//! The SceneHdr target holds the motion pass output verbatim: post.rs
//! copies post[0] into scene_hdr right after motion blur
//! ("post.base_copy") and nothing rewrites scene_hdr later, while
//! Post0/Post1 ping-pong through bloom/tone/grade. So the assertion
//! is on linear pre-tone values with an f16 tolerance - the two
//! models differ by 0.083, over 2x the margin.

use anim_render::alpha::AlphaMode;
use anim_render::draw_list::{DrawItem, RenderFrame};
use anim_render::graph::MATERIAL_OPAQUE_MRT;
use anim_render::{
    create_renderer, CameraMatrices, InternalTarget, RenderConfig, RenderQuality,
};
use glam::Mat4;
use wgpu::Backends;

const W: u32 = 64;
const H: u32 = 48;
const ASPECT: f32 = W as f32 / H as f32;
/// eval2d default: half-height 5 world units → half-width 5*aspect.
const HALF_WIDTH: f32 = 5.0 * ASPECT;

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: Backends::all(),
        ..Default::default()
    });
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("anim_render.motion_edge"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: Default::default(),
        trace: Default::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .ok()
}

fn decode_f16_rgba(padded: &[u8]) -> Vec<[f32; 4]> {
    let tight = anim_render::readback::unpad_rows(padded, 8, W, H).expect("unpad");
    tight
        .as_chunks::<8>()
        .0
        .iter()
        .map(|p| {
            let u = |i: usize| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
            [
                half::f16::from_bits(u(0)).to_f32(),
                half::f16::from_bits(u(1)).to_f32(),
                half::f16::from_bits(u(2)).to_f32(),
                half::f16::from_bits(u(3)).to_f32(),
            ]
        })
        .collect()
}

/// World x for a texel's CENTER column (eval2d: ndc = world/HALF_WIDTH
/// and pixel = (ndc*0.5 + 0.5) * W, so world = ndc * HALF_WIDTH).
fn texel_center_world_x(px: u32) -> f32 {
    let ndc = ((px as f32 + 0.5) / W as f32) * 2.0 - 1.0;
    ndc * HALF_WIDTH
}

/// One MRT quad spanning [x_lo, x_hi] world units, full height,
/// uniform tint, translating LEFT 2.2 world units per tick
/// (uv velocity dx = 0.5 * (-2.2) / HALF_WIDTH ≈ -0.124).
fn strip(entity: u128, x_lo: f32, x_hi: f32, tint: [f32; 4]) -> DrawItem {
    let center_x = (x_lo + x_hi) / 2.0;
    let half_w = (x_hi - x_lo) / 2.0;
    let current = Mat4::from_cols_array_2d(&[
        [half_w, 0.0, 0.0, 0.0],
        [0.0, 5.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [center_x, 0.0, 0.0, 1.0],
    ]);
    let previous = Mat4::from_cols_array_2d(&[
        [half_w, 0.0, 0.0, 0.0],
        [0.0, 5.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [center_x + 2.2, 0.0, 0.0, 1.0],
    ]);
    DrawItem {
        entity: anim_core::NodeId::from_u128(entity),
        draw_index: 0,
        layer_order: 0,
        material_pass: MATERIAL_OPAQUE_MRT,
        view_depth: 0.0,
        current_transform: current,
        previous_transform: previous,
        alpha_mode: AlphaMode::Opaque,
        opacity: 1.0,
        tint,
        velocity_valid: true,
    }
}

#[test]
fn motion_blur_drops_out_of_frame_taps_and_renormalizes_weights() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no GPU adapter; skipping edge renorm proof");
        return;
    };
    let config = RenderConfig {
        extent: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        quality: RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut renderer = create_renderer(&device, &queue, &config).expect("renderer");

    // White strip through column 59, black strip from column 60 on.
    let boundary = texel_center_world_x(60);
    let white = strip(1, -HALF_WIDTH, boundary, [1.0, 1.0, 1.0, 1.0]);
    let black = strip(2, boundary, HALF_WIDTH, [0.0, 0.0, 0.0, 1.0]);
    let frame = RenderFrame {
        revision: anim_core::Revision::FIRST,
        tick: anim_sim::SimTick(1),
        items: vec![white, black],
        camera: CameraMatrices::eval2d(None, f64::from(ASPECT)).expect("camera"),
        camera_id: None,
        cut: false,
        quality: RenderQuality::Preview,
    };
    let _scene =
        renderer.render_scene(&device, &queue, &frame).expect("render MRT edge frame");
    // scene_hdr == the motion pass output (post.rs base_copy; see the
    // module header) - pre bloom/tone, in linear f16.
    let hdr = decode_f16_rgba(
        &renderer
            .readback_internal(&device, &queue, InternalTarget::SceneHdr)
            .expect("scene_hdr readback"),
    );

    let pix = |x: usize, y: usize| hdr[y * W as usize + x];
    let row = (H / 2) as usize;

    // Calibrated against the MEASURED row (calibration dump this
    // session): velocity step = 2.2 world / (2 * 6.667) uv * 64 =
    // 10.56 texels; the color boundary is between columns 59 and 60.
    // Interior pixel (column 20): taps up to 30.6, all inside the
    // white strip in BOTH models → unchanged by the fix (regression
    // guard that the renorm cannot alter pixels no tap leaves the
    // frame for).
    let interior = pix(20, row);
    assert!(
        (interior[0] - 1.0).abs() < 0.02,
        "interior pixel must stay a clean 4-tap white mean, got {interior:?}"
    );

    // Edge pixel (column 55): taps at t = 0, 1/3, 2/3, 1 land at
    // 55(W), 58.5 -> 58(W), 62.0 -> 62(B), 65.6 OUT of [0, 63].
    //   clamp model (HEAD):   65.6 clamps to column 63 (black)
    //                         mean(W, W, B, B) = 0.500
    //   renorm model (fix):   tap dropped -> mean(W, W, B) = 0.667
    // HEAD measured 0.5 at 56 (same signature) in the calibration
    // dump; the fix must move column 55 to 0.667.
    let edge = pix(55, row);
    assert!(
        (edge[0] - (2.0 / 3.0)).abs() < 0.06,
        "column 55 must equal the RENUMORMALIZED mean over in-frame \
         taps (0.667), got {:.4}. 0.5 means the out-of-frame tap was \
         CLAMPED to the border pixel and kept its weight - the item-24 \
         edge smear.",
        edge[0]
    );
}
