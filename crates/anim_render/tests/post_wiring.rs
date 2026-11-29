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

// ---------- GPU-side proofs (hard-fail when no adapter) ----------

#[path = "support/gpu_device.rs"]
mod gpu_device;

fn minimal_frame(quality: RenderQuality) -> anim_render::draw_list::RenderFrame {
    let camera = anim_render::CameraMatrices::eval2d(None, 64.0 / 48.0).expect("camera");
    anim_render::draw_list::RenderFrame {
        scene_id: anim_core::SceneId::from_u128(1),
        revision: anim_core::Revision::FIRST,
        tick: anim_sim::SimTick(0),
        position: anim_core::FramePos::zero(),
        camera_post: None,
        items: Vec::new(),
        prop_trails: Default::default(),
        meshes: Default::default(),
        camera,
        camera_id: None,
        cut: false,
        character_rigs: Default::default(),
        cel_indices: Default::default(),
        topology_changed: false,
        quality,
    }
}

#[test]
fn render_scene_refuses_a_malformed_chain_on_the_render_path() {
    // The item-19 headline: AT HEAD render_scene ignored the chain
    // entirely (compile-red here: set_post_requests did not exist).
    let (device, queue) = gpu_device::require_gpu("post_wiring");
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

/// A frame with CONTENT, produced by the production extractor rather than typed
/// by hand. `minimal_frame`'s `items: Vec::new()` was fine for the refusal test
/// (the chain validator runs before any draw), but the success test below used it
/// too — so the "empty chain renders as before" assertion checked only that a GPU
/// call returned `Ok`, over a frame with nothing in it.
fn content_frame(
    quality: RenderQuality,
    node_count: usize,
) -> anim_render::draw_list::RenderFrame {
    use anim_render::draw_list::{extract_frame, PreviousFrameState};
    use anim_scene::snapshot::{EvaluatedNode, SceneSnapshot};

    let nodes: Vec<EvaluatedNode> = (0..node_count)
        .map(|i| EvaluatedNode {
            id: anim_core::NodeId::from_u128(
                0xfeed_0000_0000_0000_0000_0000_0000_0000_u128 + i as u128,
            ),
            parent: None,
            world_transform: anim_scene::hierarchy::IDENTITY,
            z: i as f64,
            physical_depth: None,
            cel_index: None,
            deformation: None,
            opacity: 1.0,
            visible: true,
            asset: Some(anim_core::AssetId::from_u128(1 + i as u128)),
        })
        .collect();
    let scene = SceneSnapshot {
        scene_id: anim_core::SceneId::from_u128(0x5ce0e),
        revision: anim_core::Revision::FIRST,
        position: anim_core::FramePos::new(0, anim_core::Rational::zero()).expect("frame"),
        time: anim_core::Rational::zero(),
        nodes: nodes.into(),
        cameras: Vec::new().into(),
        audio_cues: Vec::new().into(),
        simulation_inputs: Vec::new().into(),
        events: Vec::new().into(),
        character_rigs: Default::default(),
    };
    let sim = anim_sim::state::SimulationFrame {
        tick: anim_sim::SimTick(0),
        particles: Vec::new(),
        bodies: Vec::new(),
        characters: Vec::new(),
        combat: None,
        prop_trails: Default::default(),
    };
    extract_frame(&scene, &sim, &PreviousFrameState::fresh(), quality)
        .expect("the content inputs must extract cleanly")
}

#[test]
fn render_scene_empty_chain_still_succeeds_after_wiring() {
    // Regression control: the wired reader must not disturb the no-request path
    // the goldens run through. STRENGTHENED (ADR-0023 T3.goldens): it used to
    // render `items: Vec::new()` and assert only that the call returned `Ok` -
    // which a renderer that skipped every pass would also have satisfied.
    //
    // The strengthened form compares the WIRED no-request path against the
    // UNWIRED one - which is literally the claim under regression test - over a
    // frame produced by `extract_frame`, so pass logs and pixels are evidence
    // rather than an empty buffer. Note what this file's first draft got wrong:
    // it asserted `post_log.is_empty()` for an empty authored chain, and that is
    // FALSE - no requests still runs the pinned default post profile
    // (motion_blur, base_copy, bloom_bright/v/combine, tone_map, grade). A guess
    // about behaviour written as an assertion is how a check becomes a lie, and
    // the run, not the reasoning, is what caught it.
    let (device, queue) = gpu_device::require_gpu("post_wiring");
    let config = anim_render::RenderConfig {
        extent: wgpu::Extent3d { width: 64, height: 48, depth_or_array_layers: 1 },
        quality: RenderQuality::Preview,
        output_format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let drawn = content_frame(RenderQuality::Preview, 4);
    assert_eq!(
        drawn.items.len(),
        4,
        "the extractor produced nothing to draw - every comparison below would be \
         between two identical empty renders"
    );

    // (a) the unwired baseline: never touch set_post_requests at all.
    let mut baseline_renderer =
        anim_render::device::Renderer::create(&device, &queue, &config).expect("renderer");
    let baseline = baseline_renderer
        .render_scene(&device, &queue, &drawn)
        .expect("the unwired renderer renders the extracted frame");
    let baseline_pixels = baseline
        .readback_output_unpadded(&device, &queue)
        .expect("readback of the unwired render");

    // (b) the wired no-request path must be IDENTICAL to it.
    let mut wired =
        anim_render::device::Renderer::create(&device, &queue, &config).expect("renderer");
    wired.set_post_requests(&[]);
    let scene =
        wired.render_scene(&device, &queue, &drawn).expect("empty chain renders content");
    assert_eq!(
        scene.main_pass_log,
        anim_render::graph::MAIN_PASS_SEQUENCE.to_vec(),
        "the wired reader changed the executed main pass sequence"
    );
    assert_eq!(
        scene.post_log, baseline.post_log,
        "authoring NOTHING changed the post chain: unwired {:?} vs wired {:?}",
        baseline.post_log, scene.post_log
    );
    let pixels = scene
        .readback_output_unpadded(&device, &queue)
        .expect("readback of the drawn frame");
    assert_eq!(
        pixels, baseline_pixels,
        "the empty authored chain altered output pixels against the unwired path"
    );
    assert_eq!(pixels.len(), 64 * 48 * 4, "readback did not return the full output extent");

    // (c) NON-VACUITY for (b): the chain must actually be READ on this path, or
    //     "identical to the unwired renderer" would be vacuously true — which is
    //     precisely the pre-T3 defect this file was written to catch (render_scene
    //     ignored the chain entirely).
    //
    //     What this control used to be, and why it is not: the first draft asserted
    //     that authorising one Transfer changes `post_log`. Measured: it does not.
    //     `post_log` enumerates the PINNED profile's sub-passes
    //     (motion_blur, base_copy, bloom_bright/v/combine, tone_map, grade) and no
    //     authorable request adds or removes one, so the log is settings-invisible
    //     and my "obvious" control was another guess about behaviour. The refusal
    //     below is evidence instead: it can only happen if the reader consulted the
    //     authored chain during render_scene.
    let mut probe =
        anim_render::device::Renderer::create(&device, &queue, &config).expect("renderer");
    probe.set_post_requests(&[
        request(1, 0, PostEffectKind::Transfer),
        request(2, 1, PostEffectKind::Transfer),
    ]);
    let err = probe.render_scene(&device, &queue, &drawn).err().expect(
        "a two-Transfer chain must be refused by THIS render path - if the \
                 chain were ignored, the no-request equality in (b) would prove \
                 nothing about the reader being consulted",
    );
    assert!(
        matches!(err, anim_render::RenderError::InvalidGraph(_)),
        "refusal must come from the chain validator, got {err}"
    );

    // (d) and the content really reached the output: the same renderer drawing
    //     nothing must not reproduce it.
    let empty = minimal_frame(RenderQuality::Preview);
    assert!(empty.items.is_empty(), "the baseline frame must be content-free");
    let blank = wired
        .render_scene(&device, &queue, &empty)
        .expect("empty chain renders an empty frame");
    let background = blank
        .readback_output_unpadded(&device, &queue)
        .expect("readback of the empty frame");
    assert_ne!(
        pixels, background,
        "four extracted items rendered byte-identically to zero items - either the \
         draw path is dead or this assertion is not looking at the output"
    );
}
