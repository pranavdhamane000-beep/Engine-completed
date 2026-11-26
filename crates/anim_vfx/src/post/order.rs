//! Post chain resolution (spec §29 Post chain).
//!
//! Requests are resolved by the fixed `(order, id)` order, the enabled
//! effects are capped at the documented maximum, and the plan never depends
//! on command insertion order.

use crate::error::{VfxError, VfxResult};
use anim_core::FramePos;
use anim_project::schema::vfx::{PostEffectId, PostEffectKind, PostEffectRequest};
use serde::{Deserialize, Serialize};

/// The maximum number of simultaneously enabled post effects.
pub const MAX_ENABLED_EFFECTS: usize = anim_project::schema::vfx::MAX_ENABLED_POST_EFFECTS;

/// The resolved post chain plan for a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostChainPlan {
    /// The enabled effects, in the canonical `(order, id)` order.
    pub enabled: Vec<PostEffectRequest>,
    /// The effects that were dropped by the cap.
    pub truncated: Vec<PostEffectId>,
}

impl PostChainPlan {
    /// The number of enabled effects.
    pub fn len(&self) -> usize {
        self.enabled.len()
    }

    pub fn is_empty(&self) -> bool {
        self.enabled.is_empty()
    }
}

/// Resolve the post chain for a frame.
///
/// The requests are sorted by `(order, id)` — the canonical plan does NOT
/// depend on the order the commands were issued in. The first
/// `MAX_ENABLED_EFFECTS` requests are enabled; the rest are reported as
/// truncated.
pub fn resolve_post_chain(requests: &[PostEffectRequest], at: FramePos) -> PostChainPlan {
    let mut active: Vec<PostEffectRequest> =
        requests.iter().filter(|r| at >= r.span.0 && at < r.span.1).cloned().collect();
    active.sort_by_key(|r| (r.order, r.id.0));

    let mut enabled = Vec::new();
    let mut truncated = Vec::new();
    for (i, request) in active.into_iter().enumerate() {
        if i < MAX_ENABLED_EFFECTS {
            enabled.push(request);
        } else {
            truncated.push(request.id);
        }
    }
    PostChainPlan { enabled, truncated }
}

/// Validate that the plan has exactly one transfer step.
///
/// The transfer (encode) is WP06-owned and must happen exactly once — the
/// post chain never adds a second one.
pub fn validate_post_chain(plan: &PostChainPlan) -> VfxResult<()> {
    let transfers =
        plan.enabled.iter().filter(|r| r.kind == PostEffectKind::Transfer).count();
    if transfers > 1 {
        return Err(VfxError::InvalidPostEffectOrder(format!(
            "the post chain may contain at most one transfer step, found {transfers}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: u64, order: u16, kind: PostEffectKind) -> PostEffectRequest {
        PostEffectRequest {
            id: PostEffectId::from_u64(id),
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
            request(1, 1, PostEffectKind::Bloom),
            request(2, 0, PostEffectKind::MotionBlur),
        ];
        let b = vec![
            request(2, 0, PostEffectKind::MotionBlur),
            request(1, 1, PostEffectKind::Bloom),
            request(3, 1, PostEffectKind::Bloom),
        ];
        let plan_a = resolve_post_chain(&a, FramePos::from_f64(10.0));
        let plan_b = resolve_post_chain(&b, FramePos::from_f64(10.0));
        assert_eq!(plan_a, plan_b);
        assert_eq!(plan_a.enabled[0].id, PostEffectId::from_u64(2));
        assert_eq!(plan_a.enabled[1].id, PostEffectId::from_u64(1));
        assert_eq!(plan_a.enabled[2].id, PostEffectId::from_u64(3));
    }

    #[test]
    fn the_enabled_effects_are_capped() {
        let requests: Vec<PostEffectRequest> =
            (0..20).map(|i| request(i, i as u16, PostEffectKind::Bloom)).collect();
        let plan = resolve_post_chain(&requests, FramePos::from_f64(1.0));
        assert_eq!(plan.len(), MAX_ENABLED_EFFECTS);
        assert_eq!(plan.truncated.len(), 20 - MAX_ENABLED_EFFECTS);
    }

    #[test]
    fn an_inactive_request_is_excluded() {
        let requests = vec![PostEffectRequest {
            id: PostEffectId::from_u64(1),
            kind: PostEffectKind::Bloom,
            order: 0,
            span: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
            parameters: Vec::new(),
        }];
        let plan = resolve_post_chain(&requests, FramePos::from_f64(20.0));
        assert!(plan.is_empty());
    }

    #[test]
    fn consecutive_large_frame_positions_remain_distinct() {
        let at = |frame| FramePos::new(frame, anim_core::Rational::zero()).unwrap();
        let start = at(1_i64 << 53);
        let end = at((1_i64 << 53) + 1);
        assert_eq!(start.to_f64(), end.to_f64());
        let mut effect = request(1, 0, PostEffectKind::Bloom);
        effect.span = (start, end);
        assert_eq!(
            resolve_post_chain(std::slice::from_ref(&effect), start).enabled.len(),
            1
        );
        assert!(resolve_post_chain(&[effect], end).is_empty());
    }

    #[test]
    fn two_transfer_steps_are_rejected() {
        let plan = PostChainPlan {
            enabled: vec![
                request(1, 0, PostEffectKind::Transfer),
                request(2, 1, PostEffectKind::Transfer),
            ],
            truncated: Vec::new(),
        };
        assert!(validate_post_chain(&plan).is_err());
    }

    #[test]
    fn a_single_transfer_step_is_valid() {
        let plan = PostChainPlan {
            enabled: vec![
                request(1, 0, PostEffectKind::Bloom),
                request(2, 1, PostEffectKind::Transfer),
            ],
            truncated: Vec::new(),
        };
        assert!(validate_post_chain(&plan).is_ok());
    }
}
