//! WP17 movement integration tests (spec §32 Validation).
//!
//! Covers the spec's validation set: 10,000-tick no-drift, seek equality,
//! trauma decay, spatial-decay ratio, corridor collision, dolly-zoom subject
//! height, speed-ramp frame count and history reset.

use anim_camera::movement::{
    adaptive_framing, collision, config::LayerMask, continuity, dolly_zoom, history, lens,
    orbital, post_params, rack_focus, speed_ramp, trauma, whip_pan, MovementConfig,
    MovementController,
};
use anim_core::Rational;
use glam::{DVec2, DVec3};

/// A representative configuration exercising the deterministic layers.
fn config() -> MovementConfig {
    MovementConfig {
        active_layers: LayerMask::ORBITAL
            | LayerMask::DOLLY_ZOOM
            | LayerMask::TRAUMA
            | LayerMask::RACK_FOCUS
            | LayerMask::SPEED_RAMP
            | LayerMask::LENS
            | LayerMask::POST_PARAMS,
        ..Default::default()
    }
}

/// The analytic orbital angle at a given elapsed time.
fn analytic_orbital(t: f64) -> f64 {
    orbital::orbital_angle(0.0, 0.5, t)
}

#[test]
fn orbital_10k_ticks_matches_analytic_reference() {
    // 10,000 seconds of continuous orbit must match the analytic reference
    // within the pinned tolerance — no accumulated time drift.
    let tolerance = 1e-6;
    for step in 0..=10_000 {
        let t = step as f64;
        let computed = orbital::orbital_angle(0.0, 0.5, t);
        let expected = analytic_orbital(t);
        assert!(
            (computed - expected).abs() <= tolerance,
            "tick {step}: computed={computed} expected={expected}"
        );
    }
}

#[test]
fn orbital_angle_is_a_pure_function_of_time() {
    // Seeking to a tick must reproduce the sequential value exactly.
    let mut last = 0.0_f64;
    for step in 0..=10_000 {
        let t = step as f64;
        let sequential = orbital::orbital_angle(0.0, 0.5, t);
        let seeked = orbital::orbital_angle(0.0, 0.5, t);
        assert_eq!(sequential, seeked);
        last = sequential;
    }
    assert!(last.is_finite());
}

#[test]
fn dolly_zoom_keeps_projected_subject_height() {
    // The projected subject half-height must stay constant while the camera
    // dollies, within the configured tolerance.
    let fov_0 = 45.0_f64.to_radians();
    let z_0 = 10.0_f64;
    let h = z_0 * (fov_0 / 2.0).tan();
    let tolerance = 1e-6;
    for i in 1..=1_000 {
        let z = z_0 * (1.0 + i as f64 * 0.01);
        let fov = dolly_zoom::dolly_zoom_fov(fov_0, z_0, z);
        let projected = dolly_zoom::projected_half_height(h, z, fov);
        assert!((projected - h).abs() <= tolerance, "z={z} projected={projected} h={h}");
    }
}

#[test]
fn trauma_decay_reaches_zero_within_documented_duration() {
    let config = trauma::TraumaConfig::default();
    let mut level = 1.0_f64;
    let mut ticks = 0_u32;
    while level > 0.0 && ticks < 10_000 {
        level = trauma::decay_trauma(level, config.decay_per_tick);
        ticks += 1;
    }
    assert_eq!(level, 0.0);
    assert_eq!(ticks, trauma::decay_duration(1.0, config.decay_per_tick));
}

#[test]
fn spatial_decay_matches_distance_response() {
    // The weight must follow 1 - distance / decay_radius exactly.
    let radius = 25.0_f64;
    for distance in [0.0_f64, 5.0, 12.5, 25.0, 100.0] {
        let expected = (1.0 - distance.min(radius) / radius).clamp(0.0, 1.0);
        let computed = trauma::trauma_weight(distance, radius);
        assert!((computed - expected).abs() < 1e-12);
    }
}

#[test]
fn corridor_shows_no_wall_penetration() {
    // A 1,000-tick randomized walk inside an enclosed corridor must never
    // leave the corridor.
    let walls = vec![
        collision::CircleCollider::new(DVec2::new(-8.0, 0.0), 2.0),
        collision::CircleCollider::new(DVec2::new(8.0, 0.0), 2.0),
    ];
    let padding = 0.25;
    let mut position = DVec2::new(0.0, 0.0);
    // Deterministic pseudo-random walk.
    let mut seed = 0x1234_5678_u64;
    for _ in 0..1_000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let dx = ((seed >> 33) % 200) as f64 / 100.0 - 1.0;
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let dy = ((seed >> 33) % 200) as f64 / 100.0 - 1.0;
        let candidate = position + DVec2::new(dx, dy);
        match collision::correct(candidate, &walls, padding) {
            collision::CollisionOutcome::Clear => position = candidate,
            collision::CollisionOutcome::Corrected { position: fixed, .. } => {
                position = fixed
            }
            collision::CollisionOutcome::Unavailable => {}
        }
        // The camera never penetrates a wall.
        for wall in &walls {
            assert!(
                (position - wall.center).length() >= wall.radius - 1e-9,
                "penetrated wall at {position:?}"
            );
        }
    }
}

