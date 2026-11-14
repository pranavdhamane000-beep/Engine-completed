//! WP14 post-chain render validation (spec §29 Validation).
//!
//! "Post order must equal canonical plan regardless of command insertion
//! order." The tests exercise the render-side mapping of authored WP14
//! requests onto the WP06-owned post pipeline.

use anim_core::FramePos;
use anim_project::schema::vfx::{PostEffectId, PostEffectKind, PostEffectRequest};
use anim_render::graph::{PostPass, PostSettings};
use anim_render::{resolve_vfx_post_chain, settings_from_requests};

fn frame(t: f64) -> FramePos {
    FramePos::from_f64(t)
}

fn request(id: u64, order: u16, kind: PostEffectKind) -> PostEffectRequest {
    PostEffectRequest {
        id: PostEffectId::from_u64(id),
        kind,
        order,
        span: (frame(0.0), frame(100.0)),
        parameters: Vec::new(),
    }
}

#[test]
fn the_render_plan_is_canonical_regardless_of_insertion_order() {
    let a = vec![
        request(3, 2, PostEffectKind::Bloom),
        request(1, 1, PostEffectKind::MotionBlur),
        request(2, 0, PostEffectKind::Bloom),
    ];
    let b = vec![
        request(2, 0, PostEffectKind::Bloom),
        request(1, 1, PostEffectKind::MotionBlur),
        request(3, 2, PostEffectKind::Bloom),
    ];
    let plan_a = resolve_vfx_post_chain(&a, frame(10.0)).unwrap();
    let plan_b = resolve_vfx_post_chain(&b, frame(10.0)).unwrap();
    assert_eq!(plan_a, plan_b);
}

#[test]
fn the_resolved_passes_match_the_wp06_sequence() {
    let requests = vec![
        request(1, 0, PostEffectKind::MotionBlur),
        request(2, 1, PostEffectKind::Bloom),
        request(3, 2, PostEffectKind::NeutralGrade),
    ];
    let plan = resolve_vfx_post_chain(&requests, frame(5.0)).unwrap();

    // The WP06 sequence order: DepthAware (if enabled) < MotionBlur <
    // Bloom < ToneMap < Grade < OutputTransfer.
    let positions: Vec<usize> = plan
        .passes
        .iter()
        .map(|p| match p {
            PostPass::DepthAware => 0,
            PostPass::MotionBlur => 1,
            PostPass::Bloom => 2,
            PostPass::ToneMap => 3,
            PostPass::Grade => 4,
            PostPass::OutputTransfer => 5,
        })
        .collect();
    let mut sorted = positions.clone();
    sorted.sort();
    assert_eq!(positions, sorted, "the passes must follow the WP06 order");
    // The tone map runs exactly once, before the output transfer.
    assert_eq!(plan.passes.iter().filter(|p| **p == PostPass::ToneMap).count(), 1);
    assert_eq!(plan.passes.last(), Some(&PostPass::OutputTransfer));
}

#[test]
fn the_authored_requests_drive_the_wp06_settings() {
    let defaults = PostSettings::default();
    let requests = vec![
        request(1, 0, PostEffectKind::Bloom),
        request(2, 1, PostEffectKind::NeutralGrade),
    ];
    let settings = settings_from_requests(&requests);
    assert!(settings.bloom_enabled);
    assert!(settings.grade_enabled);
    // The tone map is WP06-owned and stays mandatory.
    assert!(settings.tone_map_enabled);
    // Motion blur is untouched: the requests never DISABLE a WP06 effect.
    assert_eq!(settings.motion_blur_enabled, defaults.motion_blur_enabled);
}

#[test]
fn two_transfer_requests_are_rejected_before_render() {
    let requests = vec![
        request(1, 0, PostEffectKind::Transfer),
        request(2, 1, PostEffectKind::Transfer),
    ];
    let err = resolve_vfx_post_chain(&requests, frame(5.0));
    assert!(err.is_err(), "the chain may contain at most one transfer");
}

#[test]
fn the_cap_truncates_later_requests() {
    let requests: Vec<PostEffectRequest> =
        (0..10).map(|i| request(i, i as u16, PostEffectKind::Bloom)).collect();
    let plan = resolve_vfx_post_chain(&requests, frame(1.0)).unwrap();
    assert_eq!(plan.enabled.len(), anim_vfx::post::MAX_ENABLED_EFFECTS);
    assert_eq!(plan.truncated.len(), 2);
}

#[test]
fn an_inactive_span_is_excluded_from_the_plan() {
    let requests = vec![PostEffectRequest {
        id: PostEffectId::from_u64(1),
        kind: PostEffectKind::Bloom,
        order: 0,
        span: (frame(0.0), frame(10.0)),
        parameters: Vec::new(),
    }];
    let plan = resolve_vfx_post_chain(&requests, frame(50.0)).unwrap();
    assert!(plan.enabled.is_empty());
    // With nothing enabled the WP06 pipeline still runs its mandatory
    // tone map + transfer.
    assert_eq!(plan.passes.last(), Some(&PostPass::OutputTransfer));
}

#[test]
fn the_plan_composes_with_the_wp06_frame_plan() {
    let requests = vec![
        request(1, 0, PostEffectKind::Bloom),
        request(2, 1, PostEffectKind::MotionBlur),
    ];
    let plan = resolve_vfx_post_chain(&requests, frame(5.0)).unwrap();
    let settings = settings_from_requests(&plan.enabled);
    let frame_plan = anim_render::plan_frame(&settings).unwrap();
    // The frame plan's post chain equals the VFX-resolved passes.
    assert_eq!(frame_plan.post, plan.passes);
    // And the WP06 defaults agree with the resolved settings.
    assert!(PostSettings::default().tone_map_enabled);
}
