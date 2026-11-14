//! Post effect ordering (spec §27 Data structures).
//!
//! Ordered HDR post effects: motion blur, bloom, tone map, neutral grade,
//! manual-or-hardware transfer. Exactly one encode per frame.

use serde::{Deserialize, Serialize};

/// Post effect specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostEffectSpec {
    pub motion_blur_steps: u32,
    pub bloom_threshold: f64,
    pub bloom_strength: f64,
    pub tone_map: ToneMap,
    pub transfer_manual: bool,
}

/// Tone map variants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToneMap {
    #[default]
    Reinhard,
    ACES,
    None,
}

/// Post effect execution order (pinned).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostEffectOrder {
    pub steps: Vec<PostEffectStep>,
}

impl Default for PostEffectOrder {
    fn default() -> Self {
        Self {
            steps: vec![
                PostEffectStep::MotionBlur,
                PostEffectStep::Bloom,
                PostEffectStep::ToneMap,
                PostEffectStep::NeutralGrade,
                PostEffectStep::Transfer,
            ],
        }
    }
}

/// Individual post effect step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostEffectStep {
    MotionBlur,
    Bloom,
    ToneMap,
    NeutralGrade,
    Transfer,
}

/// Validate post effect order — exactly one transfer/encode.
pub fn validate_post_effect_order(order: &PostEffectOrder) -> crate::error::VfxResult<()> {
    let transfer_count =
        order.steps.iter().filter(|s| matches!(s, PostEffectStep::Transfer)).count();
    if transfer_count != 1 {
        return Err(crate::error::VfxError::InvalidPostEffectOrder(format!(
            "expected exactly 1 transfer step, found {transfer_count}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_post_effect_order_is_valid() {
        let order = PostEffectOrder::default();
        assert!(validate_post_effect_order(&order).is_ok());
        assert_eq!(order.steps.len(), 5);
    }

    #[test]
    fn post_effect_order_rejects_no_transfer() {
        let order = PostEffectOrder {
            steps: vec![PostEffectStep::MotionBlur, PostEffectStep::Bloom],
        };
        assert!(validate_post_effect_order(&order).is_err());
    }

    #[test]
    fn post_effect_order_rejects_multiple_transfers() {
        let order = PostEffectOrder {
            steps: vec![
                PostEffectStep::Transfer,
                PostEffectStep::ToneMap,
                PostEffectStep::Transfer,
            ],
        };
        assert!(validate_post_effect_order(&order).is_err());
    }
}
