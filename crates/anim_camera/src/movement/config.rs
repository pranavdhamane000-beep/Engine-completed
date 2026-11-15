//! Movement layer configuration (spec §32 Data structures).
//!
//! Every layer carries its own tuning block so a camera can enable any
//! subset. Configurations are pure data: no hidden state, no wall-clock.

use crate::handheld::HandheldSpec;
use crate::whip::WhipPanSpec;
use crate::CameraId;
use anim_core::Rational;
use anim_sim::SimTick;
use bitflags::bitflags;
use serde::{Deserialize, Serialize};

bitflags! {
    /// Active movement layers (spec §32 Data structures).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[repr(transparent)]
    pub struct LayerMask: u32 {
        const ORBITAL        = 1 << 0;
        const ARC_PAN        = 1 << 1;
        const WHIP_PAN       = 1 << 2;
        const DOLLY_ZOOM     = 1 << 3;
        const CRANE          = 1 << 4;
        const HANDHELD       = 1 << 5;
        const TRAUMA         = 1 << 6;
        const RACK_FOCUS     = 1 << 7;
        const COLLISION      = 1 << 8;
        const OCCLUSION      = 1 << 9;
        const ADAPTIVE_FRAME = 1 << 10;
        const LEAD_FOLLOW    = 1 << 11;
        const CONTINUITY     = 1 << 12;
        const SPEED_RAMP     = 1 << 13;
        const LENS           = 1 << 14;
        const POST_PARAMS    = 1 << 15;
    }
}

/// Stream key for deterministic Philox noise (spec §32 Algorithms).
///
/// The key is derived from camera id, layer id, simulation tick and draw
/// index so unrelated random consumers can never perturb camera noise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StreamKey {
    pub camera_id: u64,
    pub layer_id: u32,
    pub tick: SimTick,
    pub draw_index: u32,
}

impl StreamKey {
    pub fn new(camera_id: CameraId, layer_id: u32, tick: SimTick, draw_index: u32) -> Self {
        Self { camera_id: camera_id.as_u64(), layer_id, tick, draw_index }
    }
}

/// Movement layer identifiers for ordering (spec §32).
///
/// The numeric order is the composition order of the layers.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[repr(u32)]
pub enum LayerId {
    Orbital = 0,
    ArcPan = 1,
    WhipPan = 2,
    DollyZoom = 3,
    Crane = 4,
    Handheld = 5,
    Trauma = 6,
    RackFocus = 7,
    Collision = 8,
    Occlusion = 9,
    AdaptiveFrame = 10,
    LeadFollow = 11,
    Continuity = 12,
    SpeedRamp = 13,
    Lens = 14,
    PostParams = 15,
}

/// Orbital tracking configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrbitalConfig {
    pub radius: f64,
    pub angular_velocity_rad_per_sec: f64,
    pub center_node: Option<crate::NodeId>,
    pub fallback_duration: Rational,
    pub weight: f64,
}

impl Default for OrbitalConfig {
    fn default() -> Self {
        Self {
            radius: 10.0,
            angular_velocity_rad_per_sec: 0.5,
            center_node: None,
            fallback_duration: Rational::new(60, 1).unwrap(),
            weight: 1.0,
        }
    }
}

/// Arc pan configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArcPanConfig {
    pub start_angle: f64,
    pub end_angle: f64,
    pub duration: Rational,
    pub easing: crate::Easing,
    pub weight: f64,
}

impl Default for ArcPanConfig {
    fn default() -> Self {
        Self {
            start_angle: 0.0,
            end_angle: std::f64::consts::PI / 2.0,
            duration: Rational::new(120, 1).unwrap(),
            easing: crate::Easing::EaseInOut,
            weight: 1.0,
        }
    }
}

/// Dolly zoom configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DollyZoomConfig {
    pub target_subject_half_height: f64,
    pub max_distance: f64,
    pub min_distance: f64,
    pub max_fov: Rational,
    pub min_fov: Rational,
    pub max_rate: f64,
    pub weight: f64,
}

impl Default for DollyZoomConfig {
    fn default() -> Self {
        Self {
            target_subject_half_height: 1.0,
            max_distance: 100.0,
            min_distance: 0.5,
            max_fov: Rational::new(120, 1).unwrap(),
            min_fov: Rational::new(10, 1).unwrap(),
            max_rate: 5.0,
            weight: 1.0,
        }
    }
}

