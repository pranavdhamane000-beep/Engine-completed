//! Saved camera tracks, movement settings and shot boards.

use crate::schema::secondary::ColliderId;
use crate::{Easing, ProjectError, ProjectResult, SceneData};
use anim_core::{FramePos, NodeId, Rational};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub const CAMERA_MOVEMENT_VERSION: u32 = 1;
pub const SHOT_BOARD_VERSION: u32 = 1;

const LAYER_ORBITAL: u32 = 1 << 0;
const LAYER_ARC_PAN: u32 = 1 << 1;
const LAYER_WHIP_PAN: u32 = 1 << 2;
const LAYER_DOLLY_ZOOM: u32 = 1 << 3;
const LAYER_CRANE: u32 = 1 << 4;
const LAYER_HANDHELD: u32 = 1 << 5;
const LAYER_TRAUMA: u32 = 1 << 6;
const LAYER_RACK_FOCUS: u32 = 1 << 7;
const LAYER_COLLISION: u32 = 1 << 8;
const LAYER_OCCLUSION: u32 = 1 << 9;
const LAYER_ADAPTIVE_FRAME: u32 = 1 << 10;
const LAYER_LEAD_FOLLOW: u32 = 1 << 11;
const LAYER_CONTINUITY: u32 = 1 << 12;
const LAYER_SPEED_RAMP: u32 = 1 << 13;
const LAYER_LENS: u32 = 1 << 14;
const LAYER_POST_PARAMS: u32 = 1 << 15;
const KNOWN_LAYERS: u32 = (1 << 16) - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectionMode {
    Perspective,
    Orthographic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraKey {
    pub at: FramePos,
    pub position: [f32; 3],
    /// Unit quaternion in x, y, z, w order. Identity looks down world +Z.
    pub rotation: [f32; 4],
    pub roll: f32,
    pub fov_vertical: Rational,
    pub easing: Easing,
}

/// A hold-ended track. A single key defines a stationary camera.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoredCamera {
    pub projection: ProjectionMode,
    pub ortho_height: Rational,
    pub near: f32,
    pub far: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub close_up: bool,
    pub keys: Vec<CameraKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement: Option<Box<CameraMovementV1>>,
    /// Saved planner inputs and ownership of its generated interval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Box<CameraPlanV1>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraPlanV1 {
    pub start: FramePos,
    pub end: FramePos,
    pub keys: Vec<CameraKey>,
    pub ortho_keys: Vec<CameraOrthoKeyV1>,
    pub shots: Vec<Uuid>,
    pub protected: Vec<CameraProtectedEditV1>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraOrthoKeyV1 {
    pub at: FramePos,
    pub height: Rational,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraProtectedEditV1 {
    pub id: u64,
    /// Zero protects the channel throughout the range, independent of shot identity.
    pub shot: u64,
    /// Half-open range of project positions.
    pub start: FramePos,
    pub end: FramePos,
    pub value: CameraOverrideValueV1,
}

impl AuthoredCamera {
    pub fn validate(&self) -> ProjectResult<()> {
        let invalid =
            |message: &str| ProjectError::Validation(format!("authored camera: {message}"));
        if !self.near.is_finite()
            || !self.far.is_finite()
            || self.near <= 0.0
            || self.far <= self.near
        {
            return Err(invalid("expected 0 < near < far"));
        }
        if self.ortho_height <= Rational::zero() {
            return Err(invalid("orthographic height must be positive"));
        }
        let validate_keys = |keys: &[CameraKey]| {
            if keys.is_empty() || keys.windows(2).any(|keys| keys[0].at >= keys[1].at) {
                return Err(invalid("expected nonempty, strictly increasing camera keys"));
            }
            for key in keys {
                let norm =
                    key.rotation.iter().map(|component| component * component).sum::<f32>();
                if !key.position.iter().all(|value| value.is_finite())
                    || !norm.is_finite()
                    || (norm - 1.0).abs() > 1e-4
                    || !key.roll.is_finite()
                    || !(1.0 < key.fov_vertical.to_f64()
                        && key.fov_vertical.to_f64() < 140.0)
                {
                    return Err(invalid("invalid key pose or vertical field of view"));
                }
            }
            Ok(())
        };
        validate_keys(&self.keys)?;
        if let Some(plan) = &self.plan {
            validate_keys(&plan.keys)?;
            let mut shots = BTreeSet::new();
            let mut edits = BTreeSet::new();
            if plan.start >= plan.end
                || plan.keys[0].at != plan.start
                || plan.keys.iter().any(|key| key.at < plan.start || key.at >= plan.end)
                || plan.ortho_keys.windows(2).any(|pair| pair[0].at >= pair[1].at)
                || plan.ortho_keys.iter().any(|key| {
                    key.at < plan.start
                        || key.at >= plan.end
                        || key.height <= Rational::zero()
                })
                || plan.shots.iter().any(|id| id.is_nil() || !shots.insert(*id))
                || plan.protected.iter().any(|edit| {
                    !edits.insert(edit.id)
                        || edit.start >= edit.end
                        || !valid_protected_value(edit)
                })
            {
                return Err(invalid(
                    "invalid camera plan interval, keys, shot ids, or protected edit",
                ));
            }
        }
        if let Some(movement) = &self.movement {
            movement.validate_values()?;
        }
        Ok(())
    }

    pub(crate) fn validate_for_scene(&self, scene: &SceneData) -> ProjectResult<()> {
        self.validate()?;
        if let Some(movement) = &self.movement {
            movement.validate_references(scene)?;
        }
        Ok(())
    }
}

fn valid_protected_value(edit: &CameraProtectedEditV1) -> bool {
    match &edit.value {
        CameraOverrideValueV1::Position(value) => {
            value.iter().all(|v| (*v as f32).is_finite())
        }
        CameraOverrideValueV1::Orientation(value) => {
            (value.iter().map(|v| v * v).sum::<f64>() - 1.0).abs() <= 1e-6
        }
        CameraOverrideValueV1::Fov(value) => {
            (1.0..140.0).contains(&value.to_f64()) && value.to_f64() > 1.0
        }
        CameraOverrideValueV1::OrthoSize(value) => *value > Rational::zero(),
        CameraOverrideValueV1::CutTiming(at) => {
            edit.shot != 0 && edit.start <= *at && *at < edit.end
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraMovementEasingV1 {
    #[default]
    Linear,
    Step,
    EaseIn,
    EaseOut,
    EaseInOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedRampCurveV1 {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Cubic,
    Table,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionReasonV1 {
    Authored,
    CombatActive,
    Contact,
    AnimationBeat,
    #[default]
    Default,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrbitalConfigV1 {
    pub radius: f64,
    pub angular_velocity_rad_per_sec: f64,
    pub center_node: Option<NodeId>,
    pub fallback_duration: Rational,
    pub weight: f64,
}

impl Default for OrbitalConfigV1 {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArcPanConfigV1 {
    pub start_angle: f64,
    pub end_angle: f64,
    pub duration: Rational,
    pub easing: CameraMovementEasingV1,
    pub weight: f64,
}

impl Default for ArcPanConfigV1 {
    fn default() -> Self {
        Self {
            start_angle: 0.0,
            end_angle: std::f64::consts::PI / 2.0,
            duration: Rational::new(120, 1).unwrap(),
            easing: CameraMovementEasingV1::EaseInOut,
            weight: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhipPanConfigV1 {
    pub arc: Rational,
    pub duration: Rational,
    pub shutter_angle_boost: f64,
}

impl Default for WhipPanConfigV1 {
    fn default() -> Self {
        Self {
            arc: Rational::new(90, 1).unwrap(),
            duration: Rational::new(6, 1).unwrap(),
            shutter_angle_boost: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DollyZoomConfigV1 {
    pub target_subject_half_height: f64,
    pub max_distance: f64,
    pub min_distance: f64,
    pub max_fov: Rational,
    pub min_fov: Rational,
    pub max_rate: f64,
    pub weight: f64,
}

impl Default for DollyZoomConfigV1 {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraneConfigV1 {
    pub boom_angle: Rational,
    pub duration: Rational,
    pub easing: CameraMovementEasingV1,
    pub weight: f64,
}

impl Default for CraneConfigV1 {
    fn default() -> Self {
        Self {
            boom_angle: Rational::new(30, 1).unwrap(),
            duration: Rational::new(120, 1).unwrap(),
            easing: CameraMovementEasingV1::Linear,
            weight: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandheldConfigV1 {
    pub intensity: f64,
    pub frequency: f64,
    pub breathing: f64,
    pub drift: f64,
}

impl Default for HandheldConfigV1 {
    fn default() -> Self {
        Self { intensity: 0.0, frequency: 10.0, breathing: 0.0, drift: 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraumaConfigV1 {
    pub max_trauma: f64,
    pub decay_radius: f64,
    pub decay_per_tick: f64,
    pub intensity_scale: f64,
    pub weight: f64,
}

impl Default for TraumaConfigV1 {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackFocusConfigV1 {
    pub interpolation_duration: Rational,
    pub easing: CameraMovementEasingV1,
    pub weight: f64,
}

impl Default for RackFocusConfigV1 {
    fn default() -> Self {
        Self {
            interpolation_duration: Rational::new(120, 1).unwrap(),
            easing: CameraMovementEasingV1::EaseInOut,
            weight: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptiveFramingConfigV1 {
    pub margin: f64,
    pub smoothing: f64,
    pub weight: f64,
}

impl Default for AdaptiveFramingConfigV1 {
    fn default() -> Self {
        Self { margin: 0.1, smoothing: 0.9, weight: 1.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeadFollowConfigV1 {
    pub lead_weight: f64,
    pub follow_smoothing: f64,
    pub weight: f64,
}

impl Default for LeadFollowConfigV1 {
    fn default() -> Self {
        Self { lead_weight: 0.5, follow_smoothing: 0.9, weight: 1.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinuityConfigV1 {
    pub eyeline_tolerance_radians: f64,
    pub screen_direction_weight: f64,
    pub weight: f64,
}

impl Default for ContinuityConfigV1 {
    fn default() -> Self {
        Self { eyeline_tolerance_radians: 0.05, screen_direction_weight: 1.0, weight: 1.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeedRampConfigV1 {
    pub curve: SpeedRampCurveV1,
    pub min_scale: f64,
    pub max_scale: f64,
    pub weight: f64,
}

impl Default for SpeedRampConfigV1 {
    fn default() -> Self {
        Self {
            curve: SpeedRampCurveV1::Linear,
            min_scale: 0.1,
            max_scale: 10.0,
            weight: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LensPresetV1 {
    pub name: String,
    pub fov: Rational,
    pub aperture: f64,
    pub focal_length: f64,
    pub shutter_angle: Rational,
}

impl Default for LensPresetV1 {
    fn default() -> Self {
        Self {
            name: "Standard".into(),
            fov: Rational::new(45, 1).unwrap(),
            aperture: 2.8,
            focal_length: 35.0,
            shutter_angle: Rational::new(180, 1).unwrap(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LensConfigV1 {
    pub presets: Vec<LensPresetV1>,
    pub active_preset: usize,
    pub transition_duration: Rational,
    pub weight: f64,
}

impl Default for LensConfigV1 {
    fn default() -> Self {
        Self {
            presets: vec![LensPresetV1::default()],
            active_preset: 0,
            transition_duration: Rational::new(120, 1).unwrap(),
            weight: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostParamConfigV1 {
    pub motion_blur_shutter_deg: f64,
    pub dof_aperture: f64,
    pub dof_focal_distance: f64,
    pub weight: f64,
}

impl Default for PostParamConfigV1 {
    fn default() -> Self {
        Self {
            motion_blur_shutter_deg: 180.0,
            dof_aperture: 2.8,
            dof_focal_distance: 10.0,
            weight: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovementConfigV1 {
    pub active_layers: u32,
    pub orbital: OrbitalConfigV1,
    pub arc_pan: ArcPanConfigV1,
    pub whip_pan: WhipPanConfigV1,
    pub dolly_zoom: DollyZoomConfigV1,
    pub crane: CraneConfigV1,
    pub handheld: HandheldConfigV1,
    pub trauma: TraumaConfigV1,
    pub collision_padding: f64,
    pub rack_focus: RackFocusConfigV1,
    pub adaptive_framing: AdaptiveFramingConfigV1,
    pub lead_follow: LeadFollowConfigV1,
    pub continuity: ContinuityConfigV1,
    pub speed_ramp: SpeedRampConfigV1,
    pub lens: LensConfigV1,
    pub post_params: PostParamConfigV1,
    pub base_fov: Rational,
    pub base_focus_distance: Rational,
}

impl Default for MovementConfigV1 {
    fn default() -> Self {
        Self {
            active_layers: 0,
            orbital: OrbitalConfigV1::default(),
            arc_pan: ArcPanConfigV1::default(),
            whip_pan: WhipPanConfigV1::default(),
            dolly_zoom: DollyZoomConfigV1::default(),
            crane: CraneConfigV1::default(),
            handheld: HandheldConfigV1::default(),
            trauma: TraumaConfigV1::default(),
            collision_padding: 0.1,
            rack_focus: RackFocusConfigV1::default(),
            adaptive_framing: AdaptiveFramingConfigV1::default(),
            lead_follow: LeadFollowConfigV1::default(),
            continuity: ContinuityConfigV1::default(),
            speed_ramp: SpeedRampConfigV1::default(),
            lens: LensConfigV1::default(),
            post_params: PostParamConfigV1::default(),
            base_fov: Rational::new(45, 1).unwrap(),
            base_focus_distance: Rational::new(10, 1).unwrap(),
        }
    }
}

impl MovementConfigV1 {
    fn validate_finite_values(&self) -> ProjectResult<()> {
        for (value, name) in [
            (self.orbital.radius, "orbital radius"),
            (self.orbital.angular_velocity_rad_per_sec, "orbital angular velocity"),
            (self.orbital.weight, "orbital weight"),
            (self.arc_pan.start_angle, "arc start angle"),
            (self.arc_pan.end_angle, "arc end angle"),
            (self.arc_pan.weight, "arc weight"),
            (self.whip_pan.shutter_angle_boost, "whip shutter boost"),
            (self.dolly_zoom.target_subject_half_height, "dolly target half height"),
            (self.dolly_zoom.max_distance, "dolly maximum distance"),
            (self.dolly_zoom.min_distance, "dolly minimum distance"),
            (self.dolly_zoom.max_rate, "dolly maximum rate"),
            (self.dolly_zoom.weight, "dolly weight"),
            (self.crane.weight, "crane weight"),
            (self.handheld.intensity, "handheld intensity"),
            (self.handheld.frequency, "handheld frequency"),
            (self.handheld.breathing, "handheld breathing"),
            (self.handheld.drift, "handheld drift"),
            (self.trauma.max_trauma, "maximum trauma"),
            (self.trauma.decay_radius, "trauma decay radius"),
            (self.trauma.decay_per_tick, "trauma decay per tick"),
            (self.trauma.intensity_scale, "trauma intensity scale"),
            (self.trauma.weight, "trauma weight"),
            (self.collision_padding, "collision padding"),
            (self.rack_focus.weight, "rack focus weight"),
            (self.adaptive_framing.margin, "framing margin"),
            (self.adaptive_framing.smoothing, "framing smoothing"),
            (self.adaptive_framing.weight, "framing weight"),
            (self.lead_follow.lead_weight, "lead weight"),
            (self.lead_follow.follow_smoothing, "follow smoothing"),
            (self.lead_follow.weight, "lead/follow weight"),
            (self.continuity.eyeline_tolerance_radians, "eyeline tolerance"),
            (self.continuity.screen_direction_weight, "screen direction weight"),
            (self.continuity.weight, "continuity weight"),
            (self.speed_ramp.min_scale, "minimum speed scale"),
            (self.speed_ramp.max_scale, "maximum speed scale"),
            (self.speed_ramp.weight, "speed ramp weight"),
            (self.lens.weight, "lens weight"),
            (self.post_params.motion_blur_shutter_deg, "motion blur shutter"),
            (self.post_params.dof_aperture, "DOF aperture"),
            (self.post_params.dof_focal_distance, "DOF focal distance"),
            (self.post_params.weight, "post parameter weight"),
        ] {
            finite(value, name)?;
        }
        for preset in &self.lens.presets {
            finite(preset.aperture, "lens preset aperture")?;
            finite(preset.focal_length, "lens preset focal length")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubjectSelectionV1 {
    pub primary: Option<NodeId>,
    pub secondary: Option<NodeId>,
    pub reason: SelectionReasonV1,
}

impl Default for SubjectSelectionV1 {
    fn default() -> Self {
        Self { primary: None, secondary: None, reason: SelectionReasonV1::Default }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowSpecV1 {
    pub subject: NodeId,
    pub lead_seconds: Rational,
    pub offset: [f64; 3],
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OccludingSegmentV1 {
    pub from: [f64; 2],
    pub to: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum CameraOverrideValueV1 {
    Position([f64; 3]),
    Orientation([f64; 4]),
    Fov(Rational),
    OrthoSize(Rational),
    CutTiming(FramePos),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraOverrideKeyV1 {
    pub at: FramePos,
    pub value: CameraOverrideValueV1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraChannelOverrideV1 {
    pub keys: Vec<CameraOverrideKeyV1>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraDistanceKeyV1 {
    pub at: FramePos,
    pub distance: Rational,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraMovementV1 {
    pub version: u32,
    pub config: MovementConfigV1,
    pub subjects: SubjectSelectionV1,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowSpecV1>,
    /// None means no sight geometry was supplied. Some(empty) is a clear scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occluders: Option<Vec<OccludingSegmentV1>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider_ids: Option<Vec<ColliderId>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occlusion_candidates: Vec<[f64; 2]>,
    /// Absolute planar fallback position. The camera keeps its evaluated depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obstruction_fallback: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channel_overrides: BTreeMap<String, CameraChannelOverrideV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focal_target: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub distance_keys: Vec<CameraDistanceKeyV1>,
}

impl Default for CameraMovementV1 {
    fn default() -> Self {
        Self {
            version: CAMERA_MOVEMENT_VERSION,
            config: MovementConfigV1::default(),
            subjects: SubjectSelectionV1::default(),
            follow: None,
            occluders: None,
            collider_ids: None,
            occlusion_candidates: Vec::new(),
            obstruction_fallback: None,
            channel_overrides: BTreeMap::new(),
            focal_target: None,
            distance_keys: Vec::new(),
        }
    }
}

impl CameraMovementV1 {
    pub fn validate_values(&self) -> ProjectResult<()> {
        let invalid = |message: &str| {
            ProjectError::Validation(format!(
                "camera movement v{}: {message}",
                self.version
            ))
        };
        if self.version != CAMERA_MOVEMENT_VERSION {
            return Err(invalid("unsupported version"));
        }
        if self.config.active_layers & !KNOWN_LAYERS != 0 {
            return Err(invalid("unknown movement layer bit"));
        }
        self.config.validate_finite_values()?;
        validate_fov(self.config.base_fov, "base FOV")?;
        positive_rational(self.config.base_focus_distance, "base focus distance")?;
        if let Some(follow) = &self.follow {
            if follow.subject.0.is_nil() {
                return Err(invalid("follow subject must not be nil"));
            }
            nonnegative_rational(follow.lead_seconds, "follow lead seconds")?;
            finite_vec(&follow.offset, "follow offset")?;
        }
        for segment in self.occluders.iter().flatten() {
            finite_vec(&segment.from, "occluder start")?;
            finite_vec(&segment.to, "occluder end")?;
        }
        for offset in &self.occlusion_candidates {
            finite_vec(offset, "occlusion candidate offset")?;
        }
        if let Some(fallback) = self.obstruction_fallback {
            finite_vec(&fallback, "obstruction fallback position")?;
        }
        if let Some(ids) = &self.collider_ids {
            let unique: std::collections::BTreeSet<_> = ids.iter().collect();
            if unique.len() != ids.len() {
                return Err(invalid("collider ids must be unique"));
            }
        }
        for (name, channel) in &self.channel_overrides {
            if name.is_empty() || channel.keys.is_empty() {
                return Err(invalid(
                    "channel overrides require a name and at least one key",
                ));
            }
            if channel.keys.windows(2).any(|pair| pair[0].at >= pair[1].at) {
                return Err(invalid("channel override keys must be strictly increasing"));
            }
            for key in &channel.keys {
                match &key.value {
                    CameraOverrideValueV1::Position(value) => {
                        finite_vec(value, "position override")?
                    }
                    CameraOverrideValueV1::Orientation(value) => {
                        finite_vec(value, "orientation override")?;
                        let norm = value
                            .iter()
                            .map(|component| component * component)
                            .sum::<f64>();
                        if (norm - 1.0).abs() > 1e-4 {
                            return Err(invalid(
                                "orientation override must be a unit quaternion",
                            ));
                        }
                    }
                    CameraOverrideValueV1::Fov(value) => {
                        validate_fov(*value, "override FOV")?
                    }
                    CameraOverrideValueV1::OrthoSize(value) => {
                        positive_rational(*value, "override ortho size")?
                    }
                    CameraOverrideValueV1::CutTiming(_) => {}
                }
            }
        }
        if self.distance_keys.windows(2).any(|pair| pair[0].at >= pair[1].at) {
            return Err(invalid("distance keys must be strictly increasing"));
        }
        for key in &self.distance_keys {
            positive_rational(key.distance, "authored camera distance")?;
        }

        let layers = self.config.active_layers;
        if layers & LAYER_ORBITAL != 0 {
            positive(self.config.orbital.radius, "orbital radius")?;
            finite(
                self.config.orbital.angular_velocity_rad_per_sec,
                "orbital angular velocity",
            )?;
            positive_rational(
                self.config.orbital.fallback_duration,
                "orbital fallback duration",
            )?;
            weight(self.config.orbital.weight, "orbital weight")?;
            require_subject(&self.subjects, layers, LAYER_ORBITAL, &invalid)?;
        }
        if layers & LAYER_ARC_PAN != 0 {
            finite(self.config.arc_pan.start_angle, "arc start angle")?;
            finite(self.config.arc_pan.end_angle, "arc end angle")?;
            positive_rational(self.config.arc_pan.duration, "arc duration")?;
            weight(self.config.arc_pan.weight, "arc weight")?;
        }
        if layers & LAYER_WHIP_PAN != 0 {
            positive_rational(self.config.whip_pan.arc, "whip arc")?;
            positive_rational(self.config.whip_pan.duration, "whip duration")?;
            nonnegative(self.config.whip_pan.shutter_angle_boost, "whip shutter boost")?;
        }
        if layers & LAYER_DOLLY_ZOOM != 0 {
            positive(
                self.config.dolly_zoom.target_subject_half_height,
                "dolly target half height",
            )?;
            positive(self.config.dolly_zoom.min_distance, "dolly minimum distance")?;
            positive(self.config.dolly_zoom.max_distance, "dolly maximum distance")?;
            if self.config.dolly_zoom.min_distance > self.config.dolly_zoom.max_distance {
                return Err(invalid("dolly minimum distance exceeds maximum distance"));
            }
            positive(self.config.dolly_zoom.max_rate, "dolly maximum rate")?;
            validate_fov(self.config.dolly_zoom.min_fov, "dolly minimum FOV")?;
            validate_fov(self.config.dolly_zoom.max_fov, "dolly maximum FOV")?;
            if self.config.dolly_zoom.min_fov > self.config.dolly_zoom.max_fov {
                return Err(invalid("dolly minimum FOV exceeds maximum FOV"));
            }
            weight(self.config.dolly_zoom.weight, "dolly weight")?;
            require_subject(&self.subjects, layers, LAYER_DOLLY_ZOOM, &invalid)?;
        }
        if layers & LAYER_CRANE != 0 {
            finite_rational(self.config.crane.boom_angle, "crane boom angle")?;
            positive_rational(self.config.crane.duration, "crane duration")?;
            weight(self.config.crane.weight, "crane weight")?;
        }
        if layers & LAYER_HANDHELD != 0 {
            nonnegative(self.config.handheld.intensity, "handheld intensity")?;
            positive(self.config.handheld.frequency, "handheld frequency")?;
            nonnegative(self.config.handheld.breathing, "handheld breathing")?;
            nonnegative(self.config.handheld.drift, "handheld drift")?;
        }
        if layers & LAYER_TRAUMA != 0 {
            positive(self.config.trauma.max_trauma, "maximum trauma")?;
            positive(self.config.trauma.decay_radius, "trauma decay radius")?;
            nonnegative(self.config.trauma.decay_per_tick, "trauma decay per tick")?;
            nonnegative(self.config.trauma.intensity_scale, "trauma intensity scale")?;
            weight(self.config.trauma.weight, "trauma weight")?;
        }
        if layers & LAYER_RACK_FOCUS != 0 {
            positive_rational(
                self.config.rack_focus.interpolation_duration,
                "rack focus duration",
            )?;
            weight(self.config.rack_focus.weight, "rack focus weight")?;
            if self.focal_target.is_none() {
                return Err(invalid("rack focus requires a focal target"));
            }
        }
        if layers & LAYER_COLLISION != 0 {
            nonnegative(self.config.collision_padding, "collision padding")?;
            if self.collider_ids.is_none() {
                return Err(invalid("collision requires an explicit collider id set"));
            }
        }
        if layers & LAYER_OCCLUSION != 0
            && self.occlusion_candidates.is_empty()
            && self.obstruction_fallback.is_none()
            && self.occluders.as_ref().is_none_or(|segments| !segments.is_empty())
        {
            return Err(invalid("occlusion requires an offset or fallback"));
        }
        if layers & LAYER_OCCLUSION != 0 {
            require_subject(&self.subjects, layers, LAYER_OCCLUSION, &invalid)?;
        }
        if layers & LAYER_ADAPTIVE_FRAME != 0 {
            nonnegative(self.config.adaptive_framing.margin, "framing margin")?;
            smoothing(self.config.adaptive_framing.smoothing, "framing smoothing")?;
            weight(self.config.adaptive_framing.weight, "framing weight")?;
            require_subject(&self.subjects, layers, LAYER_ADAPTIVE_FRAME, &invalid)?;
        }
        if layers & LAYER_LEAD_FOLLOW != 0 {
            nonnegative(self.config.lead_follow.lead_weight, "lead weight")?;
            smoothing(self.config.lead_follow.follow_smoothing, "follow smoothing")?;
            weight(self.config.lead_follow.weight, "lead/follow weight")?;
            require_subject(&self.subjects, layers, LAYER_LEAD_FOLLOW, &invalid)?;
        }
        if layers & LAYER_CONTINUITY != 0 {
            positive(
                self.config.continuity.eyeline_tolerance_radians,
                "eyeline tolerance",
            )?;
            nonnegative(
                self.config.continuity.screen_direction_weight,
                "screen direction weight",
            )?;
            weight(self.config.continuity.weight, "continuity weight")?;
            require_subject(&self.subjects, layers, LAYER_CONTINUITY, &invalid)?;
        }
        if layers & LAYER_SPEED_RAMP != 0 {
            if self.config.speed_ramp.curve == SpeedRampCurveV1::Table {
                return Err(invalid("table speed ramp has no authored table payload"));
            }
            positive(self.config.speed_ramp.min_scale, "minimum speed scale")?;
            positive(self.config.speed_ramp.max_scale, "maximum speed scale")?;
            if self.config.speed_ramp.min_scale > self.config.speed_ramp.max_scale {
                return Err(invalid("minimum speed scale exceeds maximum speed scale"));
            }
            weight(self.config.speed_ramp.weight, "speed ramp weight")?;
        }
        if layers & LAYER_LENS != 0 {
            if self.config.lens.presets.is_empty()
                || self.config.lens.active_preset >= self.config.lens.presets.len()
            {
                return Err(invalid("lens active preset is out of range"));
            }
            positive_rational(
                self.config.lens.transition_duration,
                "lens transition duration",
            )?;
            weight(self.config.lens.weight, "lens weight")?;
            for preset in &self.config.lens.presets {
                if preset.name.is_empty() {
                    return Err(invalid("lens preset name must not be empty"));
                }
                validate_fov(preset.fov, "lens preset FOV")?;
                positive(preset.aperture, "lens preset aperture")?;
                positive(preset.focal_length, "lens preset focal length")?;
                if !(Rational::zero()..=Rational::new(360, 1).unwrap())
                    .contains(&preset.shutter_angle)
                {
                    return Err(invalid("lens preset shutter angle must be in [0, 360]"));
                }
            }
        }
        if layers & LAYER_POST_PARAMS != 0 {
            if !(0.0..=360.0).contains(&self.config.post_params.motion_blur_shutter_deg) {
                return Err(invalid("motion blur shutter must be in [0, 360]"));
            }
            nonnegative(self.config.post_params.dof_aperture, "DOF aperture")?;
            positive(self.config.post_params.dof_focal_distance, "DOF focal distance")?;
            weight(self.config.post_params.weight, "post parameter weight")?;
        }
        Ok(())
    }

    pub(crate) fn validate_references(&self, scene: &SceneData) -> ProjectResult<()> {
        let invalid = |message: &str| ProjectError::Validation(message.into());
        for node in [self.subjects.primary, self.subjects.secondary, self.focal_target]
            .into_iter()
            .flatten()
        {
            require_node(scene, node, &invalid)?;
        }
        if let Some(center) = self.config.orbital.center_node {
            require_node(scene, center, &invalid)?;
        }
        if let Some(follow) = &self.follow {
            require_node(scene, follow.subject, &invalid)?;
        }
        if let Some(ids) = &self.collider_ids {
            for id in ids {
                let shape = scene.colliders.get(id).ok_or_else(|| {
                    invalid(&format!("camera movement collider {id:?} missing from scene"))
                })?;
                if !shape.valid_camera_geometry() {
                    return Err(invalid(&format!(
                        "invalid camera collider geometry {id:?}"
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WipeShapeV1 {
    Linear,
    Radial,
    Iris,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ShotTransitionV1 {
    HardCut,
    CrossFade { duration: Rational },
    Wipe { shape: WipeShapeV1, duration: Rational },
    MatchCut { tolerance: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShotV1 {
    pub id: Uuid,
    pub camera: NodeId,
    pub start: FramePos,
    pub end: FramePos,
    pub priority: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_out: Option<ShotTransitionV1>,
    pub simulate_when_inactive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_override: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShotBoardV1 {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<ShotV1>,
}

impl Default for ShotBoardV1 {
    fn default() -> Self {
        Self { version: SHOT_BOARD_VERSION, shots: Vec::new() }
    }
}

impl ShotBoardV1 {
    pub fn is_empty(&self) -> bool {
        self.shots.is_empty()
    }

    pub fn validate(&self, scene: &SceneData) -> ProjectResult<()> {
        let invalid = |message: &str| {
            ProjectError::Validation(format!("shot board v{}: {message}", self.version))
        };
        if self.version != SHOT_BOARD_VERSION {
            return Err(invalid("unsupported version"));
        }
        let mut ids = BTreeSet::new();
        for shot in &self.shots {
            if shot.id.is_nil() {
                return Err(invalid("shot id must not be nil"));
            }
            if !ids.insert(shot.id) {
                return Err(invalid("duplicate shot id"));
            }
            if shot.start >= shot.end {
                return Err(invalid("shot start must precede end"));
            }
            if !scene.nodes.contains_key(&shot.camera)
                || !scene.authored_cameras.contains_key(&shot.camera)
                || !scene.nodes[&shot.camera]
                    .properties
                    .get(crate::property::PROPERTY_CAMERA)
                    .and_then(|track| track.default.clone())
                    .is_some_and(|value| value == crate::PropertyValue::Bool(true))
            {
                return Err(invalid(&format!(
                    "shot {} references an unknown authored camera {}",
                    shot.id, shot.camera
                )));
            }
            if let Some(transition) = &shot.transition_out {
                match transition {
                    ShotTransitionV1::HardCut => {}
                    ShotTransitionV1::CrossFade { duration }
                    | ShotTransitionV1::Wipe { duration, .. } => {
                        positive_rational(*duration, "transition duration")?
                    }
                    ShotTransitionV1::MatchCut { tolerance } => {
                        nonnegative(*tolerance, "match cut tolerance")?
                    }
                }
            }
        }
        if self
            .shots
            .windows(2)
            .any(|pair| (pair[0].start, pair[0].id) >= (pair[1].start, pair[1].id))
        {
            return Err(invalid("shots must be ordered by start and id"));
        }
        for shot in &self.shots {
            let active = self
                .shots
                .iter()
                .filter(|other| shot.start >= other.start && shot.start <= other.end)
                .count();
            if active > 2 {
                return Err(invalid("more than two shots overlap"));
            }
            for other in &self.shots {
                let overlaps = shot.start <= other.end && other.start <= shot.end;
                let earlier = (shot.start, shot.id) < (other.start, other.id);
                if overlaps && earlier && shot.transition_out.is_none() {
                    return Err(invalid(
                        "overlapping shots require an outgoing transition",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn require_subject(
    subjects: &SubjectSelectionV1,
    layers: u32,
    layer: u32,
    invalid: &dyn Fn(&str) -> ProjectError,
) -> ProjectResult<()> {
    if layers & layer != 0 && subjects.primary.is_none() {
        return Err(invalid("enabled layer requires a primary subject"));
    }
    Ok(())
}

fn require_node(
    scene: &SceneData,
    node: NodeId,
    invalid: &dyn Fn(&str) -> ProjectError,
) -> ProjectResult<()> {
    if !scene.nodes.contains_key(&node) {
        return Err(invalid(&format!("camera movement node {node} missing from scene")));
    }
    Ok(())
}

fn finite(value: f64, name: &str) -> ProjectResult<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!("camera movement: {name} must be finite")))
    }
}

fn finite_vec<const N: usize>(values: &[f64; N], name: &str) -> ProjectResult<()> {
    if values.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!("camera movement: {name} must be finite")))
    }
}

fn finite_rational(value: Rational, name: &str) -> ProjectResult<()> {
    finite(value.to_f64(), name)
}

fn positive(value: f64, name: &str) -> ProjectResult<()> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!(
            "camera movement: {name} must be positive and finite"
        )))
    }
}

fn nonnegative(value: f64, name: &str) -> ProjectResult<()> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!(
            "camera movement: {name} must be nonnegative and finite"
        )))
    }
}

fn positive_rational(value: Rational, name: &str) -> ProjectResult<()> {
    if value > Rational::zero() {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!("camera movement: {name} must be positive")))
    }
}

fn nonnegative_rational(value: Rational, name: &str) -> ProjectResult<()> {
    if value >= Rational::zero() {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!(
            "camera movement: {name} must be nonnegative"
        )))
    }
}

fn weight(value: f64, name: &str) -> ProjectResult<()> {
    nonnegative(value, name)
}

fn smoothing(value: f64, name: &str) -> ProjectResult<()> {
    if value.is_finite() && (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!("camera movement: {name} must be in [0, 1]")))
    }
}

fn validate_fov(value: Rational, name: &str) -> ProjectResult<()> {
    let degrees = value.to_f64();
    if degrees.is_finite() && (1.0..140.0).contains(&degrees) {
        Ok(())
    } else {
        Err(ProjectError::Validation(format!(
            "camera movement: {name} must be in (1, 140)"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NodeData, PropertyTrack, PropertyValue};

    fn fixture() -> (SceneData, NodeId, NodeId, AuthoredCamera) {
        let camera_node = NodeId::from_u128(2);
        let subject = NodeId::from_u128(3);
        let mut scene = SceneData::new("camera");
        scene.nodes.insert(
            camera_node,
            NodeData {
                name: "camera".into(),
                parent: None,
                asset: None,
                properties: [(
                    crate::property::PROPERTY_CAMERA.into(),
                    PropertyTrack {
                        default: Some(PropertyValue::Bool(true)),
                        keys: vec![],
                    },
                )]
                .into(),
            },
        );
        scene.nodes.insert(
            subject,
            NodeData {
                name: "subject".into(),
                parent: None,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
        scene.colliders.insert(
            ColliderId::from_u64(1),
            crate::schema::secondary::ColliderShape::Sphere {
                center: [0.0, 0.0],
                radius: 1.0,
            },
        );
        let camera = AuthoredCamera {
            projection: ProjectionMode::Perspective,
            ortho_height: Rational::new(10, 1).unwrap(),
            near: 0.1,
            far: 100.0,
            close_up: false,
            keys: vec![CameraKey {
                at: FramePos::zero(),
                position: [0.0, 0.0, -5.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.0,
                fov_vertical: Rational::new(45, 1).unwrap(),
                easing: Easing::Linear,
            }],
            movement: None,
            plan: None,
        };
        scene.authored_cameras.insert(camera_node, camera.clone());
        (scene, camera_node, subject, camera)
    }

    #[test]
    fn optional_advanced_inputs_validate_and_legacy_fields_remain_omitted() {
        let (scene, _, subject, mut camera) = fixture();
        let legacy = serde_json::to_value(&camera).unwrap();
        assert!(legacy.get("movement").is_none());
        assert!(serde_json::to_value(&scene).unwrap().get("shot_board").is_none());
        let mut movement = CameraMovementV1::default();
        movement.config.active_layers = LAYER_ORBITAL;
        movement.subjects.primary = Some(subject);
        movement.config.orbital.center_node = Some(subject);
        camera.movement = Some(Box::new(movement));
        camera.validate_for_scene(&scene).unwrap();
    }

    #[test]
    fn enabled_layers_reject_invalid_inputs() {
        let subject = NodeId::from_u128(2);
        type Case<'a> = Box<dyn Fn(&mut CameraMovementV1) + 'a>;
        let cases: Vec<Case<'_>> = vec![
            Box::new(|wire| {
                wire.config.active_layers = LAYER_ORBITAL;
                wire.subjects.primary = Some(subject);
                wire.config.orbital.radius = 0.0;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_SPEED_RAMP;
                wire.config.speed_ramp.min_scale = 0.0;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_COLLISION;
                wire.collider_ids = None;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_OCCLUSION;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_OCCLUSION;
                wire.occlusion_candidates = vec![[0.25, 2.5]];
            }),
            Box::new(|wire| {
                wire.config.orbital.radius = f64::NAN;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_RACK_FOCUS;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_LENS;
                wire.config.lens.active_preset = 99;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_POST_PARAMS;
                wire.config.post_params.motion_blur_shutter_deg = f64::NAN;
            }),
            Box::new(|wire| {
                wire.config.active_layers = LAYER_ADAPTIVE_FRAME;
                wire.subjects.primary = Some(subject);
                wire.config.adaptive_framing.smoothing = 1.1;
            }),
            Box::new(|wire| {
                wire.config.active_layers = 1 << 31;
            }),
        ];
        for mutate in cases {
            let mut wire = CameraMovementV1::default();
            mutate(&mut wire);
            assert!(wire.validate_values().is_err(), "case {wire:?}");
        }
    }

    #[test]
    fn camera_post_accepts_zero_aperture_and_shutter() {
        let mut movement = CameraMovementV1::default();
        movement.config.active_layers = LAYER_POST_PARAMS;
        movement.config.post_params.dof_aperture = 0.0;
        movement.config.post_params.motion_blur_shutter_deg = 0.0;
        movement.validate_values().unwrap();
        movement.config.post_params.dof_aperture = -0.1;
        assert!(movement.validate_values().is_err());
    }

    #[test]
    fn obstruction_sources_and_fallback_round_trip_and_validate() {
        use crate::schema::secondary::ColliderShape;
        let (mut scene, _, subject, mut camera) = fixture();
        let old = serde_json::to_value(CameraMovementV1::default()).unwrap();
        assert!(old.get("occluders").is_none());

        let mut movement = CameraMovementV1::default();
        movement.config.active_layers = LAYER_COLLISION | LAYER_OCCLUSION;
        movement.subjects.primary = Some(subject);
        movement.collider_ids = Some(vec![]);
        movement.occluders = Some(vec![]);
        movement.occlusion_candidates = vec![[0.25, 2.5]];
        movement.obstruction_fallback = Some([13.0, -8.0]);
        let wire = serde_json::to_value(&movement).unwrap();
        assert_eq!(wire["occluders"], serde_json::json!([]));
        assert_eq!(serde_json::from_value::<CameraMovementV1>(wire).unwrap(), movement);
        camera.movement = Some(Box::new(movement.clone()));
        camera.validate_for_scene(&scene).unwrap();

        movement.obstruction_fallback = Some([f64::NAN, 0.0]);
        assert!(movement.validate_values().is_err());
        movement.obstruction_fallback = None;
        let id = ColliderId::from_u64(33);
        movement.collider_ids = Some(vec![id]);
        scene
            .colliders
            .insert(id, ColliderShape::Ellipsoid { center: [0.0; 2], radii: [0.0, 4.0] });
        camera.movement = Some(Box::new(movement));
        assert!(camera.validate_for_scene(&scene).is_err());
    }

    #[test]
    fn movement_references_must_exist_in_the_scene() {
        let (scene, _, subject, mut camera) = fixture();
        let mut movement = CameraMovementV1::default();
        movement.config.active_layers = LAYER_ORBITAL | LAYER_COLLISION;
        movement.subjects.primary = Some(subject);
        movement.collider_ids = Some(vec![ColliderId::from_u64(1)]);
        camera.movement = Some(Box::new(movement.clone()));
        camera.validate_for_scene(&scene).unwrap();

        movement.subjects.primary = Some(NodeId::from_u128(99));
        camera.movement = Some(Box::new(movement.clone()));
        assert!(camera.validate_for_scene(&scene).is_err());
        movement.subjects.primary = Some(subject);
        movement.collider_ids = Some(vec![ColliderId::from_u64(99)]);
        camera.movement = Some(Box::new(movement));
        assert!(camera.validate_for_scene(&scene).is_err());
    }

    #[test]
    fn shot_board_limits_inclusive_overlap_and_requires_transitions() {
        let (mut scene, camera, _, _) = fixture();
        let shot = |id: u128, start: i64, end: i64| ShotV1 {
            id: NodeId::from_u128(id).0,
            camera,
            start: FramePos::new(start, Rational::zero()).unwrap(),
            end: FramePos::new(end, Rational::zero()).unwrap(),
            priority: 0,
            transition_out: None,
            simulate_when_inactive: false,
            rig_override: None,
        };
        scene.shot_board.shots = vec![shot(10, 0, 10), shot(11, 10, 20)];
        assert!(scene.shot_board.validate(&scene).is_err());
        scene.shot_board.shots[0].transition_out = Some(ShotTransitionV1::HardCut);
        scene.shot_board.validate(&scene).unwrap();
        scene.shot_board.shots.push(shot(12, 10, 15));
        assert!(scene.shot_board.validate(&scene).is_err());
        scene.shot_board.shots.truncate(2);
        scene.shot_board.shots[1].camera = NodeId::from_u128(99);
        assert!(scene.shot_board.validate(&scene).is_err());
    }

    #[test]
    fn versioned_wire_rejects_unknown_fields() {
        let json = serde_json::json!({
            "version": 1,
            "config": {},
            "subjects": {"primary": null, "secondary": null, "reason": "default"},
            "unexpected": true
        });
        assert!(serde_json::from_value::<CameraMovementV1>(json).is_err());
    }
}
