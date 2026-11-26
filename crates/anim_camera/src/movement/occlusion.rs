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
    Occluded { responses: Vec<OcclusionResponse>, resolved: bool, position: DVec2 },
    /// No response preserves subject visibility.
    Unresolvable,
}

/// Segment/segment intersection test.
fn segments_intersect(a0: DVec2, a1: DVec2, b0: DVec2, b1: DVec2) -> bool {
    let side = |start: DVec2, end: DVec2, point: DVec2| {
        let a = end - start;
        let b = point - start;
        let cross = a.perp_dot(b);
        let roundoff = 8.0 * f64::EPSILON * ((a.x * b.y).abs() + (a.y * b.x).abs());
        if cross > roundoff {
            1
        } else if cross < -roundoff {
            -1
        } else {
            0
        }
    };
    let contains = |a: DVec2, b: DVec2, p: DVec2| {
        let low = a.min(b);
        let high = a.max(b);
        low.cmple(p).all() && high.cmpge(p).all()
    };
    let (ab0, ab1) = (side(a0, a1, b0), side(a0, a1, b1));
    let (ba0, ba1) = (side(b0, b1, a0), side(b0, b1, a1));
    (ab0 * ab1 < 0 && ba0 * ba1 < 0)
        || (ab0 == 0 && contains(a0, a1, b0))
        || (ab1 == 0 && contains(a0, a1, b1))
        || (ba0 == 0 && contains(b0, b1, a0))
        || (ba1 == 0 && contains(b0, b1, a1))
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
        return OcclusionOutcome::Occluded { responses, resolved: true, position: raised };
    }

    // 2. Shift the camera sideways.
    let shifted = raised + DVec2::new(horizontal_offset, 0.0);
    responses.push(OcclusionResponse::HorizontalOffset);
    if !is_occluded(shifted, subject, occluders) {
        return OcclusionOutcome::Occluded { responses, resolved: true, position: shifted };
    }

    // 3. Fallback pose.
    if let Some(fallback) = fallback_pose {
        responses.push(OcclusionResponse::FallbackPose);
        if !is_occluded(fallback, subject, occluders) {
            return OcclusionOutcome::Occluded {
                responses,
                resolved: true,
                position: fallback,
            };
        }
    }

    // 4. Reduce the framing weight.
    responses.push(OcclusionResponse::ReduceFramingWeight);
    OcclusionOutcome::Occluded { responses, resolved: false, position: camera }
}

/// Framing weight after an occlusion response.
pub fn framing_weight(base: f64, outcome: &OcclusionOutcome) -> f64 {
    match outcome {
        OcclusionOutcome::Visible => base,
        OcclusionOutcome::Occluded { resolved: true, .. } => base,
        OcclusionOutcome::Occluded { resolved: false, .. }
        | OcclusionOutcome::Unresolvable => 0.0,
    }
}

/// Camera position after applying the occlusion responses.
pub fn resolved_position(camera: DVec3, outcome: &OcclusionOutcome) -> DVec3 {
    match outcome {
        OcclusionOutcome::Occluded { resolved: true, position, .. } => {
            position.extend(camera.z)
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
