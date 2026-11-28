use crate::choreography::{OverrideValue, SelectionReason, SubjectSelection};
use crate::component::FollowSpec;
use crate::handheld::HandheldSpec;
use crate::movement::config::{
    AdaptiveFramingConfig, ArcPanConfig, ContinuityConfig, CraneConfig, DollyZoomConfig,
    LayerMask, LeadFollowConfig, LensConfig, LensPreset, OrbitalConfig, PostParamConfig,
    RackFocusConfig, SpeedRampConfig, SpeedRampCurve, StreamKey, TraumaConfig,
};
use crate::params::ProjectionMode;
use crate::track::{interpolate_camera_keys, CameraKeyframe};
use crate::transitions::{ShotBoard, ShotSpec, TransitionSpec, WipeShape};
use crate::{
    CameraError, CameraId, CameraParams, CameraPose, CameraResult, Easing, MovementConfig,
    ShotId, WhipPanSpec,
};
use anim_core::{domain_hash, FramePos, NodeId, Rational};
use anim_project::schema::camera::{
    AuthoredCamera, CameraChannelOverrideV1, CameraKey, CameraMovementEasingV1,
    CameraMovementV1, CameraOverrideValueV1, MovementConfigV1,
    ProjectionMode as AuthoredProjection, SelectionReasonV1, ShotBoardV1, ShotTransitionV1,
    ShotV1, SpeedRampCurveV1, WipeShapeV1,
};
use anim_project::schema::secondary::ColliderId;
use anim_sim::SimTick;
use glam::{DQuat, DVec2, DVec3, Mat4, Quat, Vec3};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredCameraSample {
    pub pose: CameraPose,
    pub params: CameraParams,
    pub view: Mat4,
    pub projection: Mat4,
    pub view_proj: Mat4,
    pub optics: Option<anim_core::camera_optics::CameraOptics>,
}

pub fn sample_authored_camera(
    camera: &AuthoredCamera,
    at: FramePos,
    aspect: Rational,
) -> CameraResult<AuthoredCameraSample> {
    camera.validate().map_err(|error| CameraError::InvalidTrack(error.to_string()))?;
    let to_key = |key: &CameraKey| CameraKeyframe {
        time: key.at,
        position: Vec3::from_array(key.position),
        rotation: Quat::from_array(key.rotation).normalize(),
        roll: f64::from(key.roll),
        fov_vertical: key.fov_vertical,
        easing: match key.easing {
            anim_project::Easing::Linear => Easing::Linear,
            anim_project::Easing::Step => Easing::Step,
            anim_project::Easing::Smooth => Easing::EaseInOut,
        },
    };
    let plan = camera.plan.as_ref().filter(|plan| plan.start <= at && at < plan.end);
    let keys = plan.map_or(&camera.keys, |plan| &plan.keys);
    let next = keys.partition_point(|key| key.at < at);
    let key = match (next.checked_sub(1).and_then(|i| keys.get(i)), keys.get(next)) {
        (Some(left), Some(right))
            if left.easing == anim_project::Easing::Step && at < right.at =>
        {
            to_key(left)
        }
        (Some(left), Some(right)) => {
            interpolate_camera_keys(&to_key(left), &to_key(right), at)
        }
        (Some(key), None) | (None, Some(key)) => to_key(key),
        (None, None) => {
            return Err(CameraError::InvalidTrack("camera track has no sample".into()))
        }
    };
    let pose = CameraPose {
        position: key.position,
        rotation: key.rotation,
        roll: key.roll,
        ..CameraPose::default()
    };
    let params = CameraParams {
        projection: match camera.projection {
            AuthoredProjection::Perspective => ProjectionMode::Perspective,
            AuthoredProjection::Orthographic => ProjectionMode::Orthographic,
        },
        position: key.position,
        rotation: key.rotation,
        roll: key.roll,
        fov_vertical: key.fov_vertical,
        ortho_size: plan
            .and_then(|plan| plan.ortho_keys.iter().rev().find(|key| key.at <= at))
            .map_or(camera.ortho_height, |key| key.height),
        aspect,
        near: f64::from(camera.near),
        far: f64::from(camera.far),
        ..CameraParams::default()
    };
    authored_sample(pose, params, None)
}

/// Assemble matrices and post optics from the same evaluated movement tick.
pub fn sample_movement_camera(
    frame: &crate::MovementFrame,
    base: &CameraParams,
    layers: LayerMask,
) -> CameraResult<AuthoredCameraSample> {
    let pose = frame.pose;
    let params = CameraParams {
        position: pose.position,
        rotation: pose.rotation,
        roll: pose.roll,
        fov_vertical: frame.fov,
        ortho_size: frame.ortho_size,
        focus_distance: frame.focus_distance,
        aperture_f: frame.aperture,
        shutter_angle: frame.shutter_angle,
        ..base.clone()
    };
    authored_sample(pose, params, frame.camera_optics(layers))
}

