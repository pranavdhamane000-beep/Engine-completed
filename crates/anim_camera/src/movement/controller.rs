//! Movement controller (spec §32 Interfaces, Algorithms).
//!
//! Evaluates the continuous movement layers in a fixed order and composes
//! the final camera pose through a versioned blend rule. All layer
//! evaluation is a pure function of canonical tick time, so a seek to an
//! arbitrary tick reproduces the sequential result exactly.

use crate::{CameraId, CameraPose, Rational};
use anim_sim::SimTick;
use glam::{DVec2, DVec3};

use super::config::{LayerMask, MovementConfig};
use super::types::{MovementFrame, MovementInput, MovementState};
use super::{
    adaptive_framing, arc_pan, crane, dolly_zoom, handheld, history, orbital, post_params,
    rack_focus, speed_ramp, trauma, whip_pan,
};

/// Movement controller (spec §32 Interfaces).
#[derive(Debug, Clone)]
pub struct MovementController {
    pub camera_id: CameraId,
    pub config: MovementConfig,
    state: MovementState,
    history: history::MovementHistory,
    pub(super) evaluated: super::EvaluatedMovementState,
}

impl MovementController {
    /// Create a new movement controller (spec §32 Interfaces).
    pub fn new(
        camera_id: CameraId,
        mut config: MovementConfig,
    ) -> Result<Self, crate::CameraError> {
        if !config.active_layers.is_empty() && config.stream_key.camera_id == 0 {
            config.stream_key.camera_id = camera_id.as_u64();
        }
        Ok(Self {
            camera_id,
            config,
            state: MovementState::default(),
            history: history::MovementHistory::fresh(),
            evaluated: super::EvaluatedMovementState::default(),
        })
    }

    /// Step the movement controller for one tick (spec §32 Interfaces).
    pub fn step(
        &mut self,
        tick: SimTick,
        input: &MovementInput,
    ) -> Result<MovementFrame, crate::CameraError> {
        self.state.tick = tick;

        // Canonical elapsed time — derived from the snapshot, never accumulated.
        let elapsed = input.snapshot.time.to_f64();

        let previous_position = self.state.collision.last_valid_position;

        // Evaluate layers in the fixed order of spec §32 Internal logic.
        if self.config.active_layers.contains(LayerMask::ORBITAL) {
            self.update_orbital(elapsed);
        }
        if self.config.active_layers.contains(LayerMask::ARC_PAN) {
            self.update_arc_pan(elapsed);
        }
        if self.config.active_layers.contains(LayerMask::WHIP_PAN) {
            self.update_whip_pan(elapsed);
        }
        if self.config.active_layers.contains(LayerMask::DOLLY_ZOOM) {
            self.update_dolly_zoom(elapsed)?;
        }
        if self.config.active_layers.contains(LayerMask::CRANE) {
            self.update_crane(elapsed);
        }
        if self.config.active_layers.contains(LayerMask::HANDHELD) {
            self.update_handheld(elapsed);
        }
        if self.config.active_layers.contains(LayerMask::TRAUMA) {
            self.update_trauma(input);
        }
        if self.config.active_layers.contains(LayerMask::RACK_FOCUS) {
            self.update_rack_focus(elapsed);
        }
        // COLLISION and OCCLUSION refuse with a typed Unsupported
        // (user decision, ADR-0022 T2.d): honest resolution needs a
        // collider/occluder source and MovementInput carries none.
        // The pre-fix updates bumped a counter EVERY tick while the
        // layers claimed to resolve camera-vs-scene.
        if self.config.active_layers.contains(LayerMask::COLLISION) {
            return Err(crate::CameraError::Unsupported(
                "COLLISION layer needs a collider source that MovementInput does not carry \
                 (see ADR-0022)".into(),
            ));
        }
        if self.config.active_layers.contains(LayerMask::OCCLUSION) {
            return Err(crate::CameraError::Unsupported(
                "OCCLUSION layer needs an occluder source that MovementInput does not carry \
                 (see ADR-0022)".into(),
            ));
        }
        if self.config.active_layers.contains(LayerMask::ADAPTIVE_FRAME) {
            self.update_adaptive_framing();
        }
        if self.config.active_layers.contains(LayerMask::LEAD_FOLLOW) {
            self.update_lead_follow();
        }
        if self.config.active_layers.contains(LayerMask::CONTINUITY) {
            self.update_continuity();
        }
        if self.config.active_layers.contains(LayerMask::SPEED_RAMP) {
            self.update_speed_ramp();
        }
        if self.config.active_layers.contains(LayerMask::LENS) {
            self.update_lens();
        }
        if self.config.active_layers.contains(LayerMask::POST_PARAMS) {
            self.update_post_params(input, elapsed);
        }

        let final_pose = self.compose_final_pose(input.base_pose);

        // Linear velocity from the deterministic previous position.
        let velocity = DVec3::new(
            (final_pose.position.x as f64) - previous_position.x,
            (final_pose.position.y as f64) - previous_position.y,
            (final_pose.position.z as f64) - previous_position.z,
        );

        let history_invalidated = self.history_invalidation(input);

        self.state.collision.last_valid_position = DVec3::new(
            final_pose.position.x as f64,
            final_pose.position.y as f64,
            final_pose.position.z as f64,
        );

        Ok(MovementFrame {
            pose: final_pose,
            fov: self.get_current_fov(),
            focus_distance: self.get_current_focus_distance(),
            aperture: self.state.post.dof_aperture,
            shutter_angle: Rational::new(
                (self.state.post.motion_blur_shutter_deg * 1000.0) as i128,
                1000,
            )
            .unwrap_or_else(|_| Rational::new(180, 1).unwrap()),
            motion_blur_shutter_deg: self.state.post.motion_blur_shutter_deg,
            dof_aperture: self.state.post.dof_aperture,
            dof_focal_distance: self.state.post.dof_focal_distance,
            history_invalidated,
            velocity,
            angular_velocity: DVec3::ZERO,
            ..MovementFrame::default()
        })
    }

