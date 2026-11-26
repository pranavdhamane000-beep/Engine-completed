//! Movement state types (spec §32 Data structures).
//!
//! Every state field is deterministic and canonicalizable for checkpoint
//! hashing in stable field order. Configuration lives in `config.rs`.

pub use crate::handheld::HandheldSpec;
pub use crate::shake::HandheldState;
pub use crate::shake::TraumaShakeState;
pub use crate::whip::WhipPanSpec;
pub use crate::whip::WhipPanState;
use crate::{CameraPose, ShotSegment};
use anim_core::Rational;
use anim_sim::SimTick;
use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::movement::config::SpeedRampCurve;

/// Orbital tracking state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrbitalState {
    pub angle: f64,
    /// The t = 0 anchor `angle` is recomputed from every tick. The
    /// pre-fix controller re-fed `angle` as the anchor while advancing
    /// by ABSOLUTE elapsed, which grew the orbit quadratically with
    /// call count (ADR-0022 T2.d item 16).
    #[serde(default)]
    pub base_angle: f64,
    pub center: DVec3,
    pub radius: f64,
    pub angular_velocity: f64,
    pub center_valid: bool,
    pub fallback_timer: Rational,
    pub weight: f64,
}

impl Default for OrbitalState {
    fn default() -> Self {
        Self {
            angle: 0.0,
            base_angle: 0.0,
            center: DVec3::ZERO,
            radius: 10.0,
            angular_velocity: 0.5,
            center_valid: true,
            fallback_timer: Rational::zero(),
            weight: 1.0,
        }
    }
}

/// Arc pan state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArcPanState {
    pub progress: f64,
    pub start_angle: f64,
    pub end_angle: f64,
    pub duration: Rational,
    pub weight: f64,
}

impl Default for ArcPanState {
    fn default() -> Self {
        Self {
            progress: 0.0,
            start_angle: 0.0,
            end_angle: std::f64::consts::PI / 2.0,
            duration: Rational::new(120, 1).unwrap(),
            weight: 1.0,
        }
    }
}

/// Dolly zoom state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DollyZoomState {
    pub current_distance: f64,
    pub current_fov: Rational,
    /// The AUTHORED base the outputs are recomputed from every tick
    /// (never the previous tick's outputs — the pre-fix self-feed
    /// compounded and re-quantized forever, ADR-0022 T2.d item 16).
    #[serde(default = "dolly_base_distance_default")]
    pub base_distance: f64,
    #[serde(default = "dolly_base_fov_default")]
    pub base_fov: Rational,
    pub target_subject_half_height: f64,
    pub velocity: f64,
    pub weight: f64,
}

fn dolly_base_distance_default() -> f64 {
    10.0
}

fn dolly_base_fov_default() -> Rational {
    Rational::new(45, 1).expect("valid 45/1")
}

impl Default for DollyZoomState {
    fn default() -> Self {
        Self {
            current_distance: 10.0,
            current_fov: Rational::new(45, 1).unwrap(),
            base_distance: 10.0,
            base_fov: Rational::new(45, 1).unwrap(),
            target_subject_half_height: 1.0,
            velocity: 0.0,
            weight: 1.0,
        }
    }
}

/// Crane state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraneState {
    pub progress: f64,
    pub boom_angle: Rational,
    pub duration: Rational,
    pub weight: f64,
}

impl Default for CraneState {
    fn default() -> Self {
        Self {
            progress: 0.0,
            boom_angle: Rational::new(30, 1).unwrap(),
            duration: Rational::new(120, 1).unwrap(),
            weight: 1.0,
        }
    }
}

/// Rack focus state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RackFocusState {
    pub current_distance: Rational,
    pub target_distance: Rational,
    /// The distance the rack starts FROM (the state at rest), so the
    /// interpolation is recomputed from the base every tick instead of
    /// walking `current` toward `target` per call (ADR-0022 T2.d
    /// item 16).
    #[serde(default = "rack_start_default")]
    pub start_distance: Rational,
    pub progress: f64,
    pub duration: Rational,
    pub easing: crate::Easing,
}

fn rack_start_default() -> Rational {
    Rational::new(10, 1).expect("valid 10/1")
}

impl Default for RackFocusState {
    fn default() -> Self {
        Self {
            current_distance: Rational::new(10, 1).unwrap(),
            target_distance: Rational::new(10, 1).unwrap(),
            start_distance: Rational::new(10, 1).unwrap(),
            progress: 0.0,
            duration: Rational::new(120, 1).unwrap(),
            easing: crate::Easing::EaseInOut,
        }
    }
}

/// Collision state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollisionState {
    pub last_valid_position: DVec3,
    pub last_valid_orientation: DQuat,
    pub collision_count: u32,
    pub last_normal: DVec3,
}