fn authored_sample(
    pose: CameraPose,
    params: CameraParams,
    optics: Option<anim_core::camera_optics::CameraOptics>,
) -> CameraResult<AuthoredCameraSample> {
    let matrices = authored_view_projection(&pose, &params, params.aspect)?;
    Ok(AuthoredCameraSample {
        pose,
        params,
        view: matrices.view,
        projection: matrices.projection,
        view_proj: matrices.view_proj,
        optics,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredCameraMatrices {
    pub view: Mat4,
    pub projection: Mat4,
    pub view_proj: Mat4,
}

pub fn authored_view_projection(
    pose: &CameraPose,
    params: &CameraParams,
    aspect: Rational,
) -> CameraResult<AuthoredCameraMatrices> {
    let view = crate::view_matrix(pose);
    let projection = crate::projection_matrix(params, aspect)?;
    // Authored cameras look along +Z; WGPU's lens helper projects -Z.
    let view_proj = projection * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0)) * view;
    if !view_proj.is_finite() {
        return Err(CameraError::InvalidTrack("nonfinite view projection".into()));
    }
    Ok(AuthoredCameraMatrices { view, projection, view_proj })
}

pub const CAMERA_STREAM_DOMAIN: &str = "anim_camera.authored.camera_stream.v1";
pub const SHOT_ID_DOMAIN: &str = "anim_camera.authored.shot_id.v1";

pub use crate::movement::occlusion::Occluder as OccludingSegment;

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelOverrideKey {
    pub at: FramePos,
    pub value: OverrideValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredDistanceKey {
    pub at: FramePos,
    pub distance: Rational,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredMovement {
    pub config: MovementConfig,
    pub subjects: SubjectSelection,
    pub follow: Option<FollowSpec>,
    pub occluders: Option<Vec<OccludingSegment>>,
    pub collider_ids: Option<Vec<ColliderId>>,
    pub occlusion_candidates: Vec<DVec2>,
    pub obstruction_fallback: Option<DVec2>,
    pub channel_overrides: BTreeMap<String, Vec<ChannelOverrideKey>>,
    pub focal_target: Option<NodeId>,
    pub distance_keys: Vec<AuthoredDistanceKey>,
}

/// Project-space inputs delivered after the scene and simulation have stepped.
/// Geometry is grouped by subject, with rigid corners and skinned vertices in
/// the same world coordinate system as the authored camera.
pub struct AuthoredMovementTick<'a> {
    pub base: &'a crate::MovementInput,
    pub params: &'a CameraParams,
    pub frame_rate: anim_core::FrameRate,
    pub tick_seconds: Rational,
    pub subjects: &'a [crate::movement::SubjectGeometry<'a>],
    pub impacts: &'a [crate::movement::MovementImpact],
}

impl AuthoredMovement {
    pub fn evaluate_input<'a>(
        &self,
        tick: AuthoredMovementTick<'a>,
    ) -> CameraResult<crate::movement::EvaluatedMovementInput<'a>> {
        self.evaluate_input_in_scene(tick, None)
    }

    pub fn evaluate_input_in_scene<'a>(
        &self,
        tick: AuthoredMovementTick<'a>,
        scene: Option<&anim_project::SceneData>,
    ) -> CameraResult<crate::movement::EvaluatedMovementInput<'a>> {
        use crate::movement::{EvaluatedMovementInput, ProtectedChannels};
        let at = tick.base.snapshot.position;
        let start = tick.base.segment.start;
        // Offscreen simulation keeps integrating causal layers while
        // shot-relative curves hold their first or last authored value.
        let shot_frames = frame_offset(at.clamp(start, tick.base.segment.end), start)?;
        let shot_duration_frames = frame_offset(tick.base.segment.end, start)?;
        let seconds_per_frame =
            Rational::new(tick.frame_rate.den.into(), tick.frame_rate.num.into())
                .map_err(|error| CameraError::InvalidTrack(error.to_string()))?;
        let find = |id| tick.subjects.iter().find(|geometry| geometry.id == id).copied();
        let selected = &tick.base.segment.subject;
        let primary = selected.primary.or(self.subjects.primary).and_then(find);
        let secondary = selected.secondary.or(self.subjects.secondary).and_then(find);
        let orbit = match self.config.orbital.center_node {
            Some(id) => find(id),
            None => primary,
        };
        let (follow, follow_offset, lead_seconds) = match &self.follow {
            Some(spec) if spec.enabled => {
                (find(spec.subject), spec.offset.as_dvec3(), spec.lead_seconds)
            }
            Some(_) => (None, DVec3::ZERO, Rational::zero()),
            None => (primary, DVec3::ZERO, Rational::zero()),
        };
        let focal_target = self.focal_target.and_then(find).map(|subject| subject.origin);
        let mut protected = ProtectedChannels::default();
        for keys in self.channel_overrides.values() {
            let right = keys.partition_point(|key| key.at < at);
            let left = right.saturating_sub(1);
            let Some(a) = keys.get(left) else { continue };
            let b = keys.get(right).unwrap_or(a);
            let fraction = if a.at == b.at {
                0.0
            } else {
                frame_offset(at, a.at)?
                    .checked_div(frame_offset(b.at, a.at)?)
                    .map_err(|error| CameraError::InvalidTrack(error.to_string()))?
                    .to_f64()
            };
            let (a, b) = (&a.value, &b.value);
            match (a, b) {
                (OverrideValue::Position(a), OverrideValue::Position(b)) => {
                    assign_override(&mut protected.position, a.lerp(*b, fraction))?;
                }
                (OverrideValue::Orientation(a), OverrideValue::Orientation(b)) => {
                    assign_override(&mut protected.orientation, a.slerp(*b, fraction))?;
                }
                (OverrideValue::Fov(a), OverrideValue::Fov(b)) => {
                    assign_override(
                        &mut protected.fov,
                        interpolate_scalar(*a, *b, fraction)?,
                    )?;
                }
                (OverrideValue::OrthoSize(a), OverrideValue::OrthoSize(b)) => {
                    assign_override(
                        &mut protected.ortho_size,
                        interpolate_scalar(*a, *b, fraction)?,
                    )?;
                }
                (OverrideValue::CutTiming(_), OverrideValue::CutTiming(_)) => {}
                _ => {
                    return Err(CameraError::InvalidTrack(
                        "mixed camera override channel".into(),
                    ))
                }
            }
        }

        let phase = crate::movement::speed_ramp::movement_phase(
            &self.config,
            shot_frames,
            shot_duration_frames,
        );
        let distance = if self.config.active_layers.contains(LayerMask::DOLLY_ZOOM) {
            self.distance_at(start, phase)?
        } else {
            None
        };
        Ok(EvaluatedMovementInput {
            base: tick.base,
            params: tick.params,
            shot_frames,
            shot_duration_frames,
            seconds_per_frame,
            tick_seconds: tick.tick_seconds,
            primary,
            secondary,
            orbit,
            follow,
            follow_offset,
            lead_seconds,
            focal_target,
            impacts: tick.impacts,
            protected,
            distance,
            obstructions: self.obstruction_geometry(scene)?,
        })
    }

    fn obstruction_geometry(
        &self,
        scene: Option<&anim_project::SceneData>,
    ) -> CameraResult<crate::movement::ObstructionGeometry> {
        use crate::movement::{
            collision::CameraCollider, ColliderSource, ObstructionGeometry,
        };
        if !self
            .config
            .active_layers
            .intersects(LayerMask::COLLISION | LayerMask::OCCLUSION)
        {
            return Ok(ObstructionGeometry::default());
        }
        let colliders = match (scene, &self.collider_ids) {
            (_, Some(ids)) if ids.is_empty() => ColliderSource::Known(Vec::new()),
            (Some(scene), Some(ids)) => {
                let mut ids = ids.clone();
                ids.sort_unstable();
                let mut colliders = Vec::with_capacity(ids.len());
                for id in ids {
                    let Some(shape) = scene.colliders.get(&id) else {
                        return Ok(ObstructionGeometry {
                            colliders: ColliderSource::Missing(id),
                            occluders: self.occluders.clone(),
                            offsets: self.occlusion_candidates.clone(),
                            fallback: self.obstruction_fallback,
                        });
                    };
                    colliders.push(CameraCollider::from_authored(id, *shape)?);
                }
                ColliderSource::Known(colliders)
            }
            _ => ColliderSource::Unavailable,
        };
        Ok(ObstructionGeometry {
            colliders,
            occluders: self.occluders.clone(),
            offsets: self.occlusion_candidates.clone(),
            fallback: self.obstruction_fallback,
        })
    }

    fn distance_at(&self, start: FramePos, phase: f64) -> CameraResult<Option<f64>> {
        let mut left = None;
        for key in &self.distance_keys {
            let time = frame_offset(key.at, start)?.to_f64();
            let value = key.distance.to_f64();
            if time >= phase {
                return Ok(Some(match left {
                    Some((previous_time, previous_value)) => {
                        let t = (phase - previous_time) / (time - previous_time);
                        previous_value + (value - previous_value) * t
                    }
                    None => value,
                }));
            }
            left = Some((time, value));
        }
        Ok(left.map(|(_, value)| value))
    }
}