/// Crane configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraneConfig {
    pub boom_angle: Rational,
    pub duration: Rational,
    pub easing: crate::Easing,
    pub weight: f64,
}

impl Default for CraneConfig {
    fn default() -> Self {
        Self {
            boom_angle: Rational::new(30, 1).unwrap(),
            duration: Rational::new(120, 1).unwrap(),
            easing: crate::Easing::Linear,
            weight: 1.0,
        }
    }
}

/// Trauma configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraumaConfig {
    pub max_trauma: f64,
    pub decay_radius: f64,
    pub decay_per_tick: f64,
    pub intensity_scale: f64,
    pub weight: f64,
}

impl Default for TraumaConfig {
    fn default() -> Self {
        Self {
            max_trauma: 1.0,
            decay_radius: 50.0,
            decay_per_tick: 0.02,
            intensity_scale: 0.1,
            weight: 1.0,
        }
    }
}

/// Rack focus configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RackFocusConfig {
    pub interpolation_duration: Rational,
    pub easing: crate::Easing,
    pub weight: f64,
}

impl Default for RackFocusConfig {
    fn default() -> Self {
        Self {
            interpolation_duration: Rational::new(120, 1).unwrap(),
            easing: crate::Easing::EaseInOut,
            weight: 1.0,
        }
    }
}

/// Adaptive framing configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdaptiveFramingConfig {
    pub margin: f64,
    pub smoothing: f64,
    pub weight: f64,
}

impl Default for AdaptiveFramingConfig {
    fn default() -> Self {
        Self { margin: 0.1, smoothing: 0.9, weight: 1.0 }
    }
}

/// Lead/follow configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeadFollowConfig {
    pub lead_weight: f64,
    pub follow_smoothing: f64,
    pub weight: f64,
}

impl Default for LeadFollowConfig {
    fn default() -> Self {
        Self { lead_weight: 0.5, follow_smoothing: 0.9, weight: 1.0 }
    }
}

/// Continuity configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContinuityConfig {
    pub eyeline_tolerance_radians: f64,
    pub screen_direction_weight: f64,
    pub weight: f64,
}

impl Default for ContinuityConfig {
    fn default() -> Self {
        Self { eyeline_tolerance_radians: 0.05, screen_direction_weight: 1.0, weight: 1.0 }
    }
}

/// Speed ramp curve (spec §32 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeedRampCurve {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Cubic,
    Table,
}

/// Lens preset (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LensPreset {
    pub name: String,
    pub fov: Rational,
    pub aperture: f64,
    pub focal_length: f64,
    pub shutter_angle: Rational,
}

/// Speed ramp configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedRampConfig {
    pub curve: SpeedRampCurve,
    pub min_scale: f64,
    pub max_scale: f64,
    pub weight: f64,
}

impl Default for SpeedRampConfig {
    fn default() -> Self {
        Self { curve: SpeedRampCurve::Linear, min_scale: 0.1, max_scale: 10.0, weight: 1.0 }
    }
}

/// Lens configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LensConfig {
    pub presets: Vec<LensPreset>,
    pub active_preset: usize,
    pub transition_duration: Rational,
    pub weight: f64,
}

impl Default for LensConfig {
    fn default() -> Self {
        Self {
            presets: vec![LensPreset {
                name: "Standard".into(),
                fov: Rational::new(45, 1).unwrap(),
                aperture: 2.8,
                focal_length: 35.0,
                shutter_angle: Rational::new(180, 1).unwrap(),
            }],
            active_preset: 0,
            transition_duration: Rational::new(120, 1).unwrap(),
            weight: 1.0,
        }
    }
}

/// Post-processing parameter configuration (spec §32 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostParamConfig {
    pub motion_blur_shutter_deg: f64,
    pub dof_aperture: f64,
    pub dof_focal_distance: f64,
    pub weight: f64,
}

impl Default for PostParamConfig {
    fn default() -> Self {
        Self {
            motion_blur_shutter_deg: 180.0,
            dof_aperture: 2.8,
            dof_focal_distance: 10.0,
            weight: 1.0,
        }
    }
}

