//! Camera history (spec §27).
//!
//! Deterministic camera history epochs and invalidation policy.
//! History validity lifecycle: cut/seek/resize/projection change
//! invalidate motion-vector history.

use crate::component::CameraPose;
use crate::gpu_abi::CameraMix;
use serde::{Deserialize, Serialize};

/// Camera history epoch state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraHistory {
    pub epoch: u64,
    pub valid: bool,
    pub previous_view_proj: Option<glam::Mat4>,
    pub previous_pose: Option<crate::CameraPose>,
}

impl Default for CameraHistory {
    fn default() -> Self {
        Self::fresh()
    }
}

impl CameraHistory {
    /// Fresh session state: no valid history until first successful submission.
    pub fn fresh() -> Self {
        Self {
            epoch: 0,
            valid: false,
            previous_view_proj: None,
            previous_pose: None,
        }
    }

    /// Apply an invalidation reason. CameraCut additionally bumps the
    /// epoch (its identity marker).
    pub fn invalidate(&mut self, reason: HistoryInvalidation) {
        self.valid = false;
        if reason == HistoryInvalidation::CameraCut {
            self.epoch = self.epoch.wrapping_add(1);
        }
    }

    /// Record a successful submission: mark valid and cache current state.
    pub fn record_submission(&mut self, view_proj: glam::Mat4, pose: crate::CameraPose) {
        self.valid = true;
        self.previous_view_proj = Some(view_proj);
        self.previous_pose = Some(pose);
    }
}

/// History invalidation events (exhaustive list).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryInvalidation {
    SceneLoad,
    DiscontinuousSeek,
    Teleport,
    CameraCut,
    ProjectionChange,
    TopologyDiscontinuity,
    TargetResize,
}

/// Camera state: the fully evaluated camera for a tick.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CameraState {
    pub tick: crate::SimTick,
    pub pose: CameraPose,
    pub params: crate::params::CameraParams,
    pub mix: CameraMix,
    pub history: CameraHistory,
    pub continuity: Option<AxisOfAction>,
    pub diagnostics: CameraDiagnostics,
}

/// Axis of action for 180-degree continuity rules.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AxisOfAction {
    pub point_a: glam::Vec2,
    pub point_b: glam::Vec2,
    pub camera_side: f64, // signed side: +1 or -1
}

/// Camera diagnostics: ordered events for clamped framing, singular
/// look-at, missing subject, history invalidation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraDiagnostics {
    pub clamped_framing: bool,
    pub framing_residual: f64,
    pub singular_look_at: bool,
    pub missing_subject: bool,
    pub history_invalidated: bool,
}

impl Default for CameraDiagnostics {
    fn default() -> Self {
        Self {
            clamped_framing: false,
            framing_residual: 0.0,
            singular_look_at: false,
            missing_subject: false,
            history_invalidated: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use anim_sim::SimTick;

    #[test]
    fn camera_history_default_fresh() {
        let h = CameraHistory::default();
        assert!(!h.valid);
        assert_eq!(h.epoch, 0);
    }

    #[test]
    fn camera_history_invalidate_cut_bumps_epoch() {
        let mut h = CameraHistory::fresh();
        h.valid = true;
        h.epoch = 7;
        h.invalidate(HistoryInvalidation::ProjectionChange);
        assert!(!h.valid);
        assert_eq!(h.epoch, 7, "non-cut invalidation must not bump epoch");
        h.invalidate(HistoryInvalidation::CameraCut);
        assert_eq!(h.epoch, 8, "cut bumps epoch");
    }

    #[test]
    fn camera_history_record_submission() {
        let mut h = CameraHistory::fresh();
        let vp = glam::Mat4::IDENTITY;
        let pose = CameraPose::default();
        h.record_submission(vp, pose);
        assert!(h.valid);
        assert!(h.previous_view_proj.is_some());
        assert!(h.previous_pose.is_some());
    }

    #[test]
    fn camera_state_default() {
        let state = CameraState::default();
        assert_eq!(state.tick, SimTick::ZERO);
        assert!(!state.history.valid);
        assert!(state.continuity.is_none());
    }

    #[test]
    fn camera_diagnostics_default() {
        let d = CameraDiagnostics::default();
        assert!(!d.clamped_framing);
        assert!(!d.singular_look_at);
        assert!(!d.missing_subject);
    }

    #[test]
    fn axis_of_action_side() {
        let axis = AxisOfAction {
            point_a: glam::Vec2::new(-5.0, 0.0),
            point_b: glam::Vec2::new(5.0, 0.0),
            camera_side: 1.0,
        };
        assert!((axis.camera_side - 1.0).abs() < 1e-5);
    }

    #[test]
    fn tick_default() {
        let tick = SimTick::default();
        assert_eq!(tick, SimTick::ZERO);
    }
}