fn assign_override<T>(channel: &mut Option<T>, value: T) -> CameraResult<()> {
    if channel.is_some() {
        return Err(CameraError::InvalidTrack("duplicate protected camera channel".into()));
    }
    *channel = Some(value);
    Ok(())
}

fn interpolate_scalar(a: Rational, b: Rational, t: f64) -> CameraResult<Rational> {
    if t == 0.0 {
        Ok(a)
    } else if t == 1.0 {
        Ok(b)
    } else {
        crate::movement::evaluated::scalar(a.to_f64() + (b.to_f64() - a.to_f64()) * t)
    }
}

fn frame_offset(at: FramePos, start: FramePos) -> CameraResult<Rational> {
    Rational::new(i128::from(at.frame()) - i128::from(start.frame()), 1)
        .and_then(|whole| whole.checked_add(*at.subframe()))
        .and_then(|value| value.checked_sub(*start.subframe()))
        .map_err(|error| CameraError::InvalidTrack(error.to_string()))
}

pub fn camera_stream_id(node: NodeId) -> u64 {
    let digest = domain_hash(CAMERA_STREAM_DOMAIN, node.0.as_bytes());
    u64::from_le_bytes(digest[..8].try_into().expect("eight-byte digest prefix"))
}

pub fn movement_from_wire(
    node: NodeId,
    wire: &CameraMovementV1,
) -> CameraResult<AuthoredMovement> {
    wire.validate_values()
        .map_err(|error| CameraError::MigrationFailed(error.to_string()))?;
    let follow = if let Some(follow) = &wire.follow {
        let offset = follow.offset.map(|value| value as f32);
        if !offset.iter().all(|value| value.is_finite()) {
            return Err(CameraError::MigrationFailed(
                "follow offset is outside the f32 range".into(),
            ));
        }
        Some(FollowSpec {
            subject: follow.subject,
            lead_seconds: follow.lead_seconds,
            offset: Vec3::from_array(offset),
            enabled: follow.enabled,
        })
    } else {
        None
    };
    Ok(AuthoredMovement {
        config: movement_config_from_wire(node, &wire.config)?,
        subjects: SubjectSelection {
            primary: wire.subjects.primary,
            secondary: wire.subjects.secondary,
            reason: match wire.subjects.reason {
                SelectionReasonV1::Authored => SelectionReason::Authored,
                SelectionReasonV1::CombatActive => SelectionReason::CombatActive,
                SelectionReasonV1::Contact => SelectionReason::Contact,
                SelectionReasonV1::AnimationBeat => SelectionReason::AnimationBeat,
                SelectionReasonV1::Default => SelectionReason::Default,
            },
        },
        follow,
        occluders: wire.occluders.as_ref().map(|segments| {
            segments
                .iter()
                .map(|segment| OccludingSegment {
                    from: DVec2::from_array(segment.from),
                    to: DVec2::from_array(segment.to),
                })
                .collect()
        }),
        collider_ids: wire.collider_ids.clone(),
        occlusion_candidates: wire
            .occlusion_candidates
            .iter()
            .map(|offset| DVec2::from_array(*offset))
            .collect(),
        obstruction_fallback: wire.obstruction_fallback.map(DVec2::from_array),
        channel_overrides: wire
            .channel_overrides
            .iter()
            .map(|(name, channel)| (name.clone(), channel_keys_from_wire(channel)))
            .collect(),
        focal_target: wire.focal_target,
        distance_keys: wire
            .distance_keys
            .iter()
            .map(|key| AuthoredDistanceKey { at: key.at, distance: key.distance })
            .collect(),
    })
}

pub fn scene_camera_ids(
    cameras: &BTreeMap<NodeId, AuthoredCamera>,
) -> CameraResult<BTreeMap<NodeId, u64>> {
    let mut stream_owners = BTreeMap::new();
    let mut ids = BTreeMap::new();
    for node in cameras.keys() {
        let id = camera_stream_id(*node);
        insert_unique(&mut stream_owners, id, *node, "camera stream")?;
        ids.insert(*node, id);
    }
    Ok(ids)
}

pub fn shot_board_from_wire(
    wire: &ShotBoardV1,
    cameras: &BTreeMap<NodeId, AuthoredCamera>,
) -> CameraResult<ShotBoard> {
    if wire.version != anim_project::schema::camera::SHOT_BOARD_VERSION {
        return Err(CameraError::MigrationFailed(format!(
            "unsupported shot board version {}",
            wire.version
        )));
    }
    let camera_ids = scene_camera_ids(cameras)?;
    let mut shot_owners = BTreeMap::new();
    let mut shots = Vec::with_capacity(wire.shots.len());
    for shot in &wire.shots {
        let digest = domain_hash(SHOT_ID_DOMAIN, shot.id.as_bytes());
        let id =
            u64::from_le_bytes(digest[..8].try_into().expect("eight-byte digest prefix"));
        insert_unique(&mut shot_owners, id, shot.id, "shot id")?;
        shots.push(shot_from_wire(shot, id, &camera_ids)?);
    }
    Ok(ShotBoard { shots })
}

