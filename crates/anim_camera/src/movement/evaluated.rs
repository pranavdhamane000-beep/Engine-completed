use super::config::LayerMask;
use super::history::{HistoryResetReason, MovementHistory};
use super::{
    adaptive_framing, arc_pan, continuity, crane, dolly_zoom, handheld, lead_follow,
};
use super::{lens, orbital, rack_focus, speed_ramp, trauma, whip_pan};
use super::{MovementController, MovementFrame, MovementInput};
use crate::choreography::SegmentId;
use crate::params::ProjectionMode;
use crate::{CameraError, CameraParams, CameraPose, CameraResult, Rational};
use anim_core::EventOccurrenceId;
use anim_sim::SimTick;
use glam::{DQuat, DVec2, DVec3};

/// Solved world geometry for one visible subject, in authored world units.
#[derive(Debug, Clone, Copy)]
pub struct SubjectGeometry<'a> {
    pub id: crate::NodeId,
    pub origin: DVec3,
    pub velocity: DVec3,
    pub rigid_corners: &'a [DVec3],
    pub mesh_vertices: &'a [DVec3],
}

#[derive(Debug, Clone, Copy)]
pub struct MovementImpact {
    pub occurrence: EventOccurrenceId,
    pub origin: DVec2,
    pub intensity: f64,
}

#[derive(Debug, Clone, Default)]
pub struct ProtectedChannels {
    pub position: Option<DVec3>,
    pub orientation: Option<DQuat>,
    pub fov: Option<Rational>,
    pub ortho_size: Option<Rational>,
}

/// Movement inputs for one canonical simulation tick. Durations are in project
/// frames, except for tick_seconds and the authored follow lead.
pub struct EvaluatedMovementInput<'a> {
    pub base: &'a MovementInput,
    pub params: &'a CameraParams,
    pub shot_frames: Rational,
    pub shot_duration_frames: Rational,
    pub seconds_per_frame: Rational,
    pub tick_seconds: Rational,
    pub primary: Option<SubjectGeometry<'a>>,
    pub secondary: Option<SubjectGeometry<'a>>,
    pub orbit: Option<SubjectGeometry<'a>>,
    pub follow: Option<SubjectGeometry<'a>>,
    pub follow_offset: DVec3,
    pub lead_seconds: Rational,
    pub focal_target: Option<DVec3>,
    pub impacts: &'a [MovementImpact],
    pub protected: ProtectedChannels,
    pub distance: Option<f64>,
    pub obstructions: super::ObstructionGeometry,
}

#[derive(Debug, Clone)]
struct ShotState {
    id: SegmentId,
    entry_frame: Rational,
    start_distance: Option<f64>,
    dolly_distance: Option<f64>,
    start_fov: Rational,
    start_focus: Rational,
    last_subject: Option<(DVec3, Rational)>,
    framing: Option<FramingState>,
    follow_origin: Option<DVec3>,
    follow: Option<(DVec3, Rational)>,
    trauma: f64,
}

#[derive(Debug, Clone, Copy)]
struct FramingState {
    center: DVec3,
    position: DVec3,
    ortho_height: Option<f64>,
    seen_at: Rational,
}

/// Capture and restore the clock, pose, and all causal movement state together.
#[derive(Debug, Clone, Default)]
pub struct EvaluatedMovementState {
    shot: Option<ShotState>,
    previous: Option<(SimTick, CameraPose)>,
    history: MovementHistory,
    last_safe_xy: Option<DVec2>,
}

impl MovementController {
    pub fn capture_evaluated(&self) -> EvaluatedMovementState {
        self.evaluated.clone()
    }

    pub fn restore_evaluated(&mut self, state: &EvaluatedMovementState) {
        self.evaluated = state.clone();
    }

    pub fn dry_run_evaluated(
        &self,
        tick: SimTick,
        input: &EvaluatedMovementInput<'_>,
    ) -> CameraResult<MovementFrame> {
        let mut next = self.evaluated.clone();
        self.evaluate_tick(tick, input, &mut next)
    }

