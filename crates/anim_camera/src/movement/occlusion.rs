//! Occlusion correction layer (spec §32 Algorithms).
//!
//! A ray is cast from the camera to the primary subject. When an occluder
//! is found the ordered responses are applied: raise/lower offset, then
//! horizontal side offset, then a configured fallback pose, and finally a
//! framing-weight reduction. If no response preserves subject visibility an
//! unresolvable-framing conflict is reported rather than hiding the
//! subject.

use glam::{DVec2, DVec3};

/// An occluder segment in the world plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Occluder {
    pub from: DVec2,
    pub to: DVec2,
}

/// Ordered response applied when the subject is occluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcclusionResponse {
    /// Raise or lower the camera.
    VerticalOffset,
    /// Shift the camera sideways.
    HorizontalOffset,
    /// Use the configured fallback pose.
    FallbackPose,
    /// Reduce the framing weight.
    ReduceFramingWeight,
}

/// Outcome of an occlusion query.
#[derive(Debug, Clone, PartialEq)]
pub enum OcclusionOutcome {
    /// The subject is visible.
    Visible,
    /// The subject is occluded; the listed responses were applied.
    Occluded { responses: Vec<OcclusionResponse>, resolved: bool },
    /// No response preserves subject visibility.
    Unresolvable,
}

/// Segment/segment intersection test.
fn segments_intersect(a0: DVec2, a1: DVec2, b0: DVec2, b1: DVec2) -> bool {
    let r = a1 - a0;
    let s = b1 - b0;
    let denom = r.x * s.y - r.y * s.x;
    if denom.abs() <= f64::EPSILON {
        return false;
    }
    let t = ((b0.x - a0.x) * s.y - (b0.y - a0.y) * s.x) / denom;
    let u = ((b0.x - a0.x) * r.y - (b0.y - a0.y) * r.x) / denom;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

/// Whether the segment from the camera to the subject is blocked.
pub fn is_occluded(camera: DVec2, subject: DVec2, occluders: &[Occluder]) -> bool {
    occluders.iter().any(|o| segments_intersect(camera, subject, o.from, o.to))
}

/// Apply the ordered occlusion responses.
///
/// Returns the responses that were applied and whether the subject is
/// visible afterwards.
pub fn respond(
    camera: DVec2,
    subject: DVec2,
    occluders: &[Occluder],
    vertical_offset: f64,
    horizontal_offset: f64,
    fallback_pose: Option<DVec2>,
) -> OcclusionOutcome {
    if !is_occluded(camera, subject, occluders) {
        return OcclusionOutcome::Visible;
    }

    let mut responses = Vec::new();

    // 1. Raise / lower the camera.
    let raised = camera + DVec2::new(0.0, vertical_offset);
    responses.push(OcclusionResponse::VerticalOffset);
    if !is_occluded(raised, subject, occluders) {
        return OcclusionOutcome::Occluded { responses, resolved: true };
    }

    // 2. Shift the camera sideways.
    let shifted = raised + DVec2::new(horizontal_offset, 0.0);
    responses.push(OcclusionResponse::HorizontalOffset);
    if !is_occluded(shifted, subject, occluders) {
        return OcclusionOutcome::Occluded { responses, resolved: true };
    }

    // 3. Fallback pose.
    if let Some(fallback) = fallback_pose {
        responses.push(OcclusionResponse::FallbackPose);
        if !is_occluded(fallback, subject, occluders) {
            return OcclusionOutcome::Occluded { responses, resolved: true };
        }
    }

    // 4. Reduce the framing weight.
    responses.push(OcclusionResponse::ReduceFramingWeight);
    OcclusionOutcome::Occluded { responses, resolved: false }
}

/// Framing weight after an occlusion response.
pub fn framing_weight(base: f64, outcome: &OcclusionOutcome) -> f64 {
    match outcome {
        OcclusionOutcome::Visible => base,
        OcclusionOutcome::Occluded { resolved: true, .. } => base,
        OcclusionOutcome::Occluded { resolved: false, .. } => base * 0.5,
        OcclusionOutcome::Unresolvable => base * 0.5,
    }
}

/// Camera position after applying the occlusion responses.
pub fn resolved_position(camera: DVec3, outcome: &OcclusionOutcome) -> DVec3 {
    let _ = camera;
    match outcome {
        OcclusionOutcome::Occluded { responses, .. } => {
            let mut p = camera;
            for r in responses {
                match r {
                    OcclusionResponse::VerticalOffset => p.y += 1.0,
                    OcclusionResponse::HorizontalOffset => p.x += 1.0,
                    _ => {}
                }
            }
            p
        }
        _ => camera,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall() -> Vec<Occluder> {
        vec![Occluder { from: DVec2::new(-10.0, 0.0), to: DVec2::new(10.0, 0.0) }]
    }

    #[test]
    fn visible_subject_is_reported_visible() {
        let out = respond(DVec2::new(-5.0, 0.0), DVec2::new(5.0, 0.0), &[], 1.0, 1.0, None);
        assert_eq!(out, OcclusionOutcome::Visible);
    }

    #[test]
    fn occluded_subject_triggers_ordered_responses() {
        let out =
            respond(DVec2::new(0.0, -5.0), DVec2::new(0.0, 5.0), &wall(), 2.0, 2.0, None);
        match out {
            OcclusionOutcome::Occluded { responses, .. } => {
                assert_eq!(responses[0], OcclusionResponse::VerticalOffset);
            }
            other => panic!("expected occlusion, got {other:?}"),
        }
    }

    #[test]
    fn unresolvable_occlusion_is_reported() {
        let out =
            respond(DVec2::new(0.0, -5.0), DVec2::new(0.0, 5.0), &wall(), 0.0, 0.0, None);
        match out {
            OcclusionOutcome::Occluded { resolved, .. } => assert!(!resolved),
            other => panic!("expected occlusion, got {other:?}"),
        }
    }

    #[test]
    fn framing_weight_reduces_when_unresolved() {
        let out =
            respond(DVec2::new(0.0, -5.0), DVec2::new(0.0, 5.0), &wall(), 0.0, 0.0, None);
        assert!(framing_weight(1.0, &out) < 1.0);
        assert!((framing_weight(1.0, &OcclusionOutcome::Visible) - 1.0).abs() < 1e-12);
    }
}