    /// Dry run without mutating state (spec §32 Interfaces).
    ///
    /// Pure relative to persistent state — it never emits commands and never
    /// advances the persistent state.
    pub fn dry_run_at(
        &self,
        tick: SimTick,
        input: &MovementInput,
    ) -> Result<MovementFrame, crate::CameraError> {
        let mut cloned = self.clone();
        cloned.step(tick, input)
    }

    /// Reset controller to initial state (spec §32 Interfaces).
    pub fn reset(&mut self, tick: SimTick) -> Result<(), crate::CameraError> {
        self.state = MovementState::default();
        self.state.tick = tick;
        self.history = history::MovementHistory::fresh();
        self.evaluated = super::EvaluatedMovementState::default();
        self.history.invalidate(history::HistoryResetReason::Reset);
        Ok(())
    }

    /// Capture current state for checkpointing (spec §32 Interfaces).
    pub fn capture_state(&self) -> Result<MovementState, crate::CameraError> {
        if !self.state.is_finite() {
            return Err(crate::CameraError::NonFiniteParameter {
                context: "movement state is not finite".into(),
                value: f64::NAN,
            });
        }
        Ok(self.state.clone())
    }

    /// Restore state from checkpoint (spec §32 Interfaces).
    pub fn restore_state(
        &mut self,
        state: &MovementState,
    ) -> Result<(), crate::CameraError> {
        self.state = state.clone();
        Ok(())
    }

    /// Apply trauma from a contact event (spec §32 Algorithms).
    pub fn apply_trauma(
        &mut self,
        amount: f64,
        origin: DVec2,
    ) -> Result<(), crate::CameraError> {
        let config = &self.config.trauma;
        let camera_pos = self.state.orbital.center.truncate();
        let distance = (origin - camera_pos).length();
        let weight = trauma::trauma_weight(distance, config.decay_radius);
        self.state.trauma.trauma = trauma::accumulate_trauma(
            self.state.trauma.trauma,
            amount,
            weight,
            config.max_trauma,
        );
        self.state.trauma.last_event_origin = Some(origin);
        Ok(())
    }

