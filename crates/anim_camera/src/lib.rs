//! anim_camera — Authored Camera System (spec §27, WP15).
//!
//! Implements the authored camera system: camera components, rational
//! tracks, movement vocabulary, projection, focus, framing, subject
//! follow, multi-camera shot boards, transitions, continuity rules and
//! motion-history invalidation. WP15 provides the deterministic camera
//! state consumed by WP14 and WP16.
//!
//! Depends on anim_core, anim_project, anim_scene, anim_sim.
//! Must not import wgpu, egui, cpal or FFmpeg.

#![deny(clippy::all)]
#![allow(clippy::multiple_crate_versions)]
#![allow(clippy::indexing_slicing)]

pub mod authored;
pub mod choreography;
pub mod component;
pub mod continuity;
pub mod error;
pub mod focus;
pub mod follow;
pub mod framing;
pub mod gpu_abi;
pub mod handheld;
pub mod history;
pub mod motion;
pub mod movement;
pub mod multicam;
pub mod params;
pub mod projection;
pub mod shake;
pub mod spline;
pub mod track;
pub mod transitions;
pub mod whip;
pub use whip::{whip_pan, WhipPanSpec};

pub use choreography::{
    ActionAwareCameraPlanner, BeatTag, CameraPlanProposal, CameraSolution,
    ChoreographyConfig, ConflictRecord, DistanceLevel, DryRunResult, FramingTarget,
    OverrideField, OverrideKeyframe, OverrideValue, PlanCue, PlanCueKind, PlanDiagnostic,
    PlanInput, PlanSample, PlanSubject, ReplanToken, RuleSource, SelectionReason,
    ShotSegment, SubjectSelection,
};
pub use component::CameraComponent;
pub use component::CameraPose;
pub use continuity::ContinuityRuleResult;
pub use error::{CameraError, CameraId, CameraResult, PathId, ShotId};
pub use focus::FocusSpec;
pub use framing::{FramingSolution, FramingSpec, SubjectBounds};
pub use gpu_abi::{CameraMix, CameraUniforms};
pub use handheld::handheld_offset;
pub use history::{CameraHistory, CameraState, HistoryInvalidation};
pub use motion::{
    add_motion_layer, evaluate_motion_layers, remove_motion_layer, MotionKind, MotionLayer,
    MotionLayerId,
};
pub use movement::{
    AdaptiveFramingConfig, AdaptiveFramingState, ArcPanConfig, ArcPanState, CollisionState,
    ContinuityConfig, ContinuityState, CraneConfig, CraneState, DollyZoomConfig,
    DollyZoomState, LayerId, LayerMask, LeadFollowConfig, LeadFollowState, LensConfig,
    LensPreset, LensVariantState, MovementConfig, MovementController, MovementFrame,
    MovementInput, MovementState, OcclusionState, OrbitalConfig, OrbitalState,
    PostParamConfig, PostParamState, RackFocusConfig, RackFocusState, SpeedRampConfig,
    SpeedRampCurve, SpeedRampState, StreamKey, TraumaConfig,
};
pub use multicam::{ActiveSet, ShotBoard, ShotSpec};
pub use params::CameraParams;
pub use projection::{projection_matrix, view_matrix, view_projection_matrix};
pub use shake::{shake_offset, ShakeSpec};
pub use spline::CatmullRomSpline;
pub use track::{apply_easing, CameraKeyframe, CameraTrack, Easing};
pub use transitions::{resolve_active_cameras, TransitionSpec};

/// Camera evaluation order within the simulation stage (spec §1738).
/// Runs after pose evaluation, before secondary motion/VFX stages.
pub const CAMERA_STAGE_ORDER: u32 = 320;

/// Re-export commonly used types from anim_core.
pub use anim_core::{FramePos, NodeId, Rational};

/// Re-export SimTick from anim_sim.
pub use anim_sim::SimTick;

/// Re-export SimState from anim_sim.
pub use anim_sim::SimState;

/// Re-export scene snapshot and events from anim_scene.
pub use anim_scene::{SceneEvent, SceneSnapshot};

/// Re-export CommandProcessor from anim_commands.
pub use anim_commands::CommandProcessor;

/// Re-export commonly used types from anim_scene.
pub use anim_scene::EvaluatedCamera;

/// Re-export commonly used types from component.
pub use component::{ConstraintSet, FollowSpec, FrameReference, HistoryPolicy};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_stage_order_is_after_pose() {
        // Runs after pose evaluation and before secondary motion/VFX stages.
        assert_eq!(CAMERA_STAGE_ORDER, 320);
    }

    #[test]
    fn camera_params_default_finite() {
        let params = CameraParams::default();
        assert!(params.position.x.is_finite());
        assert!(params.fov_vertical.to_f64().is_finite());
        assert!(params.near.is_finite());
        assert!(params.far.is_finite());
        assert!(params.near < params.far);
    }
}