    pub fn step_evaluated(
        &mut self,
        tick: SimTick,
        input: &EvaluatedMovementInput<'_>,
    ) -> CameraResult<MovementFrame> {
        let mut next = self.evaluated.clone();
        let frame = self.evaluate_tick(tick, input, &mut next)?;
        self.evaluated = next;
        Ok(frame)
    }

    fn evaluate_tick(
        &self,
        tick: SimTick,
        input: &EvaluatedMovementInput<'_>,
        next: &mut EvaluatedMovementState,
    ) -> CameraResult<MovementFrame> {
        let config = &self.config;
        let layers = config.active_layers;
        input.validate()?;
        let previous = next.previous.as_ref();
        if previous.is_some_and(|(last, _)| last.0.checked_add(1) != Some(tick.0)) {
            return Err(CameraError::InvalidTrack(
                "movement requires consecutive ticks or a restored checkpoint".into(),
            ));
        }

        let changed_shot =
            next.shot.as_ref().is_none_or(|shot| shot.id != input.base.segment.id);
        let cut = input.base.segment.cut_at_start
            && input.base.snapshot.position == input.base.segment.start;
        let mut pose = input.base.base_pose;
        pose.rotation = unit(pose.rotation.as_dquat())?.as_quat();
        let forward = pose.rotation.as_dquat() * DVec3::Z;
        let eye = pose.position.as_dvec3();
        let base_fov = input.params.fov_vertical;
        let base_focus = input.params.focus_distance;
        if cut {
            next.last_safe_xy = None;
        }
        if changed_shot || cut {
            next.shot = Some(ShotState {
                id: input.base.segment.id,
                entry_frame: input.shot_frames,
                start_distance: input
                    .primary
                    .map(|subject| (subject.origin - eye).dot(forward))
                    .filter(|distance| *distance > 0.0),
                dolly_distance: None,
                start_fov: base_fov,
                start_focus: base_focus,
                last_subject: None,
                framing: None,
                follow_origin: None,
                follow: None,
                trauma: 0.0,
            });
        }
        let shot = next.shot.as_mut().expect("shot initialized");
        let phase = speed_ramp::movement_phase(
            config,
            input.shot_frames,
            input.shot_duration_frames,
        );
        if !phase.is_finite() {
            return Err(invalid("retimed movement phase"));
        }
        let progress = |duration: Rational| {
            if duration > Rational::zero() {
                (phase / duration.to_f64()).clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        let mut frame = MovementFrame {
            pose,
            fov: base_fov,
            ortho_size: input.params.ortho_size,
            focus_distance: base_focus,
            aperture: input.params.aperture_f,
            shutter_angle: input.params.shutter_angle,
            motion_blur_shutter_deg: input.params.shutter_angle.to_f64(),
            dof_aperture: input.params.aperture_f,
            dof_focal_distance: base_focus.to_f64(),
            ..MovementFrame::default()
        };
        let mut position = eye;

        if layers.contains(LayerMask::ORBITAL) {
            if let Some(subject) = input.orbit {
                shot.last_subject = Some((subject.origin, input.shot_frames));
            }
            if let Some((center, last_at)) = shot.last_subject {
                let lost_frames = input
                    .shot_frames
                    .checked_sub(last_at)
                    .map_err(|_| invalid("subject clock"))?;
                let angle = orbital::orbital_angle(
                    0.0,
                    config.orbital.angular_velocity_rad_per_sec,
                    phase * input.seconds_per_frame.to_f64(),
                );
                let desired = center
                    + DVec3::new(angle.cos(), angle.sin(), 0.0) * config.orbital.radius;
                let weight = config.orbital.weight
                    * orbital::fade_weight(
                        lost_frames.to_f64(),
                        config.orbital.fallback_duration.to_f64(),
                    );
                position = position.lerp(desired, weight);
                let direction = (center - desired).normalize();
                let aim =
                    DQuat::from_rotation_arc(forward, direction) * pose.rotation.as_dquat();
                pose.rotation = pose.rotation.slerp(aim.as_quat(), weight as f32);
            }
        }
        if layers.contains(LayerMask::ARC_PAN) {
            let c = &config.arc_pan;
            let angle = arc_pan::arc_pan_angle(
                c.start_angle,
                c.end_angle,
                progress(c.duration),
                c.easing,
            );
            rotate_z(&mut pose, (angle - c.start_angle) * c.weight);
        }
        let mut whip_boost = 0.0;
        if layers.contains(LayerMask::WHIP_PAN) {
            let c = &config.whip_pan;
            let t = progress(c.duration);
            rotate_z(&mut pose, whip_pan::whip_yaw(t, c.arc.to_f64().to_radians()));
            whip_boost = c.shutter_angle_boost;
        }
        if layers.contains(LayerMask::DOLLY_ZOOM)
            && input.params.projection == ProjectionMode::Perspective
        {
            let c = &config.dolly_zoom;
            if let (Some(subject), Some(request), Some(start)) =
                (input.primary, input.distance, shot.start_distance)
            {
                if c.weight > 0.0 {
                    if ![c.min_distance, c.max_distance, c.max_rate]
                        .iter()
                        .all(|v| v.is_finite())
                        || c.min_fov > c.max_fov
                    {
                        return Err(invalid("dolly bounds"));
                    }
                    let target =
                        dolly_zoom::clamp_distance(request, c.min_distance, c.max_distance);
                    let view = unit(pose.rotation.as_dquat())? * DVec3::Z;
                    let current = (subject.origin - position).dot(view);
                    let desired = mix(current, target, c.weight);
                    let distance = shot.dolly_distance.map_or(desired, |previous| {
                        dolly_zoom::clamp_rate(previous, desired, c.max_rate)
                    });
                    dolly_zoom::validate_distance(distance)?;
                    shot.dolly_distance = Some(distance);
                    let fov = dolly_zoom::dolly_zoom_fov(
                        shot.start_fov.to_f64().to_radians(),
                        start,
                        distance,
                    )
                    .to_degrees()
                    .clamp(c.min_fov.to_f64(), c.max_fov.to_f64());
                    position += view * (current - distance);
                    frame.fov = scalar(fov)?;
                }
            }
        }
        if layers.contains(LayerMask::CRANE) {
            let c = &config.crane;
            position +=
                crane::crane_delta(c.boom_angle.to_f64(), progress(c.duration), c.easing)
                    .translation
                    * c.weight;
        }
        if layers.contains(LayerMask::HANDHELD) {
            let c = &config.handheld;
            let offset = handheld::handheld_offset_at(
                c.intensity,
                c.frequency,
                c.breathing,
                c.drift,
                phase * input.seconds_per_frame.to_f64(),
            );
            position += offset;
        }
        if layers.contains(LayerMask::TRAUMA) {
            position += self.impact_shake(tick, input, position, &mut shot.trauma)?;
        }
        if layers.contains(LayerMask::RACK_FOCUS) {
            if let Some(target) = input.focal_target {
                let c = &config.rack_focus;
                let focus = (target - position)
                    .dot(unit(pose.rotation.as_dquat())? * DVec3::Z)
                    .max(rack_focus::MIN_FOCUS_DISTANCE);
                let target = scalar(focus)?;
                let result = rack_focus::interpolate_focus(
                    shot.start_focus,
                    target,
                    progress(c.interpolation_duration),
                    c.easing,
                );
                frame.focus_distance =
                    scalar(mix(base_focus.to_f64(), result.distance, c.weight))?;
                frame.dof_focal_distance = frame.focus_distance.to_f64();
            }
        }
        if layers.contains(LayerMask::ADAPTIVE_FRAME) {
            frame_subjects(
                input,
                &pose,
                &mut position,
                &mut frame,
                &mut shot.framing,
                config,
            )?;
        }
        if layers.contains(LayerMask::LEAD_FOLLOW) {
            let c = &config.lead_follow;
            if let Some(subject) = input.follow {
                let lead =
                    lead_follow::lead_offset(subject.velocity, input.lead_seconds.to_f64());
                let anchor = *shot.follow_origin.get_or_insert(subject.origin);
                let desired = if layers.contains(LayerMask::ADAPTIVE_FRAME)
                    && shot.framing.is_some()
                {
                    DVec3::ZERO
                } else {
                    subject.origin - anchor
                };
                let target = desired + lead * c.lead_weight + input.follow_offset;
                let followed = lead_follow::follow_target(
                    shot.follow.map_or(target, |(previous, _)| previous),
                    target,
                    c.follow_smoothing,
                );
                shot.follow = Some((followed, input.shot_frames));
            }
            if let Some((followed, last_at)) = shot.follow {
                let elapsed = input
                    .shot_frames
                    .checked_sub(last_at)
                    .map_err(|_| invalid("follow clock"))?;
                let fade = orbital::fade_weight(
                    elapsed.to_f64(),
                    config.orbital.fallback_duration.to_f64(),
                );
                position += followed * (c.weight * fade);
            }
        }
        if layers.contains(LayerMask::CONTINUITY) {
            if let (Some(a), Some(b)) = (input.primary, input.secondary) {
                let c = &config.continuity;
                let (a, b) = (a.origin.truncate(), b.origin.truncate());
                if a != b {
                    let yaw = f64::from(pose.rotation.to_euler(glam::EulerRot::ZYX).0);
                    let aim = continuity::eyeline_yaw(a, b);
                    let corrected =
                        continuity::correct_eyeline(yaw, aim, c.eyeline_tolerance_radians);
                    let delta = (corrected - yaw + std::f64::consts::PI)
                        .rem_euclid(std::f64::consts::TAU)
                        - std::f64::consts::PI;
                    rotate_z(&mut pose, delta * c.weight * c.screen_direction_weight);
                }
            }
        }
        if layers.contains(LayerMask::LENS) {
            if let Some(preset) = config.lens.presets.get(config.lens.active_preset) {
                let c = &config.lens;
                let local = input
                    .shot_frames
                    .checked_sub(shot.entry_frame)
                    .map_err(|_| invalid("lens clock"))?;
                let t = if c.transition_duration.is_zero() {
                    1.0
                } else {
                    (local.to_f64() / c.transition_duration.to_f64()).clamp(0.0, 1.0)
                };
                let blended = lens::blend_lens(
                    lens::LensParams {
                        fov: frame.fov,
                        aperture: frame.aperture,
                        focal_length: frame.focal_length,
                        shutter_angle: frame.shutter_angle,
                    },
                    lens::LensParams::from_preset(preset),
                    t * c.weight,
                );
                frame.fov = blended.fov;
                frame.aperture = blended.aperture;
                frame.dof_aperture = blended.aperture;
                frame.focal_length = blended.focal_length;
                frame.shutter_angle = blended.shutter_angle;
            }
        }
        if layers.contains(LayerMask::POST_PARAMS) {
            let c = &config.post_params;
            frame.shutter_angle = scalar(mix(
                frame.shutter_angle.to_f64(),
                c.motion_blur_shutter_deg,
                c.weight,
            ))?;
            frame.dof_aperture = mix(frame.dof_aperture, c.dof_aperture, c.weight);
            frame.dof_focal_distance =
                mix(frame.dof_focal_distance, c.dof_focal_distance, c.weight);
        }

        if !position.is_finite() {
            return Err(invalid("movement position"));
        }
        let requested = input.protected.position.unwrap_or(position);
        let composed_rotation = unit(pose.rotation.as_dquat())?;
        pose.rotation =
            unit(input.protected.orientation.unwrap_or(composed_rotation))?.as_quat();
        pose.position = requested.as_vec3();
        if layers.intersects(LayerMask::COLLISION | LayerMask::OCCLUSION) {
            let subject = input.primary.map(|subject| subject.origin);
            let resolved = input.obstructions.resolve(super::obstructions::Query {
                start: previous.filter(|_| !cut).map_or(eye.truncate(), |(_, pose)| {
                    pose.position.truncate().as_dvec2()
                }),
                desired: requested.truncate(),
                subject: subject.map(|point| point.truncate()),
                previous_safe: next.last_safe_xy,
                layers,
                padding: config.collision_padding,
                protected_position: input.protected.position.is_some(),
            })?;
            pose.position = resolved.point.extend(requested.z).as_vec3();
            if resolved.point != pose_xy(requested) && input.protected.orientation.is_none()
            {
                if let Some(direction) = subject
                    .and_then(|point| (point - pose.position.as_dvec3()).try_normalize())
                {
                    let current = view_orientation(&pose)? * DVec3::Z;
                    pose.rotation = unit(
                        DQuat::from_rotation_arc(current, direction)
                            * pose.rotation.as_dquat(),
                    )?
                    .as_quat();
                }
            }
            next.last_safe_xy = resolved.safe;
            frame.framing_weight = resolved.framing_weight;
            frame.obstruction_diagnostics = resolved.diagnostics;
        } else {
            next.last_safe_xy = None;
        }
        frame.pose = pose;
        frame.fov = input.protected.fov.unwrap_or(frame.fov);
        frame.ortho_size = input.protected.ortho_size.unwrap_or(frame.ortho_size);
        frame.history_invalidated = previous.is_none() || cut;
        if let Some((_, previous_pose)) = previous.filter(|_| !cut) {
            let seconds = input.tick_seconds.to_f64();
            frame.velocity =
                (pose.position.as_dvec3() - previous_pose.position.as_dvec3()) / seconds;
            frame.angular_velocity = angular_velocity(
                view_orientation(previous_pose)?,
                view_orientation(&pose)?,
                seconds,
            )?;
        }
        if whip_boost != 0.0 {
            let multiplier =
                whip_pan::shutter_multiplier(frame.angular_velocity.length(), whip_boost);
            frame.shutter_angle =
                scalar((frame.shutter_angle.to_f64() * multiplier).clamp(0.0, 360.0))?;
        }
        frame.motion_blur_shutter_deg = frame.shutter_angle.to_f64();
        validate_frame(&frame, input.params)?;
        if cut {
            next.history.invalidate(HistoryResetReason::CameraCut);
        }
        next.history.record_submission();
        next.previous = Some((tick, pose));
        Ok(frame)
    }

    fn impact_shake(
        &self,
        tick: SimTick,
        input: &EvaluatedMovementInput<'_>,
        position: DVec3,
        level: &mut f64,
    ) -> CameraResult<DVec3> {
        let c = &self.config.trauma;
        if ![c.max_trauma, c.decay_radius, c.decay_per_tick, c.intensity_scale, c.weight]
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0)
        {
            return Err(invalid("trauma configuration"));
        }
        let mut impacts = input.impacts.to_vec();
        impacts.sort_by_key(|event| event.occurrence);
        if impacts.windows(2).any(|pair| pair[0].occurrence == pair[1].occurrence) {
            return Err(CameraError::InvalidTrack(
                "duplicate impact occurrence in camera tick".into(),
            ));
        }
        for event in impacts {
            let weight = trauma::trauma_weight(
                (event.origin - position.truncate()).length(),
                c.decay_radius,
            );
            *level = trauma::accumulate_trauma(
                *level,
                event.intensity * c.intensity_scale,
                weight,
                c.max_trauma,
            );
        }
        *level = trauma::decay_trauma(*level, c.decay_per_tick);
        let mut stream = self.config.stream_key;
        stream.tick = tick;
        stream.layer_id = super::LayerId::Trauma as u32;
        Ok(trauma::shake_offset(*level, &stream, stream.layer_id) * c.weight)
    }
}

impl EvaluatedMovementInput<'_> {
    fn validate(&self) -> CameraResult<()> {
        self.params.validate()?;
        if self.shot_frames < Rational::zero()
            || self.shot_duration_frames < self.shot_frames
            || self.tick_seconds <= Rational::zero()
            || self.seconds_per_frame <= Rational::zero()
            || self.lead_seconds < Rational::zero()
            || self.params.aspect <= Rational::zero()
        {
            return Err(CameraError::InvalidTrack(
                "invalid camera clock, aspect or lead time".into(),
            ));
        }
        if !self.base.base_pose.position.is_finite()
            || !self.base.base_pose.roll.is_finite()
            || !self.base.base_pose.up.is_finite()
            || !self.follow_offset.is_finite()
            || self.focal_target.is_some_and(|v| !v.is_finite())
            || self.distance.is_some_and(|d| !d.is_finite() || d <= 0.0)
            || self.impacts.iter().any(|event| {
                !event.origin.is_finite()
                    || !event.intensity.is_finite()
                    || event.intensity < 0.0
            })
        {
            return Err(invalid("evaluated camera input"));
        }
        for subject in
            [self.primary, self.secondary, self.orbit, self.follow].into_iter().flatten()
        {
            if !subject.origin.is_finite()
                || !subject.velocity.is_finite()
                || subject
                    .rigid_corners
                    .iter()
                    .chain(subject.mesh_vertices)
                    .any(|p| !p.is_finite())
            {
                return Err(invalid("solved camera subject"));
            }
        }
        Ok(())
    }
}