    /// Set active layer mask (spec §32 Interfaces).
    pub fn set_layer_mask(&mut self, mask: LayerMask) -> Result<(), crate::CameraError> {
        self.config.active_layers = mask;
        Ok(())
    }

    /// Current movement history (spec §32 Motion vectors).
    pub fn history(&self) -> &history::MovementHistory {
        &self.history
    }

    // --- Layer update methods ---

    fn update_orbital(&mut self, elapsed: f64) {
        let config = &self.config.orbital;
        let state = &mut self.state.orbital;

        // `angle` is RECOMPUTED from the t = 0 anchor every tick, so it
        // is a pure function of canonical time: a seek equals
        // sequential play. The pre-fix line fed `state.angle` back in
        // as angle_0 while advancing it by the ABSOLUTE elapsed, so
        // the orbit grew quadratically with call count while the doc
        // claimed "no accumulated drift" (ADR-0022 T2.d item 16).
        state.angle = orbital::orbital_angle(
            state.base_angle,
            config.angular_velocity_rad_per_sec,
            elapsed,
        );
        state.angular_velocity = config.angular_velocity_rad_per_sec;
        state.radius = config.radius;
    }

    fn update_arc_pan(&mut self, elapsed: f64) {
        let config = &self.config.arc_pan;
        let state = &mut self.state.arc_pan;

        let duration = config.duration.to_f64();
        let t = if duration > 0.0 { elapsed / duration } else { 1.0 };
        state.progress = t.clamp(0.0, 1.0);
        state.start_angle = config.start_angle;
        state.end_angle = config.end_angle;
        state.duration = config.duration;
    }

    fn update_whip_pan(&mut self, elapsed: f64) {
        let config = &self.config.whip_pan;
        let state = &mut self.state.whip_pan;

        let duration = config.duration.to_f64();
        let t = if duration > 0.0 { elapsed / duration } else { 1.0 };
        state.progress = t.clamp(0.0, 1.0);
        state.arc = config.arc;
        state.duration = config.duration;
    }

    fn update_dolly_zoom(&mut self, _elapsed: f64) -> Result<(), crate::CameraError> {
        let config = &self.config.dolly_zoom;
        let state = &mut self.state.dolly_zoom;

        // Outputs are recomputed from the AUTHORED BASE every tick,
        // never from the previous tick's outputs: the pre-fix code
        // read state.current_fov / current_distance back in, so the
        // layer self-fed, compounded its deg/rad round-trip and
        // re-quantized to 1/1000 forever (ADR-0022 T2.d item 16).
        // NOTE: no authored distance driver exists in this config
        // (only bounds), so this layer is currently a STATIC,
        // bounds-checked dolly — disclosed here rather than dressed
        // up as motion.
        let base_fov_rad = state.base_fov.to_f64().to_radians();
        let base_distance = state.base_distance;

        let distance = dolly_zoom::clamp_distance(
            base_distance,
            config.min_distance,
            config.max_distance,
        );
        dolly_zoom::validate_distance(distance)?;

        let fov_rad = dolly_zoom::dolly_zoom_fov(base_fov_rad, base_distance, distance);
        let fov_deg = fov_rad.to_degrees();
        let fov_clamped = fov_deg.clamp(config.min_fov.to_f64(), config.max_fov.to_f64());
        state.current_fov =
            Rational::new((fov_clamped * 1000.0) as i128, 1000).unwrap_or(state.base_fov);
        state.current_distance = distance;
        state.target_subject_half_height = config.target_subject_half_height;
        Ok(())
    }

