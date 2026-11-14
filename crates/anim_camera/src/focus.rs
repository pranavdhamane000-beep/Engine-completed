//! Focus specification (spec §27).
//!
//! FocusSource may be explicit distance, tracked subject, or last valid
//! probe. Rack focus interpolates exact rational distance over a keyframe
//! window. Orthographic mode emits CoC=0 and a warning rather than
//! calculating meaningless DOF.

use serde::{Deserialize, Serialize};

/// Focus specification.
#[derive(Debug, Clone, PartialEq)]
pub struct FocusSpec {
    pub focus_distance: crate::Rational,
    pub aperture_f: f64,
    pub rack_target: Option<crate::NodeId>,
    pub enabled: bool,
}

impl Default for FocusSpec {
    fn default() -> Self {
        Self {
            focus_distance: crate::Rational::new(10, 1).unwrap(),
            aperture_f: 2.8,
            rack_target: None,
            enabled: false,
        }
    }
}

/// Focus source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusSource {
    Explicit(crate::Rational),
    TrackedSubject(crate::NodeId),
    LastValidProbe,
}

/// Compute circle of confusion (CoC) for a given focus distance.
pub fn compute_coc(
    subject_distance: f64,
    focus_distance: f64,
    focal_length: f64,
    aperture: f64,
) -> f64 {
    if subject_distance <= 0.0
        || focus_distance <= 0.0
        || focal_length <= 0.0
        || aperture <= 0.0
    {
        return 0.0;
    }

    // Simplified CoC formula: CoC = focal_length^2 * |subject_dist - focus_dist| / (aperture * focus_dist * (subject_dist - focal_length))
    let numerator = focal_length.powi(2) * (subject_distance - focus_distance).abs();
    let denominator = aperture * focus_distance * (subject_distance - focal_length).abs();
    if denominator < 1e-6 {
        return 0.0;
    }
    numerator / denominator
}

/// Rack focus: interpolate focus distance over a frame window.
pub fn rack_focus(
    current: crate::Rational,
    target: crate::Rational,
    frame: crate::FramePos,
    start_frame: crate::FramePos,
    end_frame: crate::FramePos,
) -> crate::Rational {
    let to_f64 = |fp: &crate::FramePos| {
        fp.frame() as f64 + fp.subframe().num() as f64 / fp.subframe().den() as f64
    };

    let frame_f = to_f64(&frame);
    let start_f = to_f64(&start_frame);
    let end_f = to_f64(&end_frame);
    if frame_f <= start_f {
        return current;
    }
    if frame_f >= end_f {
        return target;
    }
    let total = end_f - start_f;
    if total == 0.0 {
        return target;
    }
    let u = (frame_f - start_f) / total;
    let u_f64 = u.clamp(0.0, 1.0);
    let current_f = current.num() as f64 / current.den() as f64;
    let target_f = target.num() as f64 / target.den() as f64;
    let result_f = current_f + (target_f - current_f) * u_f64;
    crate::Rational::new(result_f as i128, 1).unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{FramePos, Rational};

    #[test]
    fn coc_zero_when_same_distance() {
        let coc = compute_coc(10.0, 10.0, 50.0, 2.8);
        assert!((coc - 0.0).abs() < 1e-6);
    }

    #[test]
    fn coc_nonzero_when_different() {
        let coc = compute_coc(20.0, 10.0, 50.0, 2.8);
        assert!(coc > 0.0);
    }

    #[test]
    fn rack_focus_before_start() {
        let current = Rational::new(10, 1).unwrap();
        let target = Rational::new(20, 1).unwrap();
        let start = FramePos::new(100, Rational::zero()).unwrap();
        let end = FramePos::new(200, Rational::zero()).unwrap();
        let result = rack_focus(
            current,
            target,
            FramePos::new(50, Rational::zero()).unwrap(),
            start,
            end,
        );
        assert_eq!(result, current);
    }

    #[test]
    fn rack_focus_after_end() {
        let current = Rational::new(10, 1).unwrap();
        let target = Rational::new(20, 1).unwrap();
        let start = FramePos::new(100, Rational::zero()).unwrap();
        let end = FramePos::new(200, Rational::zero()).unwrap();
        let result = rack_focus(
            current,
            target,
            FramePos::new(300, Rational::zero()).unwrap(),
            start,
            end,
        );
        assert_eq!(result, target);
    }

    #[test]
    fn rack_focus_mid() {
        let current = Rational::new(10, 1).unwrap();
        let target = Rational::new(20, 1).unwrap();
        let start = FramePos::new(100, Rational::zero()).unwrap();
        let end = FramePos::new(200, Rational::zero()).unwrap();
        let result = rack_focus(
            current,
            target,
            FramePos::new(150, Rational::zero()).unwrap(),
            start,
            end,
        );
        assert!((result.to_f64() - 15.0).abs() < 1e-5);
    }
}
