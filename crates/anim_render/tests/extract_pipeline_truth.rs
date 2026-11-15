//! ADR-0022 item 18: motion blur and the alpha-test path were CALLED
//! features while the production pipeline never feeds them. The G5
//! goldens hand-craft MATERIAL_OPAQUE_MRT items, so they could not
//! see this - the defect text asks for the proof to run through the
//! REAL extraction path (`extract_frame`), which is what these tests
//! do. They pin WHAT IS TRUE today; the "is it a feature?" question
//! is answered in ADR-0022 as named debt (wiring velocity into the
//! blended 2D passes is an engine-semantics change, not a repair).
//!
//! The fact chain:
//! 1. extract_frame emits ONLY MATERIAL_ORDERED_2D (nodes) and
//!    MATERIAL_TRANSPARENT (particles) - never the opaque MRT pass
//!    (draw_list.rs:234/268), and only the MRT pass writes the
//!    velocity attachment (scene.wgsl MRT3; ordered_2d.wgsl /
//!    transparent.wgsl output one color target).
//! 2. So the velocity target stays CLEARED for every extracted
//!    frame, post.wgsl's `valid = vd.z > 0.5` is never true, and
//!    the 4-tap motion-blur pass is an identity copy for ALL
//!    production content - even though items legitimately carry
//!    velocity_valid = true and the instance buffer uploads it.
//! 3. Same for alpha-test: extract_frame only authors
//!    Straight/Premultiplied, and the discard lives in scene.wgsl
//!    (the MRT pass), so no extracted item can ever be cut off.

use anim_core::{AssetId, FramePos, NodeId, Rational, Revision, SceneId};
use anim_render::draw_list::{extract_frame, PreviousFrameState};
use anim_render::graph::{MATERIAL_OPAQUE_MRT, MATERIAL_ORDERED_2D, MATERIAL_TRANSPARENT};
use anim_render::readback::unpad_rows;
use anim_render::RenderQuality;
use anim_scene::snapshot::{EvaluatedNode, SceneSnapshot};
use anim_sim::state::{BodyTransform, ParticleDraw, SimulationFrame};
use anim_sim::SimTick;
use std::sync::Arc;

const W: u32 = 64;
const H: u32 = 48;

