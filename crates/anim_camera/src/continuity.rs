//! Continuity rules (spec §27).
//!
//! Define the axis of action from two subject anchors or authored points.
//! Classify camera side relative to this axis. Crossing generates one event
//! per crossing. Report or apply an authored automatic fix only through a
//! subsequent command; do not mutate other shots implicitly.

use serde::{Deserialize, Serialize};

/// Continuity rule result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContinuityRuleResult {
    pub axis_crossing: bool,
    pub screen_direction_preserved: bool,
    pub recommended_action: ContinuityAction,
}

/// Continuity action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContinuityAction {
    None,
    NeutralCut,
    ReverseAngle,
    UserOverride,
}

/// Evaluate continuity between two camera positions relative to an axis.
pub fn evaluate_continuity(
    axis_point_a: glam::Vec2,
    axis_point_b: glam::Vec2,
    camera_a: glam::Vec2,
    camera_b: glam::Vec2,
) -> ContinuityRuleResult {
    let axis = axis_point_b - axis_point_a;
    let axis_len = axis.length();
    if axis_len < 1e-6 {
        return ContinuityRuleResult {
            axis_crossing: false,
            screen_direction_preserved: true,
            recommended_action: ContinuityAction::None,
        };
    }
    let axis_normalized = axis / axis_len;

    let cross_a = axis_normalized.x * (camera_a.y - axis_point_a.y)
        - axis_normalized.y * (camera_a.x - axis_point_a.x);
    let cross_b = axis_normalized.x * (camera_b.y - axis_point_a.y)
        - axis_normalized.y * (camera_b.x - axis_point_a.x);

    let crossing = cross_a * cross_b < 0.0;
    let action =
        if crossing { ContinuityAction::NeutralCut } else { ContinuityAction::None };

    ContinuityRuleResult {
        axis_crossing: crossing,
        screen_direction_preserved: !crossing,
        recommended_action: action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuity_no_crossing() {
        let result = evaluate_continuity(
            glam::Vec2::new(0.0, 0.0),   // axis point A
            glam::Vec2::new(10.0, 0.0),  // axis point B
            glam::Vec2::new(-5.0, 0.0),  // camera A on left
            glam::Vec2::new(-10.0, 0.0), // camera B on left (same side)
        );
        assert!(!result.axis_crossing);
        assert!(result.screen_direction_preserved);
        assert_eq!(result.recommended_action, ContinuityAction::None);
    }

    #[test]
    fn continuity_crossing() {
        let result = evaluate_continuity(
            glam::Vec2::new(0.0, 0.0),  // axis point A
            glam::Vec2::new(10.0, 0.0), // axis point B
            glam::Vec2::new(-5.0, 1.0), // camera A above axis
            glam::Vec2::new(5.0, -1.0), // camera B below axis (crossed)
        );
        assert!(result.axis_crossing);
        assert!(!result.screen_direction_preserved);
        assert_eq!(result.recommended_action, ContinuityAction::NeutralCut);
    }
}