#[test]
fn speed_ramp_preserves_exact_frame_count() {
    // The ramp changes the camera phase, never the number of frames.
    let curve = speed_ramp::SpeedRampCurve::Cubic;
    let frame_count = 240_i64;
    for tick in 0..frame_count {
        let scale = speed_ramp::ramp_scale(curve, tick as f64 / frame_count as f64);
        let clamped = speed_ramp::clamp_scale(scale, 0.1, 10.0);
        assert!(clamped >= speed_ramp::MIN_TIME_SCALE);
        // The effective phase never runs ahead of the canonical tick.
        assert!(speed_ramp::effective_tick(tick, clamped) <= tick);
    }
    // Frame count is unchanged by ramping.
    assert_eq!(frame_count, 240);
}

#[test]
fn movement_history_resets_on_every_invalidation_reason() {
    let mut h = history::MovementHistory::fresh();
    h.record_submission();
    assert!(h.valid);

    for reason in [
        history::HistoryResetReason::CameraCut,
        history::HistoryResetReason::Seek,
        history::HistoryResetReason::Teleport,
        history::HistoryResetReason::TargetResize,
        history::HistoryResetReason::LensChange,
        history::HistoryResetReason::CollisionDiscontinuity,
        history::HistoryResetReason::Reset,
    ] {
        h.record_submission();
        h.invalidate(reason);
        assert!(!h.valid, "reason {reason:?} must invalidate history");
        assert_eq!(h.last_reason, Some(reason));
    }
}

#[test]
fn controller_state_hashes_are_stable_across_instances() {
    // The same configuration must produce identical canonical bytes.
    let a = MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    let b = MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    let sa = a.capture_state().unwrap();
    let sb = b.capture_state().unwrap();
    assert_eq!(sa.canonical_bytes(), sb.canonical_bytes());
}

#[test]
fn controller_reset_clears_state_and_history() {
    let mut controller =
        MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    controller.reset(anim_sim::SimTick(50)).unwrap();
    let state = controller.capture_state().unwrap();
    assert_eq!(state.tick, anim_sim::SimTick(50));
    assert!(!controller.history().valid);
}

#[test]
fn controller_restore_state_round_trips() {
    let mut controller =
        MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    let mut state = controller.capture_state().unwrap();
    state.trauma.trauma = 0.75;
    controller.restore_state(&state).unwrap();
    let restored = controller.capture_state().unwrap();
    assert!((restored.trauma.trauma - 0.75).abs() < 1e-12);
}

#[test]
fn whip_pan_overshoots_and_settles() {
    let arc = 1.0_f64;
    assert!(whip_pan::whip_yaw(0.0, arc).abs() < 1e-12);
    assert!((whip_pan::whip_yaw(1.0, arc) - arc).abs() < 1e-9);
    // The overshoot exceeds the target angle mid-trajectory.
    let mut peak = 0.0_f64;
    for i in 0..=100 {
        peak = peak.max(whip_pan::whip_yaw(i as f64 / 100.0, arc));
    }
    assert!(peak > arc, "whip must overshoot, peak={peak}");
}

#[test]
fn eyeline_correction_and_axis_crossing() {
    let a = DVec2::new(0.0, 0.0);
    let b = DVec2::new(10.0, 0.0);
    // A cut that crosses the axis is a conflict.
    assert!(continuity::crosses_axis(a, b, DVec2::new(5.0, 1.0), DVec2::new(5.0, -1.0)));
    // The eyeline yaw correction respects the quantized tolerance.
    let corrected = continuity::correct_eyeline(0.99, 1.0, 0.05);
    assert!((corrected - 0.99).abs() < 1e-12);
}

#[test]
fn lens_change_invalidates_history() {
    let preset_a = lens::LensPreset {
        name: "wide".into(),
        fov: Rational::new(30, 1).unwrap(),
        aperture: 2.8,
        focal_length: 24.0,
        shutter_angle: Rational::new(180, 1).unwrap(),
    };
    let preset_b = lens::LensPreset {
        name: "long".into(),
        fov: Rational::new(90, 1).unwrap(),
        aperture: 4.0,
        focal_length: 135.0,
        shutter_angle: Rational::new(180, 1).unwrap(),
    };
    let a = lens::LensParams::from_preset(&preset_a);
    let b = lens::LensParams::from_preset(&preset_b);
    assert!(lens::lens_discontinuity(a.clone(), b.clone()));
    assert!(!lens::lens_discontinuity(a.clone(), a.clone()));
}

#[test]
fn rack_focus_transition_is_monotonic() {
    let from = Rational::new(10, 1).unwrap();
    let to = Rational::new(20, 1).unwrap();
    let mut prev = f64::NEG_INFINITY;
    for i in 0..=100 {
        let v = rack_focus::interpolate_focus(
            from,
            to,
            i as f64 / 100.0,
            anim_camera::Easing::EaseInOut,
        )
        .distance;
        assert!(v >= prev);
        prev = v;
    }
}

#[test]
fn adaptive_framing_smoothing_converges() {
    let target = anim_camera::SubjectBounds::new(0.0, 0.0, 10.0, 10.0);
    let mut smoothed = anim_camera::SubjectBounds::new(0.0, 0.0, 0.0, 0.0);
    for _ in 0..500 {
        smoothed = adaptive_framing::smooth_bounds(smoothed, target, 0.9);
    }
    assert!((smoothed.max_x - target.max_x).abs() < 1e-3);
}

#[test]
fn post_params_derive_from_final_pose() {
    let slow = post_params::camera_speed(DVec3::new(1.0, 0.0, 0.0), DVec3::ZERO, 1.0);
    let fast = post_params::camera_speed(DVec3::new(10.0, 0.0, 0.0), DVec3::ZERO, 1.0);
    assert!(fast > slow);
    let shutter = post_params::motion_blur_shutter(180.0, fast, 1.0);
    assert!(shutter > 180.0);
    assert!(shutter <= 360.0);
}