fn movement_config_from_wire(
    node: NodeId,
    wire: &MovementConfigV1,
) -> CameraResult<MovementConfig> {
    let active_layers = LayerMask::from_bits(wire.active_layers)
        .ok_or_else(|| CameraError::MigrationFailed("unknown movement layer bit".into()))?;
    Ok(MovementConfig {
        active_layers,
        stream_key: StreamKey::new(
            CameraId::from_u64(camera_stream_id(node)),
            0,
            SimTick(0),
            0,
        ),
        orbital: OrbitalConfig {
            radius: wire.orbital.radius,
            angular_velocity_rad_per_sec: wire.orbital.angular_velocity_rad_per_sec,
            center_node: wire.orbital.center_node,
            fallback_duration: wire.orbital.fallback_duration,
            weight: wire.orbital.weight,
        },
        arc_pan: ArcPanConfig {
            start_angle: wire.arc_pan.start_angle,
            end_angle: wire.arc_pan.end_angle,
            duration: wire.arc_pan.duration,
            easing: easing_from_wire(wire.arc_pan.easing),
            weight: wire.arc_pan.weight,
        },
        whip_pan: WhipPanSpec {
            arc: wire.whip_pan.arc,
            duration: wire.whip_pan.duration,
            shutter_angle_boost: wire.whip_pan.shutter_angle_boost,
        },
        dolly_zoom: DollyZoomConfig {
            target_subject_half_height: wire.dolly_zoom.target_subject_half_height,
            max_distance: wire.dolly_zoom.max_distance,
            min_distance: wire.dolly_zoom.min_distance,
            max_fov: wire.dolly_zoom.max_fov,
            min_fov: wire.dolly_zoom.min_fov,
            max_rate: wire.dolly_zoom.max_rate,
            weight: wire.dolly_zoom.weight,
        },
        crane: CraneConfig {
            boom_angle: wire.crane.boom_angle,
            duration: wire.crane.duration,
            easing: easing_from_wire(wire.crane.easing),
            weight: wire.crane.weight,
        },
        handheld: HandheldSpec {
            intensity: wire.handheld.intensity,
            frequency: wire.handheld.frequency,
            breathing: wire.handheld.breathing,
            drift: wire.handheld.drift,
        },
        trauma: TraumaConfig {
            max_trauma: wire.trauma.max_trauma,
            decay_radius: wire.trauma.decay_radius,
            decay_per_tick: wire.trauma.decay_per_tick,
            intensity_scale: wire.trauma.intensity_scale,
            weight: wire.trauma.weight,
        },
        collision_padding: wire.collision_padding,
        rack_focus: RackFocusConfig {
            interpolation_duration: wire.rack_focus.interpolation_duration,
            easing: easing_from_wire(wire.rack_focus.easing),
            weight: wire.rack_focus.weight,
        },
        adaptive_framing: AdaptiveFramingConfig {
            margin: wire.adaptive_framing.margin,
            smoothing: wire.adaptive_framing.smoothing,
            weight: wire.adaptive_framing.weight,
        },
        lead_follow: LeadFollowConfig {
            lead_weight: wire.lead_follow.lead_weight,
            follow_smoothing: wire.lead_follow.follow_smoothing,
            weight: wire.lead_follow.weight,
        },
        continuity: ContinuityConfig {
            eyeline_tolerance_radians: wire.continuity.eyeline_tolerance_radians,
            screen_direction_weight: wire.continuity.screen_direction_weight,
            weight: wire.continuity.weight,
        },
        speed_ramp: SpeedRampConfig {
            curve: match wire.speed_ramp.curve {
                SpeedRampCurveV1::Linear => SpeedRampCurve::Linear,
                SpeedRampCurveV1::EaseIn => SpeedRampCurve::EaseIn,
                SpeedRampCurveV1::EaseOut => SpeedRampCurve::EaseOut,
                SpeedRampCurveV1::EaseInOut => SpeedRampCurve::EaseInOut,
                SpeedRampCurveV1::Cubic => SpeedRampCurve::Cubic,
                SpeedRampCurveV1::Table => SpeedRampCurve::Table,
            },
            min_scale: wire.speed_ramp.min_scale,
            max_scale: wire.speed_ramp.max_scale,
            weight: wire.speed_ramp.weight,
        },
        lens: LensConfig {
            presets: wire
                .lens
                .presets
                .iter()
                .map(|preset| LensPreset {
                    name: preset.name.clone(),
                    fov: preset.fov,
                    aperture: preset.aperture,
                    focal_length: preset.focal_length,
                    shutter_angle: preset.shutter_angle,
                })
                .collect(),
            active_preset: wire.lens.active_preset,
            transition_duration: wire.lens.transition_duration,
            weight: wire.lens.weight,
        },
        post_params: PostParamConfig {
            motion_blur_shutter_deg: wire.post_params.motion_blur_shutter_deg,
            dof_aperture: wire.post_params.dof_aperture,
            dof_focal_distance: wire.post_params.dof_focal_distance,
            weight: wire.post_params.weight,
        },
        base_fov: wire.base_fov,
        base_focus_distance: wire.base_focus_distance,
    })
}

fn easing_from_wire(easing: CameraMovementEasingV1) -> Easing {
    match easing {
        CameraMovementEasingV1::Linear => Easing::Linear,
        CameraMovementEasingV1::Step => Easing::Step,
        CameraMovementEasingV1::EaseIn => Easing::EaseIn,
        CameraMovementEasingV1::EaseOut => Easing::EaseOut,
        CameraMovementEasingV1::EaseInOut => Easing::EaseInOut,
    }
}