/// One mover node driven by a sim body (real two-frame pair), plus one
/// aged particle: the shapes production extraction actually produces.
fn pipeline_inputs() -> (SceneSnapshot, SimulationFrame, PreviousFrameState) {
    let node_id = NodeId::from_u128(7);
    let snapshot = SceneSnapshot {
        scene_id: SceneId::from_u128(1),
        revision: Revision::FIRST,
        position: FramePos::from_f64(1.0),
        time: Rational::new(1, 1).unwrap(),
        nodes: Arc::from(vec![EvaluatedNode {
            id: node_id,
            parent: None,
            world_transform: [[1.0, 0.0, 2.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            z: 0.0,
            opacity: 1.0,
            visible: true,
            asset: Some(AssetId::from_u128(11)),
        }]),
        cameras: Arc::from(vec![]),
        audio_cues: Arc::from(vec![]),
        simulation_inputs: Arc::from(vec![]),
        events: Arc::from(vec![]),
    };
    let sim = SimulationFrame {
        tick: SimTick(1),
        particles: vec![ParticleDraw {
            id: 9001,
            emitter: NodeId::from_u128(5),
            position: [1.0, 0.5, 0.0],
            previous_position: [0.98, 0.5, 0.0],
            size: 0.2,
            rotation: 0.0,
            age_ticks: 3,
            age_frac: 0.3,
        }],
        bodies: vec![BodyTransform {
            id: node_id,
            current: [2.0, 0.0, 0.0],
            previous: [1.9, 0.0, 0.0],
        }],
    };
    let mut previous = PreviousFrameState::fresh();
    previous.history.valid = true;
    previous.previous_node_transforms.insert(
        node_id,
        glam::Mat4::from_translation(glam::Vec3::new(1.9, 0.0, 0.0)),
    );
    (snapshot, sim, previous)
}

/// Fact 1, CPU side: extracted items NEVER reach the velocity-writing
/// MRT pass, never carry an alpha-test-capable mode - while at the
/// same time the CPU honestly flags velocity_valid on the mover. The
/// flag is truthful about the DATA and useless to the PIPELINE: that
/// gap is the item-18 defect, now pinned where a future "wire the
/// 2D passes" change must UPDATE this test deliberately.
#[test]
fn production_extraction_never_feeds_the_mrt_or_alpha_test_paths() {
    let (snapshot, sim, previous) = pipeline_inputs();
    let frame = extract_frame(&snapshot, &sim, &previous, RenderQuality::Preview)
        .expect("valid extraction");
    assert_eq!(frame.items.len(), 2, "one node + one particle");
    for item in &frame.items {
        assert!(
            item.material_pass == MATERIAL_ORDERED_2D
                || item.material_pass == MATERIAL_TRANSPARENT,
            "extract_frame emitted material_pass {} - the truth this test \
             pins is that production ONLY uses the two single-target passes \
             (MATERIAL_OPAQUE_MRT = {} never appears)",
            item.material_pass,
            MATERIAL_OPAQUE_MRT
        );
        assert!(
            !matches!(
                item.alpha_mode,
                anim_render::AlphaMode::AlphaTest { .. } | anim_render::AlphaMode::Opaque
            ),
            "extract_frame emitted an alpha-test-capable mode; the discard \
             branch of scene.wgsl would suddenly be LIVE for production data"
        );
    }
    // The mover DOES carry a valid velocity pair per CPU contract...
    let mover = frame
        .items
        .iter()
        .find(|i| i.entity == NodeId::from_u128(7))
        .expect("node item");
    assert!(
        mover.velocity_valid,
        "CPU velocity_valid must be honest about the pair it has"
    );
    assert_ne!(
        mover.current_transform, mover.previous_transform,
        "mover must actually move for the pipeline proof below to mean anything"
    );
    // ...which NO pass consuming ordered_2d/transparent ever reads.
}

fn decode_f16_rgba(padded: &[u8]) -> Vec<[f32; 4]> {
    let tight = unpad_rows(padded, 8, W, H).expect("unpad rows");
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

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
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
        label: Some("anim_render.extract_truth"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: Default::default(),
        trace: Default::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .ok()
}

/// Fact 2, GPU side (the pipeline-driven golden the defect asked
/// for): an extracted frame with a genuinely moving, CPU-flagged
/// velocity pair leaves the velocity attachment FULLY CLEARED - so
/// post.wgsl's `valid = vd.z > 0.5` is false at every pixel and the
/// motion-blur pass is provably an identity copy for production
/// content. The hand-crafted-MRT goldens could not see this; this
/// test drives the REAL extract_frame.
#[test]
fn extracted_frames_leave_the_velocity_target_cleared_motion_blur_is_identity() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no GPU adapter; skipping pipeline golden");
        return;
    };
    let config = anim_render::RenderConfig {
        extent: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        quality: RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut renderer =
        anim_render::create_renderer(&device, &queue, &config).expect("renderer");
    let (snapshot, sim, previous) = pipeline_inputs();
    let frame = extract_frame(&snapshot, &sim, &previous, RenderQuality::Preview)
        .expect("extract");
    // Sanity against the stale-golden blind spot: this frame has
    // ZERO MRT items.
    assert!(frame
        .items
        .iter()
        .all(|i| i.material_pass != MATERIAL_OPAQUE_MRT));
    let _scene = renderer
        .render_scene(&device, &queue, &frame)
        .expect("render extracted frame");
    let vel = decode_f16_rgba(
        &renderer
            .readback_internal(&device, &queue, anim_render::InternalTarget::Velocity)
            .expect("velocity readback"),
    );
    let mut written = 0usize;
    for texel in &vel {
        if texel[2] > 0.5 {
            written += 1;
        }
    }
    assert_eq!(
        written, 0,
        "velocity VALIDITY was set on {} texels for a production frame - \
         either the 2D passes now write velocity (update ADR-0022 item 18: \
         motion blur became REAL and this test's meaning flips) or something \
         fabricated validity; historically this number is EXACTLY 0",
        written
    );
    // xy too: the target is not just invalid-flagged, it is the
    // cleared texture.
    for texel in &vel {
        assert!(
            texel[0] == 0.0 && texel[1] == 0.0,
            "cleared velocity target expected, got {texel:?}"
        );
    }
}

/// Fact 3, source-pinned coupling: post.wgsl gates motion blur on
/// the validity channel this test proves is always zero, and the
/// gate text is part of the contract (a silent rewrite of the guard
/// must break here, not in production pixels).
#[test]
fn the_motion_gate_is_the_validity_channel_pinned_above() {
    let src = include_str!("../src/shaders/post.wgsl");
    assert!(
        src.contains("let valid = vd.z > 0.5;"),
        "post.wgsl's motion-blur gate moved; re-derive the item-18 truth \
         (velocity validity channel is 0 for all production content) and \
         update ADR-0022 deliberately"
    );
}
