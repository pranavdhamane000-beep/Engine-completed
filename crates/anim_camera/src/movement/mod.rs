//! Movement module (spec §32).
//!
//! Implements continuous deterministic movement layers and physical-lens behavior:
//! orbital tracking, arc pan, whip pan, dolly zoom, crane motion, handheld response,
//! trauma-driven shake with spatial decay, rack focus, camera collision, subject
//! occlusion handling, adaptive framing, lead/follow weighting, cross-cut continuity,
//! speed ramps, lens variants, motion blur and DOF parameters, and history reset.
//!
//! Every layer is a pure function of canonical tick time — no accumulated
//! seconds, no wall-clock dependence, no hidden mutable state.

pub mod adaptive_framing;
pub mod arc_pan;
pub mod collision;
pub mod config;
pub mod continuity;
pub mod controller;
pub mod crane;
pub mod dolly_zoom;
pub mod evaluated;
pub mod handheld;
pub mod history;
pub mod lead_follow;
pub mod lens;
pub mod obstructions;
pub mod occlusion;
pub mod orbital;
pub mod post_params;
pub mod rack_focus;
pub mod speed_ramp;
pub mod trauma;
pub mod types;
pub mod whip_pan;

pub use controller::MovementController;
pub use evaluated::{
    EvaluatedMovementInput, EvaluatedMovementState, MovementImpact, ProtectedChannels,
    SubjectGeometry,
};
pub use obstructions::{ColliderSource, ObstructionDiagnostic, ObstructionGeometry};
pub use types::{MovementFrame, MovementInput, MovementState};

pub use config::{
    AdaptiveFramingConfig, ArcPanConfig, ContinuityConfig, CraneConfig, DollyZoomConfig,
    LayerId, LayerMask, LeadFollowConfig, LensConfig, LensPreset, MovementConfig,
    OrbitalConfig, PostParamConfig, RackFocusConfig, SpeedRampConfig, SpeedRampCurve,
    StreamKey, TraumaConfig,
};

pub use types::{
    AdaptiveFramingState, ArcPanState, CollisionState, ContinuityState, CraneState,
    DollyZoomState, HandheldState, LeadFollowState, LensVariantState, OcclusionState,
    OrbitalState, PostParamState, RackFocusState, SpeedRampState, TraumaShakeState,
    WhipPanState,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CameraId;
    use anim_sim::SimTick;

    #[test]
    fn movement_module_compiles() {
        let _config = config::MovementConfig::default();
        let _state = types::MovementState::default();
        let _controller = controller::MovementController::new(
            CameraId::from_u64(1),
            config::MovementConfig::default(),
        )
        .unwrap();
    }

    #[test]
    fn controller_owns_a_default_state() {
        let c = MovementController::new(CameraId::from_u64(1), MovementConfig::default())
            .unwrap();
        let state = c.capture_state().unwrap();
        assert_eq!(state.tick, SimTick(0));
    }
}