fn channel_keys_from_wire(channel: &CameraChannelOverrideV1) -> Vec<ChannelOverrideKey> {
    channel
        .keys
        .iter()
        .map(|key| ChannelOverrideKey {
            at: key.at,
            value: match &key.value {
                CameraOverrideValueV1::Position(value) => {
                    OverrideValue::Position(DVec3::from_array(*value))
                }
                CameraOverrideValueV1::Orientation(value) => {
                    OverrideValue::Orientation(DQuat::from_array(*value).normalize())
                }
                CameraOverrideValueV1::Fov(value) => OverrideValue::Fov(*value),
                CameraOverrideValueV1::OrthoSize(value) => OverrideValue::OrthoSize(*value),
                CameraOverrideValueV1::CutTiming(value) => OverrideValue::CutTiming(*value),
            },
        })
        .collect()
}

fn shot_from_wire(
    shot: &ShotV1,
    id: u64,
    camera_ids: &BTreeMap<NodeId, u64>,
) -> CameraResult<ShotSpec> {
    let camera_id = camera_ids.get(&shot.camera).copied().ok_or_else(|| {
        CameraError::CameraNotFound(CameraId::from_u64(camera_stream_id(shot.camera)))
    })?;
    Ok(ShotSpec {
        id: ShotId::from_u64(id),
        camera: CameraId::from_u64(camera_id),
        start: shot.start,
        end: shot.end,
        priority: shot.priority,
        transition_out: shot
            .transition_out
            .as_ref()
            .map(transition_from_wire)
            .transpose()?,
        simulate_when_inactive: shot.simulate_when_inactive,
    })
}

fn transition_from_wire(transition: &ShotTransitionV1) -> CameraResult<TransitionSpec> {
    Ok(match transition {
        ShotTransitionV1::HardCut => TransitionSpec::HardCut,
        ShotTransitionV1::CrossFade { duration } => {
            TransitionSpec::CrossFade { duration: *duration }
        }
        ShotTransitionV1::Wipe { shape, duration } => TransitionSpec::Wipe {
            shape: match shape {
                WipeShapeV1::Linear => WipeShape::Linear,
                WipeShapeV1::Radial => WipeShape::Radial,
                WipeShapeV1::Iris => WipeShape::Iris,
            },
            duration: *duration,
        },
        ShotTransitionV1::MatchCut { tolerance } => {
            TransitionSpec::MatchCut { tolerance: *tolerance }
        }
    })
}

