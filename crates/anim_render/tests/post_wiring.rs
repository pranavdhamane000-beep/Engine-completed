//! ADR-0022 item 19: the WP14 authored post chain and the Export-vs-
//! Preview quality profile must have a RENDER-TIME reader.
//!
//! At HEAD the defect had three stacked parts, all proven here:
//! 1. `render_scene` hardcoded `PostSettings::default()` -
//!    `resolve_vfx_post_chain` and `RenderFrame.quality` had NO
//!    production reader, so a malformed authored chain (two
//!    Transfers) rendered pixels exactly like a valid one.
//! 2. `settings_from_requests` silently DISCARDED
//!    `request.parameters` - authored numbers vanished with no report
//!    (the resolver now refuses them typed; compile-red at HEAD,
//!    `resolve_render_post_settings` did not exist).
//! 3. the numeric post profile (motion steps 4, bloom
//!    threshold/gain/radius/strength 1.0) was pinned as scattered
//!    literals in device.rs (the T2.f4 named debt) - now one
//!    `graph::PINNED_POST_PROFILE` constant, pinned by test.
//!
//! GOLDEN CONTRACT: with no requests supplied, the resolver returns
//! exactly the old default and the params equal the old literals, so
//! every G5 golden renders byte-identical (verified by the suite,
//! not assumed).

use anim_project::schema::vfx::{PostEffectId, PostEffectKind, PostEffectRequest};
use anim_render::graph::PINNED_POST_PROFILE;
use anim_render::{resolve_render_post_settings, RenderQuality};
use wgpu::Backends;

fn request(id: u64, order: u16, kind: PostEffectKind) -> PostEffectRequest {
    PostEffectRequest {
        id: PostEffectId::from_u64(id),
        kind,
        order,
        span: (anim_core::FramePos::from_f64(0.0), anim_core::FramePos::from_f64(100.0)),
        parameters: Vec::new(),
    }
}

fn at_tick0() -> anim_core::FramePos {
    anim_core::FramePos::new(0, anim_core::Rational::zero()).unwrap()
}

#[test]
fn no_requests_resolves_to_the_pinned_default_profile_both_qualities() {
    // The empty-chain contract the goldens depend on: resolution is
    // the identity for "nothing authored", Preview and Export alike.
    for quality in [RenderQuality::Preview, RenderQuality::Export] {
        let settings = resolve_render_post_settings(quality, &[], at_tick0())
            .expect("empty chain resolves");
        assert_eq!(
            settings,
            anim_render::graph::PostSettings::default(),
            "{quality:?} with no authored requests must render the pinned \
             §15.7 default profile (golden stability contract)"
        );
    }
}

#[test]
fn authored_numeric_parameters_are_refused_not_silently_dropped() {
    // HEAD behavior (measured by reading settings_from_requests):
    // `parameters: vec![8.0]` was discarded and Ok(default) returned.
    // The v1 numeric profile is §15.7-pinned; authored numbers must
    // FAIL LOUDLY until the profile becomes per-request authorable.
    let mut r = request(1, 0, PostEffectKind::MotionBlur);
    r.parameters = vec![8.0];
    let err = resolve_render_post_settings(RenderQuality::Preview, &[r], at_tick0());
    assert!(
        matches!(
            err,
            Err(anim_render::RenderError::Unsupported(ref m)) if m.contains("parameter")
        ),
        "authored numeric parameters must be refused typed Unsupported, \
         got {err:?} (silent drop = authored values vanishing, item 19)"
    );
}

#[test]
fn the_old_lossy_mapping_is_recorded_and_no_longer_the_render_path() {
    // Negative-control ledger for item 19. `settings_from_requests`
    // is a kind→bool projection BY DESIGN and still discards
    // parameters with no way to report (it returns a plain
    // PostSettings) - asserting the discard here records exactly why
    // it could never be the render-time reader: an authored
    // parameters=[8.0] MotionBlur comes out as an unremarkable
    // default profile.
    let mut r = request(1, 0, PostEffectKind::MotionBlur);
    r.parameters = vec![8.0];
    let lossy = anim_render::settings_from_requests(&[r.clone()]);
    assert_eq!(
        lossy,
        anim_render::graph::PostSettings::default(),
        "records the HEAD silent-drop semantics of the LOW-LEVEL mapper"
    );
    // The RENDER path goes through resolve_render_post_settings,
    // which refuses the same input (test above) - the lossy mapper
    // remains only as the internal kind→bool step behind the check.
    let err = resolve_render_post_settings(RenderQuality::Preview, &[r], at_tick0());
    assert!(err.is_err(), "the render boundary must not use the lossy mapper alone");
}

