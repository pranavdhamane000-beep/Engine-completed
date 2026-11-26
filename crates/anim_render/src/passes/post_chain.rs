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
///
/// LOSSY BY DESIGN (kind→bool projection): `request.parameters` are
/// discarded with no way to report - which is precisely why this is
/// NOT the render-time reader. Call
/// [`resolve_render_post_settings`] (ADR-0022 item 19), which refuses
/// authored numeric parameters typed before using this mapping.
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

/// THE render-time reader for the post chain (ADR-0022 item 19).
///
/// Before this function existed, `render_scene` consulted neither the
/// WP14 authored requests nor `RenderFrame.quality`: malformed chains
/// (two Transfers), capped effects, authored numeric parameters and
/// the Export-vs-Preview contract were all invisible to pixels, and
/// the renderer always executed the hardcoded default. This resolver
/// is what `render_scene` now calls, so the authored data path is
/// LIVE end to end:
///
/// * the requests active at `at` resolve through
///   [`resolve_vfx_post_chain`] (order/cap/transfer validation runs
///   on the render path, typed refusals propagate);
/// * a resolved request carrying NON-EMPTY numeric `parameters` is
///   refused with [`RenderError::Unsupported`] - the v1 settings model
///   is booleans-only and the numeric profile is pinned by
///   §15.7/`graph::PINNED_POST_PROFILE`; silently dropping authored
///   values was the exact defect class this pass repairs;
/// * §15.8 "quality is never silently lowered": Export frames must
///   resolve to the FIXED profile; a chain that would run a different
///   pass set under Export is refused typed. Preview resolves the
///   same way in v1 - a future preview downgrade is an explicit
///   versioned feature landing HERE, never an accident of unwiring.
pub fn resolve_render_post_settings(
    quality: crate::RenderQuality,
    requests: &[PostEffectRequest],
    at: FramePos,
) -> RenderResult<PostSettings> {
    let plan = resolve_vfx_post_chain(requests, at)?;
    for request in &plan.enabled {
        if !request.parameters.is_empty() {
            return Err(RenderError::Unsupported(format!(
                "post effect {:?} authors {} numeric parameter(s) \
                 ({:?}); the v1 post model consumes KINDS only - the numeric \
                 profile is pinned by graph::PINNED_POST_PROFILE and authored \
                 values would be silently dropped",
                request.kind,
                request.parameters.len(),
                request.parameters
            )));
        }
    }
    let settings = settings_from_requests(&plan.enabled);
    if quality == crate::RenderQuality::Export && settings != PostSettings::default() {
        return Err(RenderError::InvalidGraph(format!(
            "export quality received a post chain resolving to {settings:?}, \
             not the fixed profile - quality is never silently lowered (§15.8)"
        )));
    }
    Ok(settings)
}

/// A typed shutter replaces the pinned blur when the camera owns that channel.
pub(crate) struct CameraPostPlan {
    pub focus: Option<(f32, f32)>, // aperture gain, positive focal distance
    pub shutter_fraction: Option<f32>,
    pub use_pinned_motion: bool,
}

impl CameraPostPlan {
    pub fn geometry_needed(&self) -> bool {
        self.focus.is_some() || self.shutter_fraction.is_some()
    }
}

pub(crate) fn resolve_camera_post(
    settings: PostSettings,
    quality: crate::RenderQuality,
    sample: Option<crate::CameraPostSample>,
    history_valid: bool,
) -> RenderResult<CameraPostPlan> {
    use anim_core::camera_optics::CameraPostQuality;
    let mut plan = CameraPostPlan {
        focus: None,
        shutter_fraction: None,
        use_pinned_motion: settings.motion_blur_enabled,
    };
    let Some(sample) = sample else { return Ok(plan) };
    let invalid = || RenderError::InvalidGraph("invalid typed camera optics".into());
    if !sample.positive_depth_row.is_finite()
        || sample.positive_depth_row.truncate().length_squared() <= f32::EPSILON
    {
        return Err(invalid());
    }
    let budget = quality.camera_post_quality();
    if let Some(focus) = sample.optics.focus {
        let (gain, distance) = (focus.aperture_gain as f32, focus.distance as f32);
        if !gain.is_finite()
            || !distance.is_finite()
            || focus.aperture_gain < 0.0
            || distance <= 0.0
        {
            return Err(invalid());
        }
        if gain > 0.0 && budget == CameraPostQuality::Full {
            plan.focus = Some((gain, distance));
        }
    }
    if let Some(degrees) = sample.optics.shutter_degrees {
        if !(0.0..=360.0).contains(&degrees) {
            return Err(invalid());
        }
        plan.use_pinned_motion = false;
        if degrees > 0.0
            && settings.motion_blur_enabled
            && history_valid
            && sample.optics.motion_history_valid
            && budget != CameraPostQuality::Disabled
        {
            plan.shutter_fraction = Some((degrees / 360.0) as f32);
        }
    }
    Ok(plan)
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