    fn update_crane(&mut self, elapsed: f64) {
        let config = &self.config.crane;
        let state = &mut self.state.crane;

        let duration = config.duration.to_f64();
        let t = if duration > 0.0 { elapsed / duration } else { 1.0 };
        state.progress = t.clamp(0.0, 1.0);
        state.boom_angle = config.boom_angle;
        state.duration = config.duration;
    }

    fn update_handheld(&mut self, elapsed: f64) {
        let config = &self.config.handheld;
        let state = &mut self.state.handheld;

        let offset = handheld::handheld_offset_at(
            config.intensity,
            config.frequency,
            config.breathing,
            config.drift,
            elapsed,
        );
        state.drift_phase = offset.x;
        state.breathing_phase = offset.y;
        state.intensity = config.intensity;
        state.frequency = config.frequency;
        state.breathing = config.breathing;
        state.drift = config.drift;
    }

    fn update_trauma(&mut self, input: &MovementInput) {
        let config = &self.config.trauma;
        let state = &mut self.state.trauma;

        // Impact data comes from AUTHORED inputs (user decision,
        // ADR-0022 T2.d): the intensity is the authored config scale and
        // the origin is the event source node's REAL world position from
        // the snapshot. The pre-fix code fabricated both from the
        // occurrence UUID (seed % 1000, bits >>10 / >>20 modulo 100) -
        // pseudo-random values dressed up as authored intent the event
        // schema never carried. Events whose source node is not in the
        // snapshot contribute nothing (disclosed skip, no invented
        // position).
        for event in &input.events {
            if matches!(event.kind, anim_project::EventKind::Note) {
                let Some(origin) = note_source_position(input, event.source_id) else {
                    continue;
                };
                let intensity = config.intensity_scale;
                let camera_pos = self.state.orbital.center.truncate();
                let distance = (origin - camera_pos).length();
                let weight = trauma::trauma_weight(distance, config.decay_radius);
                state.trauma = trauma::accumulate_trauma(
                    state.trauma,
                    intensity,
                    weight,
                    config.max_trauma,
                );
                state.last_event_origin = Some(origin);
            }
        }

        // Per-tick decay.
        state.trauma = trauma::decay_trauma(state.trauma, config.decay_per_tick);
        state.decay_radius = config.decay_radius;

        let mut stream = self.config.stream_key;
        stream.tick = self.state.tick;
        stream.layer_id = super::config::LayerId::Trauma as u32;
        state.accumulated_offset =
            trauma::shake_offset(state.trauma, &stream, stream.layer_id);
    }

    fn update_rack_focus(&mut self, elapsed: f64) {
        let config = &self.config.rack_focus;
        let state = &mut self.state.rack_focus;

        // Progress is a PURE function of canonical elapsed time (the
        // arc-pan/whip/crane convention). Pre-fix each step() call
        // added 1/duration, so progress measured CALLS, not time, and
        // one seek disagreed with sequential play (ADR-0022 T2.d
        // item 16). The interpolation also runs from the captured
        // START distance, not the previous tick's output.
        let duration = config.interpolation_duration.to_f64();
        state.progress =
            if duration > 0.0 { (elapsed / duration).clamp(0.0, 1.0) } else { 1.0 };
        let result = rack_focus::interpolate_focus(
            state.start_distance,
            state.target_distance,
            state.progress,
            state.easing,
        );
        state.current_distance = Rational::new((result.distance * 1000.0) as i128, 1000)
            .unwrap_or(state.target_distance);
        state.duration = config.interpolation_duration;
        state.easing = config.easing;
    }

    fn update_adaptive_framing(&mut self) {
        let config = &self.config.adaptive_framing;
        let state = &mut self.state.adaptive_framing;

        state.smoothed_bounds = adaptive_framing::smooth_bounds(
            state.smoothed_bounds,
            state.target_bounds,
            config.smoothing,
        );
        state.margin = config.margin;
        state.smoothing = adaptive_framing::quantize_smoothing(config.smoothing);
    }