fn frame_subjects(
    input: &EvaluatedMovementInput<'_>,
    pose: &CameraPose,
    position: &mut DVec3,
    frame: &mut MovementFrame,
    smoothed: &mut Option<FramingState>,
    config: &super::MovementConfig,
) -> CameraResult<()> {
    let c = &config.adaptive_framing;
    if c.weight == 0.0 {
        return Ok(());
    }
    let rotation = view_orientation(pose)?;
    let local = rotation.inverse();
    let points = || {
        [input.primary, input.secondary]
            .into_iter()
            .flatten()
            .flat_map(|s| s.rigid_corners.iter().chain(s.mesh_vertices))
            .map(|p| local * *p)
    };
    let mut bounds = points();
    if let Some(first) = bounds.next() {
        let (min, max) =
            bounds.fold((first, first), |(min, max), p| (min.min(p), max.max(p)));
        let center = (min + max) * 0.5;
        let center = smoothed.map_or(center, |previous| {
            center.lerp(
                local * previous.center,
                adaptive_framing::quantize_smoothing(c.smoothing),
            )
        });
        let aspect = input.params.aspect.to_f64();
        let (depth, height) = match input.params.projection {
            ProjectionMode::Orthographic => {
                let half = (center - min).max(max - center);
                let height = half.y.max(half.x / aspect) * (1.0 + c.margin);
                ((local * *position).z, Some((2.0 * height).max(1e-6)))
            }
            ProjectionMode::Perspective => {
                let tangent = (frame.fov.to_f64().to_radians() * 0.5).tan();
                let eye_z = points().fold(f64::INFINITY, |max_z, p| {
                    let delta = (p - center).abs();
                    let need = delta.y.max(delta.x / aspect) * (1.0 + c.margin) / tangent;
                    max_z.min(p.z - need.max(input.params.near))
                });
                (eye_z, None)
            }
        };
        let desired = rotation * DVec3::new(center.x, center.y, depth);
        let world_center = rotation * center;
        if !desired.is_finite() || !world_center.is_finite() {
            return Err(invalid("adaptive frame bounds"));
        }
        *smoothed = Some(FramingState {
            center: world_center,
            position: desired,
            ortho_height: height,
            seen_at: input.shot_frames,
        });
    }
    if let Some(last) = smoothed {
        let elapsed = input
            .shot_frames
            .checked_sub(last.seen_at)
            .map_err(|_| invalid("framing clock"))?;
        let fade = orbital::fade_weight(
            elapsed.to_f64(),
            config.orbital.fallback_duration.to_f64(),
        );
        let weight = c.weight * fade;
        if let Some(height) = last.ortho_height {
            frame.ortho_size = scalar(mix(frame.ortho_size.to_f64(), height, weight))?;
        }
        *position = position.lerp(last.position, weight);
    }
    Ok(())
}