/// Complete movement configuration (spec §32 Data structures).
/// Uses existing types from shake, handheld, whip modules where applicable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovementConfig {
    pub active_layers: LayerMask,
    pub stream_key: StreamKey,
    pub orbital: OrbitalConfig,
    pub arc_pan: ArcPanConfig,
    pub whip_pan: WhipPanSpec,
    pub dolly_zoom: DollyZoomConfig,
    pub crane: CraneConfig,
    pub handheld: HandheldSpec,
    pub trauma: TraumaConfig,
    pub collision_padding: f64,
    pub rack_focus: RackFocusConfig,
    pub adaptive_framing: AdaptiveFramingConfig,
    pub lead_follow: LeadFollowConfig,
    pub continuity: ContinuityConfig,
    pub speed_ramp: SpeedRampConfig,
    pub lens: LensConfig,
    pub post_params: PostParamConfig,
    /// The AUTHORED base lens the frame reports when the DOLLY_ZOOM /
    /// RACK_FOCUS layers are inactive; previously get_current_fov and
    /// get_current_focus_distance reported the literals 45 and 10 no
    /// matter what was configured (ADR-0022 T2.d item 16).
    #[serde(default = "base_fov_default")]
    pub base_fov: Rational,
    #[serde(default = "base_focus_default")]
    pub base_focus_distance: Rational,
}

fn base_fov_default() -> Rational {
    Rational::new(45, 1).expect("valid 45/1")
}

fn base_focus_default() -> Rational {
    Rational::new(10, 1).expect("valid 10/1")
}

impl Default for MovementConfig {
    fn default() -> Self {
        Self {
            active_layers: LayerMask::empty(),
            stream_key: StreamKey {
                camera_id: 0,
                layer_id: 0,
                tick: SimTick(0),
                draw_index: 0,
            },
            orbital: OrbitalConfig::default(),
            arc_pan: ArcPanConfig::default(),
            whip_pan: WhipPanSpec::default(),
            dolly_zoom: DollyZoomConfig::default(),
            crane: CraneConfig::default(),
            handheld: HandheldSpec::default(),
            trauma: TraumaConfig::default(),
            collision_padding: 0.1,
            rack_focus: RackFocusConfig::default(),
            adaptive_framing: AdaptiveFramingConfig::default(),
            lead_follow: LeadFollowConfig::default(),
            continuity: ContinuityConfig::default(),
            speed_ramp: SpeedRampConfig::default(),
            lens: LensConfig::default(),
            post_params: PostParamConfig::default(),
            base_fov: Rational::new(45, 1).expect("valid 45/1"),
            base_focus_distance: Rational::new(10, 1).expect("valid 10/1"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_mask_bits_are_unique() {
        let all = [
            LayerMask::ORBITAL,
            LayerMask::ARC_PAN,
            LayerMask::WHIP_PAN,
            LayerMask::DOLLY_ZOOM,
            LayerMask::CRANE,
            LayerMask::HANDHELD,
            LayerMask::TRAUMA,
            LayerMask::RACK_FOCUS,
            LayerMask::COLLISION,
            LayerMask::OCCLUSION,
            LayerMask::ADAPTIVE_FRAME,
            LayerMask::LEAD_FOLLOW,
            LayerMask::CONTINUITY,
            LayerMask::SPEED_RAMP,
            LayerMask::LENS,
            LayerMask::POST_PARAMS,
        ];
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert_ne!(a.bits(), b.bits(), "layer bits must be unique");
            }
        }
    }

    #[test]
    fn movement_config_default_is_empty() {
        let config = MovementConfig::default();
        assert_eq!(config.active_layers, LayerMask::empty());
        assert_eq!(config.orbital.radius, 10.0);
        assert_eq!(config.trauma.max_trauma, 1.0);
    }

    #[test]
    fn stream_key_new() {
        let cam_id = CameraId::from_u64(42);
        let key = StreamKey::new(cam_id, 5, SimTick(100), 3);
        assert_eq!(key.camera_id, 42);
        assert_eq!(key.layer_id, 5);
        assert_eq!(key.tick, SimTick(100));
        assert_eq!(key.draw_index, 3);
    }
}