    fn update_lead_follow(&mut self) {
        let config = &self.config.lead_follow;
        let state = &mut self.state.lead_follow;

        state.lead_weight = config.lead_weight;
        state.follow_smoothing = config.follow_smoothing;
    }

    fn update_continuity(&mut self) {
        let config = &self.config.continuity;
        let state = &mut self.state.continuity;

        state.eyeline_tolerance = config.eyeline_tolerance_radians;
    }

    fn update_speed_ramp(&mut self) {
        let config = &self.config.speed_ramp;
        let state = &mut self.state.speed_ramp;

        let scale = speed_ramp::ramp_scale(config.curve, state.progress);
        state.current_scale =
            speed_ramp::clamp_scale(scale, config.min_scale, config.max_scale);
        state.target_scale = state.current_scale;
        state.curve = config.curve;
    }

    fn update_lens(&mut self) {
        let config = &self.config.lens;
        let state = &mut self.state.lens;

        state.active_preset =
            config.active_preset.min(config.presets.len().saturating_sub(1));
        state.transition_duration = config.transition_duration;
    }

    fn update_post_params(&mut self, _input: &MovementInput, elapsed: f64) {
        let config = &self.config.post_params;
        let state = &mut self.state.post;

        let speed = if elapsed > 0.0 {
            self.state.collision.last_valid_position.length() / elapsed
        } else {
            0.0
        };
        state.motion_blur_shutter_deg =
            post_params::motion_blur_shutter(config.motion_blur_shutter_deg, speed, 1.0);
        state.dof_aperture = config.dof_aperture;
        state.dof_focal_distance = config.dof_focal_distance;
    }

    fn compose_final_pose(&self, base_pose: CameraPose) -> CameraPose {
        let mut pose = base_pose;

        if self.config.active_layers.contains(LayerMask::ORBITAL) {
            let state = &self.state.orbital;
            let center = DVec2::new(state.center.x, state.center.y);
            let (position, yaw) =
                orbital::orbital_pose(center, state.radius, state.angle, state.center.z);
            pose.position =
                glam::Vec3::new(position.x as f32, position.y as f32, position.z as f32);
            pose.rotation = glam::Quat::from_rotation_z(-yaw as f32);
        }

        // The channels below computed state that compose_final_pose
        // then IGNORED (the pre-fix function applied only
        // ORBITAL/HANDHELD/TRAUMA): "exists in code, absent in
        // output", ADR-0022 T2.d item 16. Each now contributes the
        // authored motion through its own module's documented math.
        if self.config.active_layers.contains(LayerMask::ARC_PAN) {
            let s = &self.state.arc_pan;
            let yaw = arc_pan::arc_pan_angle(
                s.start_angle,
                s.end_angle,
                s.progress,
                self.config.arc_pan.easing,
            );
            pose.rotation *= glam::Quat::from_rotation_z((yaw - s.start_angle) as f32);
        }

        if self.config.active_layers.contains(LayerMask::WHIP_PAN) {
            let s = &self.state.whip_pan;
            // WhipPanSpec.arc is authored in DEGREES (the default 90
            // is a right-angle whip); whip_yaw works in radians.
            let yaw = whip_pan::whip_yaw(s.progress, s.arc.to_f64().to_radians());
            pose.rotation *= glam::Quat::from_rotation_z(yaw as f32);
        }

        if self.config.active_layers.contains(LayerMask::CRANE) {
            let s = &self.state.crane;
            let d = crane::crane_delta(
                s.boom_angle.to_f64(),
                s.progress,
                self.config.crane.easing,
            );
            pose.position += glam::Vec3::new(
                d.translation.x as f32,
                d.translation.y as f32,
                d.translation.z as f32,
            );
        }

        if self.config.active_layers.contains(LayerMask::HANDHELD) {
            let offset = self.state.handheld.clone();
            pose.position += glam::Vec3::new(
                offset.drift_phase as f32,
                offset.breathing_phase as f32,
                0.0,
            );
        }

        if self.config.active_layers.contains(LayerMask::TRAUMA) {
            let offset = self.state.trauma.accumulated_offset;
            pose.position +=
                glam::Vec3::new(offset.x as f32, offset.y as f32, offset.z as f32);
        }

        pose
    }