fn validate_frame(frame: &MovementFrame, params: &CameraParams) -> CameraResult<()> {
    if !frame.pose.position.is_finite()
        || !frame.velocity.is_finite()
        || !frame.angular_velocity.is_finite()
        || ![
            frame.focal_length,
            frame.aperture,
            frame.dof_aperture,
            frame.dof_focal_distance,
        ]
        .iter()
        .all(|x| x.is_finite())
    {
        return Err(invalid("movement output"));
    }
    if frame.ortho_size <= Rational::zero() {
        return Err(CameraError::InvalidOrthoSize(frame.ortho_size.to_f64()));
    }
    CameraParams {
        position: frame.pose.position,
        rotation: frame.pose.rotation,
        roll: frame.pose.roll,
        fov_vertical: frame.fov,
        ortho_size: frame.ortho_size,
        aperture_f: frame.aperture,
        ..params.clone()
    }
    .validate()
}

fn rotate_z(pose: &mut CameraPose, radians: f64) {
    pose.rotation *= glam::Quat::from_rotation_z(radians as f32);
}

fn mix(a: f64, b: f64, weight: f64) -> f64 {
    if weight == 1.0 {
        b
    } else {
        a + (b - a) * weight
    }
}

pub(crate) fn scalar(value: f64) -> CameraResult<Rational> {
    const DENOMINATOR: i128 = 1_000_000_000;
    let scaled = (value * DENOMINATOR as f64).round();
    if !scaled.is_finite() || scaled.abs() >= i128::MAX as f64 {
        return Err(invalid("camera scalar"));
    }
    Rational::new(scaled as i128, DENOMINATOR).map_err(|_| invalid("camera scalar"))
}

