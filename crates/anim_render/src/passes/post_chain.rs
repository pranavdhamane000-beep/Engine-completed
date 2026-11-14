//! Post-chain pass plan (spec §29, WP14).
//!
//! Resolves the AUTHORED post-effect requests (WP14 scene data) onto the
//! WP06-owned post pipeline. The tone map and the output transfer remain
//! WP06-owned: this module never adds a second tone map or transfer, and a
//! request of kind `Transfer` is validated to appear at most once (the
//! chain's own single encode).
//!
//! The plan NEVER depends on command insertion order — requests resolve by
//! the fixed `(order, id)` order via
//! [`anim_vfx::post::resolve_post_chain`].

use crate::error::{RenderError, RenderResult};
use crate::graph::{post_chain, PostPass, PostSettings};
use anim_core::FramePos;
use anim_project::schema::vfx::{PostEffectKind, PostEffectRequest};

/// The resolved WP14 post chain for a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct VfxPostChainPlan {
    /// The enabled WP14 requests in the canonical `(order, id)` order.
    pub enabled: Vec<PostEffectRequest>,
    /// The requests dropped by the documented cap.
    pub truncated: Vec<anim_project::schema::vfx::PostEffectId>,
    /// The WP06 post-pass sequence the settings resolve to.
    pub passes: Vec<PostPass>,
}

/// Map a WP14 request kind onto the WP06 post pipeline settings.
///
/// The WP14 requests are the AUTHORED data; the WP06 `PostSettings` are
/// the resolved pipeline configuration. A neutral grade or a transfer does
/// not disable the WP06 tone map — the tone map stays MANDATORY.
pub fn settings_from_requests(enabled: &[PostEffectRequest]) -> PostSettings {
    let mut settings = PostSettings::default();
    for request in enabled {
        match request.kind {
            PostEffectKind::MotionBlur => settings.motion_blur_enabled = true,
            PostEffectKind::Bloom => settings.bloom_enabled = true,
            // The tone map is WP06-owned and runs exactly once regardless
            // of the requests.
            PostEffectKind::ToneMap => settings.tone_map_enabled = true,
            PostEffectKind::NeutralGrade | PostEffectKind::Transfer => {
                settings.grade_enabled = true
            }
        }
    }
    settings
}

/// Resolve the authored requests into the WP14 post-chain plan.
///
/// Requests resolve by `(order, id)`, are capped at the documented
/// maximum, and the resulting WP06 pass sequence keeps the tone map last
/// among the HDR effects (the output transfer follows it).
pub fn resolve_vfx_post_chain(
    requests: &[PostEffectRequest],
    at: FramePos,
) -> RenderResult<VfxPostChainPlan> {
    let plan = anim_vfx::post::resolve_post_chain(requests, at);
    // Exactly one encode: a second Transfer in the ENABLED set is a
    // malformed configuration (WP06 owns the single output transfer).
    anim_vfx::post::validate_post_chain(&plan)
        .map_err(|e| RenderError::InvalidGraph(format!("invalid post chain: {e}")))?;
    let settings = settings_from_requests(&plan.enabled);
    let passes = post_chain(&settings)?;
    Ok(VfxPostChainPlan { enabled: plan.enabled, truncated: plan.truncated, passes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: u64, order: u16, kind: PostEffectKind) -> PostEffectRequest {
        PostEffectRequest {
            id: anim_project::schema::vfx::PostEffectId::from_u64(id),
            kind,
            order,
            span: (FramePos::from_f64(0.0), FramePos::from_f64(100.0)),
            parameters: Vec::new(),
        }
    }

    #[test]
    fn the_plan_is_independent_of_insertion_order() {
        let a = vec![
            request(3, 1, PostEffectKind::Bloom),
            request(1, 1, PostEffectKind::MotionBlur),
            request(2, 0, PostEffectKind::Bloom),
        ];
        let b = vec![
            request(2, 0, PostEffectKind::Bloom),
            request(1, 1, PostEffectKind::MotionBlur),
            request(3, 1, PostEffectKind::Bloom),
        ];
        let plan_a = resolve_vfx_post_chain(&a, FramePos::from_f64(10.0)).unwrap();
        let plan_b = resolve_vfx_post_chain(&b, FramePos::from_f64(10.0)).unwrap();
        assert_eq!(plan_a.enabled, plan_b.enabled);
        assert_eq!(plan_a.passes, plan_b.passes);
        assert_eq!(plan_a.enabled[0].id.0, 2);
    }

    #[test]
    fn the_requests_enable_the_matching_wg06_passes() {
        let requests = vec![
            request(1, 0, PostEffectKind::Bloom),
            request(2, 1, PostEffectKind::MotionBlur),
        ];
        let plan = resolve_vfx_post_chain(&requests, FramePos::from_f64(5.0)).unwrap();
        let settings = settings_from_requests(&plan.enabled);
        assert!(settings.bloom_enabled);
        assert!(settings.motion_blur_enabled);
        // The tone map stays mandatory.
        assert!(settings.tone_map_enabled);
    }

    #[test]
    fn the_tone_map_runs_exactly_once_and_last_before_transfer() {
        let requests = vec![
            request(1, 0, PostEffectKind::Bloom),
            request(2, 1, PostEffectKind::NeutralGrade),
            request(3, 2, PostEffectKind::Transfer),
        ];
        let plan = resolve_vfx_post_chain(&requests, FramePos::from_f64(5.0)).unwrap();
        // The WP06 sequence ends with exactly one ToneMap.
        let tone_maps = plan.passes.iter().filter(|p| **p == PostPass::ToneMap).count();
        assert_eq!(tone_maps, 1);
        assert_eq!(plan.passes.last(), Some(&PostPass::OutputTransfer));
    }

    #[test]
    fn two_transfer_requests_are_rejected() {
        let requests = vec![
            request(1, 0, PostEffectKind::Transfer),
            request(2, 1, PostEffectKind::Transfer),
        ];
        let err = resolve_vfx_post_chain(&requests, FramePos::from_f64(5.0));
        assert!(matches!(err, Err(RenderError::InvalidGraph(_))));
    }

    #[test]
    fn the_enabled_effects_are_capped() {
        let requests: Vec<PostEffectRequest> =
            (0..20).map(|i| request(i, i as u16, PostEffectKind::Bloom)).collect();
        let plan = resolve_vfx_post_chain(&requests, FramePos::from_f64(5.0)).unwrap();
        assert_eq!(plan.enabled.len(), anim_vfx::post::MAX_ENABLED_EFFECTS);
        assert_eq!(plan.truncated.len(), 20 - anim_vfx::post::MAX_ENABLED_EFFECTS);
    }
}