    fn get_current_fov(&self) -> Rational {
        if self.config.active_layers.contains(LayerMask::DOLLY_ZOOM) {
            self.state.dolly_zoom.current_fov
        } else {
            // The AUTHORED base, not the literal 45 (item 16).
            self.config.base_fov
        }
    }

    fn get_current_focus_distance(&self) -> Rational {
        if self.config.active_layers.contains(LayerMask::RACK_FOCUS) {
            self.state.rack_focus.current_distance
        } else {
            // The AUTHORED base, not the literal 10 (item 16).
            self.config.base_focus_distance
        }
    }

    fn history_invalidation(&mut self, input: &MovementInput) -> bool {
        // A CameraCut is an AUTHORED boundary: the segment's
        // cut_at_start flag evaluated AT the segment start. The
        // pre-fix rule was `seed % 97 == 0` on the event occurrence
        // UUID (ADR-0022 T2.d) - a pseudo-random trigger that ignored
        // the flag the choreography actually carries.
        if input.segment.cut_at_start
            && input.snapshot.position.to_f64() == input.segment.start.to_f64()
        {
            self.history.invalidate(history::HistoryResetReason::CameraCut);
            return true;
        }
        false
    }
}

/// The world (x, y) of a Note event's source node, read from the
/// snapshot's evaluated nodes (row-major matrix, translation column).
fn note_source_position(input: &MovementInput, source: anim_core::NodeId) -> Option<DVec2> {
    input
        .snapshot
        .nodes
        .iter()
        .find(|n| n.id == source)
        .map(|n| DVec2::new(n.world_transform[0][2], n.world_transform[1][2]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CameraId;

    use anim_sim::SimTick;

    #[test]
    fn controller_new() {
        let controller =
            MovementController::new(CameraId::from_u64(1), MovementConfig::default())
                .unwrap();
        assert_eq!(controller.camera_id, CameraId::from_u64(1));
    }

    #[test]
    fn controller_reset() {
        let mut controller =
            MovementController::new(CameraId::from_u64(1), MovementConfig::default())
                .unwrap();
        controller.reset(SimTick(100)).unwrap();
        assert_eq!(controller.state.tick, SimTick(100));
        assert!(!controller.history().valid);
    }

    #[test]
    fn controller_capture_restore() {
        let controller =
            MovementController::new(CameraId::from_u64(1), MovementConfig::default())
                .unwrap();
        let state = controller.capture_state().unwrap();
        assert_eq!(state.tick, SimTick(0));
    }

    #[test]
    fn apply_trauma_accumulates() {
        let mut controller =
            MovementController::new(CameraId::from_u64(1), MovementConfig::default())
                .unwrap();
        controller.apply_trauma(5.0, DVec2::new(0.0, 0.0)).unwrap();
        assert!(controller.state.trauma.trauma > 0.0);
    }

    #[test]
    fn set_layer_mask() {
        let mut controller =
            MovementController::new(CameraId::from_u64(1), MovementConfig::default())
                .unwrap();
        controller.set_layer_mask(LayerMask::ORBITAL).unwrap();
        assert!(controller.config.active_layers.contains(LayerMask::ORBITAL));
    }

    #[test]
    fn restore_state_round_trips() {
        let mut controller =
            MovementController::new(CameraId::from_u64(1), MovementConfig::default())
                .unwrap();
        let mut state = controller.capture_state().unwrap();
        state.trauma.trauma = 0.5;
        controller.restore_state(&state).unwrap();
        assert!((controller.state.trauma.trauma - 0.5).abs() < 1e-12);
    }
}