fn unit(q: DQuat) -> CameraResult<DQuat> {
    let norm = q.length_squared();
    if !norm.is_finite() || norm <= f64::EPSILON {
        return Err(invalid("camera orientation"));
    }
    Ok(q.normalize())
}

fn pose_xy(position: DVec3) -> DVec2 {
    position.as_vec3().truncate().as_dvec2()
}

fn view_orientation(pose: &CameraPose) -> CameraResult<DQuat> {
    unit(unit(pose.rotation.as_dquat())? * DQuat::from_rotation_z(pose.roll))
}

fn angular_velocity(previous: DQuat, current: DQuat, seconds: f64) -> CameraResult<DVec3> {
    let delta = current * previous.inverse();
    let vector = DVec3::new(delta.x, delta.y, delta.z);
    // Canonicalize the sign even at exactly 180 degrees.
    let sign = if delta.w < 0.0
        || (delta.w == 0.0
            && vector.to_array().into_iter().find(|x| *x != 0.0).is_some_and(|x| x < 0.0))
    {
        -1.0
    } else {
        1.0
    };
    let sine = vector.length();
    if sine <= f64::EPSILON {
        return Ok(DVec3::ZERO);
    }
    Ok(vector * (sign * 2.0 * sine.atan2(delta.w.abs()) / (sine * seconds)))
}

fn invalid(context: &str) -> CameraError {
    CameraError::NonFiniteParameter { context: context.into(), value: f64::NAN }
}
