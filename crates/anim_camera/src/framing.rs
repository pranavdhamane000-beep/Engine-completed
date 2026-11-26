//! Framing specification and solver (spec §27).
//!
//! Framing solver: given subject bounds, target screen center and target
//! screen size, calculate required camera distance and lateral offsets.
//! Solve dolly/truck/pedestal first, then angular pan/tilt only if allowed.
//! Clamp to authored min/max bounds. If no feasible pose exists, report
//! residual and return the nearest valid pose; never silently violate a
//! hard constraint.

use serde::{Deserialize, Serialize};

/// Framing specification.
#[derive(Debug, Clone, PartialEq)]
pub struct FramingSpec {
    pub target_center: glam::Vec2,
    pub target_screen_size: f64,
    pub margin: f64,
    pub enabled: bool,
}

impl Default for FramingSpec {
    fn default() -> Self {
        Self {
            target_center: glam::Vec2::ZERO,
            target_screen_size: 0.5,
            margin: 0.1,
            enabled: false,
        }
    }
}

/// Framing solution: required camera distance and lateral offsets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FramingSolution {
    pub distance: f64,
    pub truck_offset: f64,
    pub pedestal_offset: f64,
    pub pan_angle: f64,
    pub tilt_angle: f64,
    pub feasible: bool,
    pub residual: f64,
}

impl Default for FramingSolution {
    fn default() -> Self {
        Self {
            distance: 0.0,
            truck_offset: 0.0,
            pedestal_offset: 0.0,
            pan_angle: 0.0,
            tilt_angle: 0.0,
            feasible: false,
            residual: 0.0,
        }
    }
}

/// Relative tolerance for the framing feasibility decision: distances
/// closer than this are the same number (ADR-0022 T2.d item 16, the
/// pre-fix code compared f64 with `==`).
pub const FRAMING_FEASIBILITY_TOLERANCE: f64 = 1e-9;

pub(crate) struct PlannedFit {
    pub depth: f64,
    pub ortho_height: f64,
}

/// Fit all eight world bounds corners in eye space. Depth is the distance
/// along world Z, so the planner can apply its authored Z clamp directly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_planned_bounds(
    min: glam::DVec3,
    max: glam::DVec3,
    center: glam::DVec3,
    orientation: glam::DQuat,
    ray: glam::DVec3,
    aspect: f64,
    vertical_fov: f64,
    padding: f64,
    near: f64,
    projection: anim_project::schema::camera::ProjectionMode,
) -> PlannedFit {
    let mut distance: f64 = 0.0;
    let mut half_height: f64 = 0.0;
    let tangent = (vertical_fov.to_radians() * 0.5).tan();
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let eye = orientation.conjugate() * (glam::DVec3::new(x, y, z) - center);
                let half_extent = eye.y.abs().max(eye.x.abs() / aspect) * padding;
                half_height = half_height.max(half_extent);
                let required = if projection
                    == anim_project::schema::camera::ProjectionMode::Perspective
                {
                    (half_extent / tangent).max(near + 1e-4)
                } else {
                    near + 1e-4
                };
                distance = distance.max(required - eye.z);
            }
        }
    }
    PlannedFit { depth: distance * ray.z, ortho_height: 2.0 * half_height }
}

