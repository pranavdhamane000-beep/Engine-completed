//! Camera component (spec §27 Data structures).
//!
//! CameraComponent is the authored camera entity: projection mode,
//! parameters, track, motion layers, follow spec, focus, framing,
//! constraints and history policy.

use crate::motion::MotionLayer;
use crate::params::{CameraParams, ProjectionMode};
use crate::track::CameraTrack;
use serde::{Deserialize, Serialize};

/// Camera component: the full authored camera specification.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraComponent {
    pub id: crate::CameraId,
    pub projection: ProjectionMode,
    pub params: CameraParams,
    pub track: CameraTrack,
    pub motion: Vec<MotionLayer>,
    pub follow: Option<FollowSpec>,
    pub focus: FocusSpec,
    pub framing: Option<FramingSpec>,
    pub constraints: ConstraintSet,
    pub history: HistoryPolicy,
}

/// Frame of reference for motion layer application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameReference {
    CameraLocal,
    World,
    SubjectRelative,
}

/// Follow specification: attach camera to a subject with optional lead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowSpec {
    pub subject: crate::NodeId,
    pub lead_seconds: crate::Rational,
    pub offset: glam::Vec3,
    pub enabled: bool,
}

impl Default for FollowSpec {
    fn default() -> Self {
        Self {
            subject: crate::NodeId::from_u128(0),
            lead_seconds: crate::Rational::zero(),
            offset: glam::Vec3::ZERO,
            enabled: false,
        }
    }
}

/// Focus specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

/// Framing specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

/// Constraint set for camera solving.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConstraintSet {
    pub min_distance: f64,
    pub max_distance: f64,
    pub min_pitch: f64,
    pub max_pitch: f64,
    pub hard_constraints: bool,
}

impl Default for ConstraintSet {
    fn default() -> Self {
        Self {
            min_distance: 0.1,
            max_distance: 10000.0,
            min_pitch: -std::f64::consts::FRAC_PI_2,
            max_pitch: std::f64::consts::FRAC_PI_2,
            hard_constraints: true,
        }
    }
}

/// History policy for camera state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPolicy {
    pub keep_previous: bool,
    pub cut_serial_bump: bool,
}

impl Default for HistoryPolicy {
    fn default() -> Self {
        Self { keep_previous: true, cut_serial_bump: true }
    }
}

/// Camera pose: position, rotation, roll, normalized up.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraPose {
    pub position: glam::Vec3,
    pub rotation: glam::Quat,
    pub roll: f64,
    pub up: glam::Vec3,
}

impl Default for CameraPose {
    fn default() -> Self {
        Self {
            position: glam::Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            roll: 0.0,
            up: glam::Vec3::Y,
        }
    }
}

/// Camera mix for transitions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraMix {
    pub blend_factor: f64,
    pub from_camera: Option<crate::CameraId>,
    pub to_camera: Option<crate::CameraId>,
}

impl Default for CameraMix {
    fn default() -> Self {
        Self { blend_factor: 0.0, from_camera: None, to_camera: None }
    }
}

impl Default for CameraComponent {
    fn default() -> Self {
        Self {
            id: crate::CameraId::default(),
            projection: ProjectionMode::Perspective,
            params: CameraParams::default(),
            track: CameraTrack {
                keys: Vec::new(),
                pre_extrapolation: crate::track::ExtrapolationMode::Hold,
                post_extrapolation: crate::track::ExtrapolationMode::Hold,
            },
            motion: Vec::new(),
            follow: None,
            focus: FocusSpec::default(),
            framing: None,
            constraints: ConstraintSet::default(),
            history: HistoryPolicy::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_component_default() {
        let comp = CameraComponent::default();
        assert_eq!(comp.id, crate::CameraId::default());
        assert!(comp.motion.is_empty());
        assert!(comp.follow.is_none());
        assert!(comp.framing.is_none());
    }

    #[test]
    fn motion_layer_default() {
        let layer = MotionLayer::default();
        assert_eq!(layer.priority, 0);
    }

    #[test]
    fn follow_spec_default() {
        let follow = FollowSpec::default();
        assert!(!follow.enabled);
    }

    #[test]
    fn framing_spec_default() {
        let framing = FramingSpec::default();
        assert!(!framing.enabled);
        assert!((framing.target_screen_size - 0.5).abs() < 1e-5);
    }
}