impl Default for CollisionState {
    fn default() -> Self {
        Self {
            last_valid_position: DVec3::ZERO,
            last_valid_orientation: DQuat::IDENTITY,
            collision_count: 0,
            last_normal: DVec3::ZERO,
        }
    }
}

/// Occlusion state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcclusionState {
    pub occlusion_count: u32,
    pub last_occluder_distance: f64,
    pub fallback_timer: Rational,
}

impl Default for OcclusionState {
    fn default() -> Self {
        Self {
            occlusion_count: 0,
            last_occluder_distance: 0.0,
            fallback_timer: Rational::zero(),
        }
    }
}

/// Adaptive framing state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdaptiveFramingState {
    pub target_bounds: crate::SubjectBounds,
    pub smoothed_bounds: crate::SubjectBounds,
    pub margin: f64,
    pub smoothing: f64,
}

impl Default for AdaptiveFramingState {
    fn default() -> Self {
        Self {
            target_bounds: crate::SubjectBounds::default(),
            smoothed_bounds: crate::SubjectBounds::default(),
            margin: 0.1,
            smoothing: 0.9,
        }
    }
}

/// Lead/follow state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeadFollowState {
    pub lead_offset: DVec3,
    pub follow_target: DVec3,
    pub lead_weight: f64,
    pub follow_smoothing: f64,
}

impl Default for LeadFollowState {
    fn default() -> Self {
        Self {
            lead_offset: DVec3::ZERO,
            follow_target: DVec3::ZERO,
            lead_weight: 0.5,
            follow_smoothing: 0.9,
        }
    }
}

/// Continuity state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContinuityState {
    pub last_axis: Option<DVec2>,
    pub last_camera_side: f64,
    pub eyeline_tolerance: f64,
}

impl Default for ContinuityState {
    fn default() -> Self {
        Self { last_axis: None, last_camera_side: 0.0, eyeline_tolerance: 0.05 }
    }
}

/// Speed ramp state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedRampState {
    pub current_scale: f64,
    pub target_scale: f64,
    /// Normalized segment progress driving the ramp curve.
    pub progress: f64,
    pub curve: SpeedRampCurve,
}

impl Default for SpeedRampState {
    fn default() -> Self {
        Self {
            current_scale: 1.0,
            target_scale: 1.0,
            progress: 0.0,
            curve: SpeedRampCurve::Linear,
        }
    }
}

/// Lens variant state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LensVariantState {
    pub active_preset: usize,
    pub transition_progress: f64,
    pub transition_duration: Rational,
}

impl Default for LensVariantState {
    fn default() -> Self {
        Self {
            active_preset: 0,
            transition_progress: 0.0,
            transition_duration: Rational::new(120, 1).unwrap(),
        }
    }
}

/// Post-processing parameter state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostParamState {
    pub motion_blur_shutter_deg: f64,
    pub dof_aperture: f64,
    pub dof_focal_distance: f64,
}

impl Default for PostParamState {
    fn default() -> Self {
        Self { motion_blur_shutter_deg: 180.0, dof_aperture: 2.8, dof_focal_distance: 10.0 }
    }
}

/// Complete movement state (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovementState {
    pub tick: SimTick,
    pub orbital: OrbitalState,
    pub arc_pan: ArcPanState,
    pub whip_pan: WhipPanState,
    pub dolly_zoom: DollyZoomState,
    pub crane: CraneState,
    pub handheld: HandheldState,
    pub trauma: TraumaShakeState,
    pub rack_focus: RackFocusState,
    pub collision: CollisionState,
    pub occlusion: OcclusionState,
    pub adaptive_framing: AdaptiveFramingState,
    pub lead_follow: LeadFollowState,
    pub continuity: ContinuityState,
    pub speed_ramp: SpeedRampState,
    pub lens: LensVariantState,
    pub post: PostParamState,
}

impl Default for MovementState {
    fn default() -> Self {
        Self {
            tick: SimTick(0),
            orbital: OrbitalState::default(),
            arc_pan: ArcPanState::default(),
            whip_pan: WhipPanState::default(),
            dolly_zoom: DollyZoomState::default(),
            crane: CraneState::default(),
            handheld: HandheldState::default(),
            trauma: TraumaShakeState::default(),
            rack_focus: RackFocusState::default(),
            collision: CollisionState::default(),
            occlusion: OcclusionState::default(),
            adaptive_framing: AdaptiveFramingState::default(),
            lead_follow: LeadFollowState::default(),
            continuity: ContinuityState::default(),
            speed_ramp: SpeedRampState::default(),
            lens: LensVariantState::default(),
            post: PostParamState::default(),
        }
    }
}