/// Solve framing for a subject bounding box against an AUTHORED
/// camera configuration.
///
/// The aspect and the vertical FOV come from `params` (validated
/// first). The pre-fix signature had no params at all and hardcoded
/// 16/9 and pi/4, so every authored lens was framed with the same
/// imaginary 45-degree landscape camera (ADR-0022 T2.d item 16,
/// plumbing decision).
pub fn solve_framing(
    subject: &SubjectBounds,
    target: &FramingSpec,
    constraints: &crate::component::ConstraintSet,
    params: &crate::params::CameraParams,
) -> FramingSolution {
    if !target.enabled {
        return FramingSolution { feasible: true, ..Default::default() };
    }
    // Authored params that cannot validate cannot frame.
    if params.validate().is_err() {
        return FramingSolution {
            feasible: false,
            residual: f64::INFINITY,
            ..Default::default()
        };
    }

    let subject_width = (subject.max_x - subject.min_x).abs();
    let subject_height = (subject.max_y - subject.min_y).abs();
    let screen_aspect = params.aspect.to_f64();

    // Required half-size at screen = 1.0 distance
    let required_half_w = subject_width / (2.0 * target.target_screen_size);
    let required_half_h =
        subject_height / (2.0 * target.target_screen_size * screen_aspect);
    let required_half = required_half_w.max(required_half_h);

    // The AUTHORED vertical FOV, in degrees (params domain), driving
    // the distance for the vertical half-angle.
    let fov = params.fov_vertical.to_f64().to_radians();
    let distance = required_half / (fov / 2.0).tan();

    // Clamp to constraints
    let clamped_distance =
        distance.clamp(constraints.min_distance, constraints.max_distance);
    // Exact float equality decided feasibility pre-fix, so a required
    // distance differing from the clamp boundary by one ULP flipped
    // feasible and produced a sub-ULP "residual" (ADR-0022 T2.d item
    // 16). A relative tolerance decides it instead.
    let slack = (distance - clamped_distance).abs();
    let within = slack <= FRAMING_FEASIBILITY_TOLERANCE * distance.abs().max(1.0);
    let feasible = within || !constraints.hard_constraints;
    let residual = if feasible { 0.0 } else { slack };

    // Lateral offsets to center the subject
    let subject_center_x = (subject.min_x + subject.max_x) * 0.5;
    let subject_center_y = (subject.min_y + subject.max_y) * 0.5;
    let truck_offset = subject_center_x - target.target_center.x as f64;
    let pedestal_offset = subject_center_y - target.target_center.y as f64;

    FramingSolution {
        distance: clamped_distance,
        truck_offset,
        pedestal_offset,
        pan_angle: truck_offset.atan2(clamped_distance),
        tilt_angle: pedestal_offset.atan2(clamped_distance),
        feasible,
        residual,
    }
}

/// Subject bounds in world space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SubjectBounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl SubjectBounds {
    pub fn new(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Self {
        Self { min_x, min_y, max_x, max_y }
    }

    pub fn center(&self) -> glam::Vec2 {
        glam::Vec2::new(
            ((self.min_x + self.max_x) * 0.5) as f32,
            ((self.min_y + self.max_y) * 0.5) as f32,
        )
    }

    pub fn size(&self) -> glam::Vec2 {
        glam::Vec2::new(
            (self.max_x - self.min_x).abs() as f32,
            (self.max_y - self.min_y).abs() as f32,
        )
    }
}

impl Default for SubjectBounds {
    fn default() -> Self {
        Self { min_x: -1.0, min_y: -1.0, max_x: 1.0, max_y: 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::ConstraintSet;

    #[test]
    fn framing_disabled() {
        let spec = FramingSpec { enabled: false, ..Default::default() };
        let subject = SubjectBounds::default();
        let constraints = ConstraintSet::default();
        let solution = solve_framing(
            &subject,
            &spec,
            &constraints,
            &crate::params::CameraParams::default(),
        );
        assert!(solution.feasible);
        assert_eq!(solution.distance, 0.0);
    }

    #[test]
    fn framing_solvable() {
        let spec = FramingSpec { enabled: true, ..Default::default() };
        let subject = SubjectBounds::new(-1.0, -1.0, 1.0, 1.0);
        let constraints = ConstraintSet::default();
        let solution = solve_framing(
            &subject,
            &spec,
            &constraints,
            &crate::params::CameraParams::default(),
        );
        assert!(solution.feasible);
        assert!(solution.distance > 0.0);
        assert!(solution.residual < 1e-5);
    }

    #[test]
    fn framing_clamped_by_constraints() {
        let spec =
            FramingSpec { enabled: true, target_screen_size: 0.9, ..Default::default() };
        let subject = SubjectBounds::new(-50.0, -50.0, 50.0, 50.0);
        let constraints = ConstraintSet {
            max_distance: 10.0,
            hard_constraints: true,
            ..Default::default()
        };
        let solution = solve_framing(
            &subject,
            &spec,
            &constraints,
            &crate::params::CameraParams::default(),
        );
        assert!(!solution.feasible);
        assert!(solution.residual > 0.0);
        assert!((solution.distance - 10.0).abs() < 1e-5);
    }

    #[test]
    fn subject_bounds_center() {
        let b = SubjectBounds::new(-2.0, -3.0, 4.0, 5.0);
        let c = b.center();
        assert!((c.x - 1.0).abs() < 1e-5);
        assert!((c.y - 1.0).abs() < 1e-5);
    }
}