#[test]
fn numeric_parameters_outside_the_active_span_do_not_block_the_frame() {
    // The refusal is about ENABLED requests only: a scheduled effect
    // that is not active at this tick must not fail the frame.
    let mut r = request(1, 0, PostEffectKind::Bloom);
    r.parameters = vec![2.0];
    r.span = (anim_core::FramePos::from_f64(50.0), anim_core::FramePos::from_f64(100.0));
    let settings = resolve_render_post_settings(RenderQuality::Export, &[r], at_tick0())
        .expect("inactive request is not enabled at tick 0");
    assert_eq!(settings, anim_render::graph::PostSettings::default());
}

#[test]
fn two_transfers_fail_the_render_resolver_before_submission() {
    // At HEAD render_scene never called the validator, so this
    // malformed chain rendered anyway. Now it is a typed pre-submit
    // refusal.
    let reqs = vec![
        request(1, 0, PostEffectKind::Transfer),
        request(2, 1, PostEffectKind::Transfer),
    ];
    let err = resolve_render_post_settings(RenderQuality::Export, &reqs, at_tick0());
    assert!(
        matches!(err, Err(anim_render::RenderError::InvalidGraph(_))),
        "two Transfers must fail typed on the RENDER path, got {err:?}"
    );
}

#[test]
fn pinned_numeric_profile_is_the_documented_single_source() {
    // These are EXACTLY the literals that were scattered in
    // device.rs:519-548 at HEAD (T2.f4 named debt). The goldens' CPU
    // models are built on the same numbers; this test pins them so a
    // silent edit cannot drift the constant away from §15.7/ADR-0010.
    assert_eq!(PINNED_POST_PROFILE.motion_steps, 4.0);
    assert_eq!(PINNED_POST_PROFILE.bloom_threshold, 1.0);
    assert_eq!(PINNED_POST_PROFILE.bloom_gain, 1.0);
    assert_eq!(PINNED_POST_PROFILE.bloom_radius, 1.0);
    assert_eq!(PINNED_POST_PROFILE.bloom_strength, 1.0);
}

// ---------- GPU-side proofs (skipped when no adapter) ----------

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
        label: Some("anim_render.post_wiring"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: Default::default(),
        trace: Default::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .ok()
}

fn minimal_frame(quality: RenderQuality) -> anim_render::draw_list::RenderFrame {
    let camera = anim_render::CameraMatrices::eval2d(None, 64.0 / 48.0).expect("camera");
    anim_render::draw_list::RenderFrame {
        revision: anim_core::Revision::FIRST,
        tick: anim_sim::SimTick(0),
        items: Vec::new(),
        camera,
        camera_id: None,
        cut: false,
        quality,
    }
}

#[test]
fn render_scene_refuses_a_malformed_chain_on_the_render_path() {
    // The item-19 headline: AT HEAD render_scene ignored the chain
    // entirely (compile-red here: set_post_requests did not exist).
    let Some((device, queue)) = gpu() else {
        eprintln!("no adapter; skipping GPU proof");
        return;
    };
    let config = anim_render::RenderConfig {
        extent: wgpu::Extent3d { width: 64, height: 48, depth_or_array_layers: 1 },
        quality: RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut renderer =
        anim_render::device::Renderer::create(&device, &queue, &config).expect("renderer");
    let reqs = vec![
        request(1, 0, PostEffectKind::Transfer),
        request(2, 1, PostEffectKind::Transfer),
    ];
    renderer.set_post_requests(&reqs);
    assert_eq!(renderer.post_requests().len(), 2, "transport round-trip");
    let frame = minimal_frame(RenderQuality::Preview);
    let err = renderer.render_scene(&device, &queue, &frame).err().expect(
        "a two-Transfer chain must be a typed pre-submit refusal, \
                 not a rendered frame (HEAD ignored the chain and rendered)",
    );
    assert!(
        matches!(err, anim_render::RenderError::InvalidGraph(_)),
        "refusal must be InvalidGraph from the chain validator, got {err}"
    );
}

#[test]
fn render_scene_empty_chain_still_succeeds_after_wiring() {
    // Regression control: the wired reader must not disturb the
    // no-request path the goldens run through.
    let Some((device, queue)) = gpu() else {
        eprintln!("no adapter; skipping GPU proof");
        return;
    };
    let config = anim_render::RenderConfig {
        extent: wgpu::Extent3d { width: 64, height: 48, depth_or_array_layers: 1 },
        quality: RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut renderer =
        anim_render::device::Renderer::create(&device, &queue, &config).expect("renderer");
    renderer.set_post_requests(&[]);
    let frame = minimal_frame(RenderQuality::Preview);
    renderer.render_scene(&device, &queue, &frame).expect("empty chain renders as before");
}