impl MovementState {
    /// Whether every floating-point field is finite (spec §32 checkpointing).
    ///
    /// A non-finite state must abort a deterministic export.
    pub fn is_finite(&self) -> bool {
        self.orbital.angle.is_finite()
            && self.orbital.center.x.is_finite()
            && self.orbital.center.y.is_finite()
            && self.orbital.center.z.is_finite()
            && self.orbital.radius.is_finite()
            && self.orbital.angular_velocity.is_finite()
            && self.dolly_zoom.current_distance.is_finite()
            && self.dolly_zoom.current_fov.to_f64().is_finite()
            && self.trauma.trauma.is_finite()
            && self.trauma.accumulated_offset.x.is_finite()
            && self.lead_follow.lead_offset.x.is_finite()
            && self.speed_ramp.current_scale.is_finite()
            && self.post.motion_blur_shutter_deg.is_finite()
            && self.post.dof_aperture.is_finite()
            && self.post.dof_focal_distance.is_finite()
    }

    /// Canonical bytes of the state for deterministic hashing.
    ///
    /// Field order is stable so two processes produce identical bytes.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.tick.0.to_le_bytes());
        for v in [
            self.orbital.angle,
            self.orbital.radius,
            self.orbital.angular_velocity,
            self.orbital.weight,
            self.dolly_zoom.current_distance,
            self.dolly_zoom.target_subject_half_height,
            self.dolly_zoom.velocity,
            self.dolly_zoom.weight,
            self.trauma.trauma,
            self.trauma.weight,
            self.adaptive_framing.margin,
            self.adaptive_framing.smoothing,
            self.lead_follow.lead_weight,
            self.lead_follow.follow_smoothing,
            self.continuity.eyeline_tolerance,
            self.speed_ramp.current_scale,
            self.speed_ramp.target_scale,
            self.post.motion_blur_shutter_deg,
            self.post.dof_aperture,
            self.post.dof_focal_distance,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }
}

/// Input to the movement controller per tick (spec §32 Interfaces).
#[derive(Debug, Clone, PartialEq)]
pub struct MovementInput {
    pub snapshot: Arc<crate::SceneSnapshot>,
    pub segment: ShotSegment,
    pub base_pose: CameraPose,
    pub events: Vec<crate::SceneEvent>,
}

/// Output frame from the movement controller (spec §32 Interfaces).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovementFrame {
    pub pose: CameraPose,
    pub fov: Rational,
    #[serde(default = "default_ortho_size")]
    pub ortho_size: Rational,
    #[serde(default = "default_focal_length")]
    pub focal_length: f64,
    pub focus_distance: Rational,
    pub aperture: f64,
    pub shutter_angle: Rational,
    pub motion_blur_shutter_deg: f64,
    pub dof_aperture: f64,
    pub dof_focal_distance: f64,
    pub history_invalidated: bool,
    #[serde(default = "default_framing_weight")]
    pub framing_weight: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstruction_diagnostics: Vec<super::ObstructionDiagnostic>,
    pub velocity: DVec3,
    pub angular_velocity: DVec3,
}

fn default_framing_weight() -> f64 {
    1.0
}

fn default_ortho_size() -> Rational {
    crate::CameraParams::default().ortho_size
}

fn default_focal_length() -> f64 {
    35.0
}

impl Default for MovementFrame {
    fn default() -> Self {
        Self {
            pose: CameraPose::default(),
            fov: Rational::new(45, 1).unwrap(),
            ortho_size: default_ortho_size(),
            focal_length: default_focal_length(),
            focus_distance: Rational::new(10, 1).unwrap(),
            aperture: 2.8,
            shutter_angle: Rational::new(180, 1).unwrap(),
            motion_blur_shutter_deg: 180.0,
            dof_aperture: 2.8,
            dof_focal_distance: 10.0,
            history_invalidated: false,
            framing_weight: default_framing_weight(),
            obstruction_diagnostics: Vec::new(),
            velocity: DVec3::ZERO,
            angular_velocity: DVec3::ZERO,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_state_default_is_finite() {
        let state = MovementState::default();
        assert!(state.is_finite());
    }

    #[test]
    fn movement_frame_default() {
        let frame = MovementFrame::default();
        assert_eq!(frame.pose.position, glam::Vec3::ZERO);
        assert_eq!(frame.velocity, DVec3::ZERO);
    }

    #[test]
    fn canonical_bytes_are_stable() {
        let a = MovementState::default().canonical_bytes();
        let b = MovementState::default().canonical_bytes();
        assert_eq!(a, b);
        assert!(!a.is_empty());
    }

    #[test]
    fn canonical_bytes_change_with_state() {
        let mut s = MovementState::default();
        let a = s.canonical_bytes();
        s.trauma.trauma = 0.5;
        assert_ne!(a, s.canonical_bytes());
    }

    #[test]
    fn nonfinite_state_is_detected() {
        let mut s = MovementState::default();
        s.trauma.trauma = f64::NAN;
        assert!(!s.is_finite());
    }
}