fn insert_unique<T>(
    owners: &mut BTreeMap<u64, T>,
    id: u64,
    owner: T,
    label: &str,
) -> CameraResult<()>
where
    T: PartialEq + std::fmt::Debug,
{
    if let Some(previous) = owners.get(&id) {
        return Err(CameraError::ShotConflict(format!(
            "{label} hash collision: {previous:?} and {owner:?}"
        )));
    }
    owners.insert(id, owner);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::camera::{
        CameraDistanceKeyV1, CameraOverrideKeyV1, FollowSpecV1, LensPresetV1,
        OccludingSegmentV1, OrbitalConfigV1, SubjectSelectionV1,
    };
    use anim_project::schema::secondary::ColliderId;
    use anim_project::Easing as AuthoredEasing;
    use std::collections::BTreeMap;

    fn fixture_camera(projection: AuthoredProjection) -> AuthoredCamera {
        AuthoredCamera {
            plan: None,
            projection,
            ortho_height: Rational::new(10, 1).unwrap(),
            near: 1.0,
            far: 30.0,
            close_up: true,
            movement: None,
            keys: vec![
                CameraKey {
                    at: FramePos::from_f64(0.0),
                    position: [0.0, 0.0, -5.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    roll: 0.0,
                    fov_vertical: Rational::new(90, 1).unwrap(),
                    easing: AuthoredEasing::Smooth,
                },
                CameraKey {
                    at: FramePos::from_f64(10.0),
                    position: [2.0, -1.0, -8.0],
                    rotation: [0.0, 0.0, 0.382_683_43, 0.923_879_5],
                    roll: 0.4,
                    fov_vertical: Rational::new(60, 1).unwrap(),
                    easing: AuthoredEasing::Linear,
                },
            ],
        }
    }

    fn legacy_reference(
        camera: &AuthoredCamera,
        at: FramePos,
        aspect: Rational,
    ) -> (CameraPose, CameraParams, Mat4, Mat4, Mat4) {
        let to_key = |key: &CameraKey| CameraKeyframe {
            time: key.at,
            position: Vec3::from_array(key.position),
            rotation: Quat::from_array(key.rotation).normalize(),
            roll: f64::from(key.roll),
            fov_vertical: key.fov_vertical,
            easing: match key.easing {
                AuthoredEasing::Linear => Easing::Linear,
                AuthoredEasing::Step => Easing::Step,
                AuthoredEasing::Smooth => Easing::EaseInOut,
            },
        };
        let next = camera.keys.partition_point(|key| key.at < at);
        let key = match (
            next.checked_sub(1).and_then(|i| camera.keys.get(i)),
            camera.keys.get(next),
        ) {
            (Some(left), Some(right)) => {
                interpolate_camera_keys(&to_key(left), &to_key(right), at)
            }
            (Some(key), None) | (None, Some(key)) => to_key(key),
            (None, None) => panic!("empty track"),
        };
        let pose = CameraPose {
            position: key.position,
            rotation: key.rotation,
            roll: key.roll,
            ..CameraPose::default()
        };
        let params = CameraParams {
            projection: match camera.projection {
                AuthoredProjection::Perspective => ProjectionMode::Perspective,
                AuthoredProjection::Orthographic => ProjectionMode::Orthographic,
            },
            position: key.position,
            rotation: key.rotation,
            roll: key.roll,
            fov_vertical: key.fov_vertical,
            ortho_size: camera.ortho_height,
            aspect,
            near: f64::from(camera.near),
            far: f64::from(camera.far),
            ..CameraParams::default()
        };
        let view = crate::view_matrix(&pose);
        let projection = crate::projection_matrix(&params, aspect).unwrap();
        let view_proj = projection * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0)) * view;
        (pose, params, view, projection, view_proj)
    }

    #[test]
    fn legacy_sampler_matches_e3_reference_with_roll_and_hold_ends() {
        for projection in
            [AuthoredProjection::Perspective, AuthoredProjection::Orthographic]
        {
            let camera = fixture_camera(projection);
            for aspect in [Rational::new(16, 9).unwrap(), Rational::new(9, 16).unwrap()] {
                for frame in [-1.0, 0.0, 2.5, 5.0, 10.0, 12.0] {
                    let at = FramePos::from_f64(frame);
                    let sample = sample_authored_camera(&camera, at, aspect).unwrap();
                    let expected = legacy_reference(&camera, at, aspect);
                    assert_eq!(sample.pose, expected.0);
                    assert_eq!(sample.params, expected.1);
                    assert_eq!(sample.view, expected.2);
                    assert_eq!(sample.projection, expected.3);
                    assert_eq!(sample.view_proj, expected.4);
                }
            }
        }
    }

    #[test]
    fn perspective_and_orthographic_keep_projection_signs_and_portrait_aspect() {
        for projection in
            [AuthoredProjection::Perspective, AuthoredProjection::Orthographic]
        {
            let mut camera = fixture_camera(projection);
            camera.keys.truncate(1);
            for (width, height) in [(16, 9), (9, 16)] {
                let aspect = Rational::new(width, height).unwrap();
                let sample =
                    sample_authored_camera(&camera, FramePos::zero(), aspect).unwrap();
                assert_eq!(sample.params.aspect, aspect);
                assert_eq!(sample.params.position, sample.pose.position);
                assert_eq!(sample.params.rotation, sample.pose.rotation);
                assert_eq!(sample.params.roll, sample.pose.roll);
                let point = sample.view_proj.project_point3(Vec3::new(1.0, 1.0, 0.0));
                assert!((point.x - 0.2 / aspect.to_f64() as f32).abs() < 1e-5);
                assert!((point.y - 0.2).abs() < 1e-5);
                assert!((0.0..1.0).contains(&point.z));
                assert!(sample.projection.x_axis.x > 0.0);
                assert!(sample.projection.y_axis.y > 0.0);
                if projection == AuthoredProjection::Perspective {
                    assert!(sample.projection.z_axis.z < 0.0);
                    for hidden in [Vec3::new(30.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -4.5)] {
                        let clip = sample.view_proj * hidden.extend(1.0);
                        assert!(
                            clip.x.abs() > clip.w
                                || clip.y.abs() > clip.w
                                || clip.z < 0.0
                                || clip.z > clip.w
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn empty_track_and_invalid_aspect_are_typed_refusals() {
        let mut camera = fixture_camera(AuthoredProjection::Perspective);
        camera.keys.clear();
        assert!(matches!(
            sample_authored_camera(
                &camera,
                FramePos::zero(),
                Rational::new(16, 9).unwrap()
            ),
            Err(CameraError::InvalidTrack(_))
        ));
        let camera = fixture_camera(AuthoredProjection::Perspective);
        assert!(matches!(
            sample_authored_camera(&camera, FramePos::zero(), Rational::zero()),
            Err(CameraError::NonFiniteParameter { .. })
        ));
    }

    #[test]
    fn movement_conversion_mirrors_every_concrete_config_field() {
        let node = NodeId::from_u128(10);
        let subject = NodeId::from_u128(11);
        let secondary = NodeId::from_u128(12);
        let target = NodeId::from_u128(13);
        let mut wire = CameraMovementV1::default();
        wire.config.active_layers = LayerMask::ORBITAL.bits();
        wire.config.orbital = OrbitalConfigV1 {
            radius: 12.5,
            angular_velocity_rad_per_sec: -0.25,
            center_node: Some(subject),
            fallback_duration: Rational::new(24, 1).unwrap(),
            weight: 0.75,
        };
        wire.config.arc_pan.start_angle = -0.5;
        wire.config.arc_pan.end_angle = 1.25;
        wire.config.arc_pan.duration = Rational::new(48, 1).unwrap();
        wire.config.arc_pan.easing = CameraMovementEasingV1::EaseIn;
        wire.config.arc_pan.weight = 0.8;
        wire.config.whip_pan.arc = Rational::new(75, 1).unwrap();
        wire.config.whip_pan.duration = Rational::new(8, 1).unwrap();
        wire.config.whip_pan.shutter_angle_boost = 0.25;
        wire.config.dolly_zoom.target_subject_half_height = 2.0;
        wire.config.dolly_zoom.max_distance = 80.0;
        wire.config.dolly_zoom.min_distance = 2.0;
        wire.config.dolly_zoom.max_fov = Rational::new(110, 1).unwrap();
        wire.config.dolly_zoom.min_fov = Rational::new(20, 1).unwrap();
        wire.config.dolly_zoom.max_rate = 4.0;
        wire.config.dolly_zoom.weight = 0.7;
        wire.config.crane.boom_angle = Rational::new(15, 1).unwrap();
        wire.config.crane.duration = Rational::new(60, 1).unwrap();
        wire.config.crane.easing = CameraMovementEasingV1::EaseOut;
        wire.config.crane.weight = 0.6;
        wire.config.handheld.intensity = 0.2;
        wire.config.handheld.frequency = 8.0;
        wire.config.handheld.breathing = 0.1;
        wire.config.handheld.drift = 0.05;
        wire.config.trauma.max_trauma = 2.0;
        wire.config.trauma.decay_radius = 40.0;
        wire.config.trauma.decay_per_tick = 0.03;
        wire.config.trauma.intensity_scale = 0.2;
        wire.config.trauma.weight = 0.5;
        wire.config.collision_padding = 0.25;
        wire.config.rack_focus.interpolation_duration = Rational::new(30, 1).unwrap();
        wire.config.rack_focus.easing = CameraMovementEasingV1::Step;
        wire.config.rack_focus.weight = 0.4;
        wire.config.adaptive_framing.margin = 0.2;
        wire.config.adaptive_framing.smoothing = 0.8;
        wire.config.adaptive_framing.weight = 0.3;
        wire.config.lead_follow.lead_weight = 0.9;
        wire.config.lead_follow.follow_smoothing = 0.7;
        wire.config.lead_follow.weight = 0.2;
        wire.config.continuity.eyeline_tolerance_radians = 0.1;
        wire.config.continuity.screen_direction_weight = 0.6;
        wire.config.continuity.weight = 0.1;
        wire.config.speed_ramp.curve = SpeedRampCurveV1::Cubic;
        wire.config.speed_ramp.min_scale = 0.25;
        wire.config.speed_ramp.max_scale = 3.0;
        wire.config.speed_ramp.weight = 0.9;
        wire.config.lens.presets = vec![
            LensPresetV1 {
                name: "Wide".into(),
                fov: Rational::new(70, 1).unwrap(),
                aperture: 2.0,
                focal_length: 24.0,
                shutter_angle: Rational::new(144, 1).unwrap(),
            },
            LensPresetV1 {
                name: "Tele".into(),
                fov: Rational::new(35, 1).unwrap(),
                aperture: 4.0,
                focal_length: 85.0,
                shutter_angle: Rational::new(90, 1).unwrap(),
            },
        ];
        wire.config.lens.active_preset = 1;
        wire.config.lens.transition_duration = Rational::new(18, 1).unwrap();
        wire.config.lens.weight = 0.85;
        wire.config.post_params.motion_blur_shutter_deg = 90.0;
        wire.config.post_params.dof_aperture = 1.8;
        wire.config.post_params.dof_focal_distance = 7.5;
        wire.config.post_params.weight = 0.65;
        wire.config.base_fov = Rational::new(55, 1).unwrap();
        wire.config.base_focus_distance = Rational::new(12, 1).unwrap();
        wire.subjects = SubjectSelectionV1 {
            primary: Some(subject),
            secondary: Some(secondary),
            reason: SelectionReasonV1::Contact,
        };
        wire.follow = Some(FollowSpecV1 {
            subject,
            lead_seconds: Rational::new(1, 2).unwrap(),
            offset: [1.0, -2.0, 3.0],
            enabled: true,
        });
        wire.occluders =
            Some(vec![OccludingSegmentV1 { from: [0.0, 0.0], to: [4.0, 5.0] }]);
        wire.collider_ids = Some(vec![ColliderId::from_u64(7), ColliderId::from_u64(9)]);
        wire.occlusion_candidates = vec![[0.25, 2.5], [-1.0, 0.5]];
        wire.channel_overrides.insert(
            "position".into(),
            CameraChannelOverrideV1 {
                keys: vec![CameraOverrideKeyV1 {
                    at: FramePos::from_f64(3.5),
                    value: CameraOverrideValueV1::Position([1.0, 2.0, 3.0]),
                }],
            },
        );
        wire.focal_target = Some(target);
        wire.distance_keys.push(CameraDistanceKeyV1 {
            at: FramePos::from_f64(4.0),
            distance: Rational::new(9, 1).unwrap(),
        });

        let movement = movement_from_wire(node, &wire).unwrap();
        assert_eq!(movement.config.active_layers, LayerMask::ORBITAL);
        assert_eq!(movement.config.stream_key.camera_id, camera_stream_id(node));
        assert_eq!(movement.config.stream_key.tick, SimTick(0));
        assert_eq!(
            movement.config.orbital,
            OrbitalConfig {
                radius: 12.5,
                angular_velocity_rad_per_sec: -0.25,
                center_node: Some(subject),
                fallback_duration: Rational::new(24, 1).unwrap(),
                weight: 0.75,
            }
        );
        assert_eq!(
            movement.config.arc_pan,
            ArcPanConfig {
                start_angle: -0.5,
                end_angle: 1.25,
                duration: Rational::new(48, 1).unwrap(),
                easing: Easing::EaseIn,
                weight: 0.8,
            }
        );
        assert_eq!(
            movement.config.whip_pan,
            WhipPanSpec {
                arc: Rational::new(75, 1).unwrap(),
                duration: Rational::new(8, 1).unwrap(),
                shutter_angle_boost: 0.25,
            }
        );
        assert_eq!(
            movement.config.dolly_zoom,
            DollyZoomConfig {
                target_subject_half_height: 2.0,
                max_distance: 80.0,
                min_distance: 2.0,
                max_fov: Rational::new(110, 1).unwrap(),
                min_fov: Rational::new(20, 1).unwrap(),
                max_rate: 4.0,
                weight: 0.7,
            }
        );
        assert_eq!(
            movement.config.crane,
            CraneConfig {
                boom_angle: Rational::new(15, 1).unwrap(),
                duration: Rational::new(60, 1).unwrap(),
                easing: Easing::EaseOut,
                weight: 0.6,
            }
        );
        assert_eq!(
            movement.config.handheld,
            HandheldSpec { intensity: 0.2, frequency: 8.0, breathing: 0.1, drift: 0.05 }
        );
        assert_eq!(
            movement.config.trauma,
            TraumaConfig {
                max_trauma: 2.0,
                decay_radius: 40.0,
                decay_per_tick: 0.03,
                intensity_scale: 0.2,
                weight: 0.5,
            }
        );
        assert_eq!(movement.config.collision_padding, 0.25);
        assert_eq!(
            movement.config.rack_focus,
            RackFocusConfig {
                interpolation_duration: Rational::new(30, 1).unwrap(),
                easing: Easing::Step,
                weight: 0.4,
            }
        );
        assert_eq!(
            movement.config.adaptive_framing,
            AdaptiveFramingConfig { margin: 0.2, smoothing: 0.8, weight: 0.3 }
        );
        assert_eq!(
            movement.config.lead_follow,
            LeadFollowConfig { lead_weight: 0.9, follow_smoothing: 0.7, weight: 0.2 }
        );
        assert_eq!(
            movement.config.continuity,
            ContinuityConfig {
                eyeline_tolerance_radians: 0.1,
                screen_direction_weight: 0.6,
                weight: 0.1,
            }
        );
        assert_eq!(
            movement.config.speed_ramp,
            SpeedRampConfig {
                curve: SpeedRampCurve::Cubic,
                min_scale: 0.25,
                max_scale: 3.0,
                weight: 0.9,
            }
        );
        assert_eq!(
            movement.config.lens.presets,
            vec![
                LensPreset {
                    name: "Wide".into(),
                    fov: Rational::new(70, 1).unwrap(),
                    aperture: 2.0,
                    focal_length: 24.0,
                    shutter_angle: Rational::new(144, 1).unwrap(),
                },
                LensPreset {
                    name: "Tele".into(),
                    fov: Rational::new(35, 1).unwrap(),
                    aperture: 4.0,
                    focal_length: 85.0,
                    shutter_angle: Rational::new(90, 1).unwrap(),
                }
            ]
        );
        assert_eq!(movement.config.lens.active_preset, 1);
        assert_eq!(movement.config.lens.transition_duration, Rational::new(18, 1).unwrap());
        assert_eq!(movement.config.lens.weight, 0.85);
        assert_eq!(
            movement.config.post_params,
            PostParamConfig {
                motion_blur_shutter_deg: 90.0,
                dof_aperture: 1.8,
                dof_focal_distance: 7.5,
                weight: 0.65,
            }
        );
        assert_eq!(movement.config.base_fov, Rational::new(55, 1).unwrap());
        assert_eq!(movement.config.base_focus_distance, Rational::new(12, 1).unwrap());
        assert_eq!(movement.subjects.primary, Some(subject));
        assert_eq!(movement.subjects.secondary, Some(secondary));
        assert_eq!(movement.subjects.reason, SelectionReason::Contact);
        assert_eq!(movement.follow.unwrap().offset, Vec3::new(1.0, -2.0, 3.0));
        assert_eq!(movement.occluders.as_ref().unwrap()[0].from, DVec2::new(0.0, 0.0));
        assert_eq!(movement.occluders.as_ref().unwrap()[0].to, DVec2::new(4.0, 5.0));
        assert_eq!(movement.collider_ids, wire.collider_ids);
        assert_eq!(
            movement.occlusion_candidates,
            vec![DVec2::new(0.25, 2.5), DVec2::new(-1.0, 0.5)]
        );
        assert_eq!(
            movement.channel_overrides["position"][0].value,
            OverrideValue::Position(DVec3::new(1.0, 2.0, 3.0))
        );
        assert_eq!(movement.focal_target, Some(target));
        assert_eq!(movement.distance_keys[0].distance, Rational::new(9, 1).unwrap());

        let json = serde_json::to_value(&wire).unwrap();
        assert!(json.get("stream_key").is_none());
        assert!(json["config"].get("stream_key").is_none());
        let defaults = serde_json::to_value(CameraMovementV1::default()).unwrap();
        assert!(defaults.get("channel_overrides").is_none());
        assert!(defaults.get("occluders").is_none());
        assert!(defaults.get("occlusion_candidates").is_none());
        assert!(defaults.get("distance_keys").is_none());
    }

    #[test]
    fn stream_ids_use_full_uuid_and_refuse_collisions() {
        let first = NodeId::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
        let second = NodeId::from_u128(0x9999_2222_3333_4444_5555_6666_7777_8888);
        assert_eq!(
            first.0.as_u128() & u128::from(u64::MAX),
            second.0.as_u128() & u128::from(u64::MAX)
        );
        assert_ne!(camera_stream_id(first), camera_stream_id(second));
        let mut owners = BTreeMap::new();
        insert_unique(&mut owners, 42, first, "camera stream").unwrap();
        assert!(matches!(
            insert_unique(&mut owners, 42, second, "camera stream"),
            Err(CameraError::ShotConflict(_))
        ));
    }

    #[test]
    fn invalid_layer_wire_is_refused_before_conversion() {
        let node = NodeId::from_u128(1);
        let mut wire = CameraMovementV1::default();
        wire.config.active_layers = LayerMask::ORBITAL.bits();
        assert!(matches!(
            movement_from_wire(node, &wire),
            Err(CameraError::MigrationFailed(_))
        ));
        wire.subjects.primary = Some(NodeId::from_u128(2));
        wire.config.active_layers = 1 << 31;
        assert!(matches!(
            movement_from_wire(node, &wire),
            Err(CameraError::MigrationFailed(_))
        ));
        wire.config.active_layers = 0;
        wire.version = 2;
        assert!(matches!(
            movement_from_wire(node, &wire),
            Err(CameraError::MigrationFailed(_))
        ));
    }

    #[test]
    fn shot_board_conversion_preserves_order_and_transitions() {
        let first_camera = NodeId::from_u128(20);
        let second_camera = NodeId::from_u128(21);
        let first_id = NodeId::from_u128(30).0;
        let second_id = NodeId::from_u128(31).0;
        let wire = ShotBoardV1 {
            version: anim_project::schema::camera::SHOT_BOARD_VERSION,
            shots: vec![
                ShotV1 {
                    id: first_id,
                    camera: first_camera,
                    start: FramePos::from_f64(0.0),
                    end: FramePos::from_f64(10.0),
                    priority: 2,
                    transition_out: Some(ShotTransitionV1::CrossFade {
                        duration: Rational::new(3, 1).unwrap(),
                    }),
                    simulate_when_inactive: true,
                    rig_override: None,
                },
                ShotV1 {
                    id: second_id,
                    camera: second_camera,
                    start: FramePos::from_f64(12.0),
                    end: FramePos::from_f64(20.0),
                    priority: 1,
                    transition_out: Some(ShotTransitionV1::Wipe {
                        shape: WipeShapeV1::Iris,
                        duration: Rational::new(2, 1).unwrap(),
                    }),
                    simulate_when_inactive: false,
                    rig_override: None,
                },
            ],
        };
        let cameras = BTreeMap::from([
            (first_camera, fixture_camera(AuthoredProjection::Perspective)),
            (second_camera, fixture_camera(AuthoredProjection::Orthographic)),
        ]);
        let board = shot_board_from_wire(&wire, &cameras).unwrap();
        assert_eq!(board.shots.len(), 2);
        assert_eq!(
            board.shots[0].camera,
            CameraId::from_u64(camera_stream_id(first_camera))
        );
        assert_eq!(
            board.shots[1].camera,
            CameraId::from_u64(camera_stream_id(second_camera))
        );
        assert_ne!(board.shots[0].id, board.shots[1].id);
        assert_eq!(
            board.shots[0].transition_out,
            Some(TransitionSpec::CrossFade { duration: Rational::new(3, 1).unwrap() })
        );
        assert_eq!(
            board.shots[1].transition_out,
            Some(TransitionSpec::Wipe {
                shape: WipeShape::Iris,
                duration: Rational::new(2, 1).unwrap(),
            })
        );
        assert!(board.shots[0].simulate_when_inactive);
        let mut unsupported = wire.clone();
        unsupported.version = 2;
        assert!(matches!(
            shot_board_from_wire(&unsupported, &cameras),
            Err(CameraError::MigrationFailed(_))
        ));
        let mut missing_camera = wire;
        missing_camera.shots[0].camera = NodeId::from_u128(999);
        assert!(matches!(
            shot_board_from_wire(&missing_camera, &cameras),
            Err(CameraError::CameraNotFound(_))
        ));
    }
}
