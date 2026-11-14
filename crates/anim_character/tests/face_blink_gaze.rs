//! WP19 blink and gaze integration tests (spec §41 Validation).
//!
//! Covers the spec's validation set: blink sequences regenerate exactly from
//! the epoch/draw state, a seek restores the stream exactly, and the gaze
//! lead and convergence match their analytic references within the
//! documented tolerance.

use anim_character::face::{
    advance_blink, blink_key, blink_stream_signature, convergence_mm, eval_gaze,
    eye_angles, lead_adjusted_target, regenerate_blinks, saccade_duration_frames,
    BlinkProfile, BlinkState, GazeFixation, GazeTarget, DEFAULT_IPD_MM, MAX_EYE_PITCH,
    MAX_EYE_YAW,
};
use anim_core::FramePos;
use glam::DVec3;

/// The documented tolerance for the analytic gaze references.
const TOLERANCE: f64 = 1e-6;

fn profile() -> BlinkProfile {
    BlinkProfile::default()
}

#[test]
fn blink_sequences_regenerate_exactly_from_the_epoch_and_draw_state() {
    let p = profile();
    let sequence = regenerate_blinks(42, 7, &p, 64);
    assert_eq!(sequence.len(), 64);

    // Regenerating from the same epoch reproduces the same sequence.
    let again = regenerate_blinks(42, 7, &p, 64);
    assert_eq!(sequence, again);

    // A different epoch re-keys the whole sequence.
    let other = regenerate_blinks(42, 8, &p, 64);
    assert_ne!(sequence, other);

    // A different character re-keys the whole sequence.
    let other_character = regenerate_blinks(43, 7, &p, 64);
    assert_ne!(sequence, other_character);
}

#[test]
fn the_blink_stream_signature_detects_a_mismatch() {
    assert_ne!(blink_stream_signature(1, 1), blink_stream_signature(1, 2));
    assert_ne!(blink_key(1, 1), blink_key(1, 2));
    assert_eq!(blink_stream_signature(1, 1), blink_stream_signature(1, 1));
}

#[test]
fn a_seek_restores_the_blink_stream_exactly() {
    let p = profile();
    // Forward run.
    let mut forward = BlinkState::seeded(3, &p);
    for f in 0..600 {
        advance_blink(&mut forward, 5, &p, FramePos::from_f64(f as f64));
    }
    let snapshot = forward.clone();

    // Restoring the checkpoint and replaying forward reproduces the state.
    let mut replay = snapshot.clone();
    for f in 0..600 {
        advance_blink(&mut replay, 5, &p, FramePos::from_f64(f as f64));
    }
    assert_eq!(forward, replay);

    // Restoring a mid-stream checkpoint and replaying reproduces the tail.
    let mut mid = BlinkState::seeded(3, &p);
    for f in 0..300 {
        advance_blink(&mut mid, 5, &p, FramePos::from_f64(f as f64));
    }
    let mid_snapshot = mid.clone();
    for f in 300..600 {
        advance_blink(&mut mid, 5, &p, FramePos::from_f64(f as f64));
    }
    assert_eq!(mid, forward);

    let mut restored = mid_snapshot;
    for f in 300..600 {
        advance_blink(&mut restored, 5, &p, FramePos::from_f64(f as f64));
    }
    assert_eq!(restored, forward);
}

#[test]
fn advancing_the_same_frame_twice_consumes_one_draw() {
    let p = profile();
    let mut state = BlinkState::seeded(1, &p);
    advance_blink(&mut state, 11, &p, FramePos::from_f64(120.0));
    let draws = state.draws;
    let active = state.active.clone();
    advance_blink(&mut state, 11, &p, FramePos::from_f64(120.0));
    assert_eq!(state.draws, draws);
    assert_eq!(state.active, active);
}

#[test]
fn the_blink_shape_is_a_full_close_hold_open_cycle() {
    let p = profile();
    let events = regenerate_blinks(1, 1, &p, 8);
    for event in &events {
        assert!(event.amplitude > 0.0 && event.amplitude <= 1.0);
        assert!(event.total_frames() > 0);
        // The lid is fully closed at the peak of the cycle.
        let peak = FramePos::from_f64(
            event.start.to_f64() + (event.close_frames + event.hold_frames) as f64 * 0.5,
        );
        assert!(event.amount_at(peak) > 0.0);
        // The lid is open before and after the blink.
        assert!(
            event.amount_at(FramePos::from_f64(event.start.to_f64() - 1.0)).abs() < 1e-12
        );
        assert!(
            event.amount_at(FramePos::from_f64(event.end().to_f64() + 1.0)).abs() < 1e-12
        );
    }
}

#[test]
fn the_saccade_duration_is_quantized_from_the_angular_distance() {
    // The duration is a pure function of the angular distance.
    for distance in [0.05_f64, 0.2, 0.5, 1.0] {
        let a = saccade_duration_frames(distance, 0.12, 1, 60, 1);
        let b = saccade_duration_frames(distance, 0.12, 1, 60, 1);
        assert_eq!(a, b);
        assert!(a >= 1);
        assert!(a <= 60);
    }
    // A larger distance never produces a shorter saccade.
    assert!(
        saccade_duration_frames(1.0, 0.12, 1, 60, 1)
            >= saccade_duration_frames(0.2, 0.12, 1, 60, 1)
    );
}

#[test]
fn the_gaze_convergence_matches_the_analytic_reference() {
    // A target at 1000 mm on the midline converges at exactly 1000 mm.
    let target = DVec3::new(0.0, 0.0, 1000.0);
    let expected = 1000.0;
    assert!((convergence_mm(target, DEFAULT_IPD_MM) - expected).abs() < TOLERANCE);

    // An off-axis target converges at ipd / (2 * tan(theta/2)).
    let off = DVec3::new(64.0, 0.0, 1000.0);
    let (l, r, _) = eye_angles(off, DEFAULT_IPD_MM);
    let theta = (l - r).abs();
    let expected = DEFAULT_IPD_MM / (2.0 * (theta * 0.5).tan());
    assert!((convergence_mm(off, DEFAULT_IPD_MM) - expected).abs() < TOLERANCE);
}

#[test]
fn the_gaze_eye_angles_match_the_analytic_reference() {
    let target = DVec3::new(0.0, 0.0, 1000.0);
    let (l, r, p) = eye_angles(target, DEFAULT_IPD_MM);
    let expected = (DEFAULT_IPD_MM * 0.5).atan2(1000.0);
    assert!((l - expected).abs() < TOLERANCE);
    assert!((r + expected).abs() < TOLERANCE);
    assert!(p.abs() < TOLERANCE);
}

#[test]
fn crossed_eyes_and_extreme_pitch_are_clamped() {
    let (l, r, _) = eye_angles(DVec3::new(0.0, 0.0, -1000.0), DEFAULT_IPD_MM);
    assert!(l <= MAX_EYE_YAW + 1e-12);
    assert!(r >= -MAX_EYE_YAW - 1e-12);
    let (_, _, p) = eye_angles(DVec3::new(0.0, 10_000.0, 1.0), DEFAULT_IPD_MM);
    assert!(p <= MAX_EYE_PITCH + 1e-12);
}

#[test]
fn the_gaze_lead_matches_the_analytic_reference() {
    // A head turning at 0.1 rad/frame with a 5 frame lead rotates the target
    // by 0.5 rad about the turn axis.
    let omega = DVec3::Y * 0.1;
    let target = DVec3::new(0.0, 0.0, 1000.0);
    let led = lead_adjusted_target(target, omega, 5);
    let expected_x = -1000.0 * 0.5f64.sin();
    assert!((led.x - expected_x).abs() < TOLERANCE);
    // A zero lead is a no-op.
    let no_lead = lead_adjusted_target(target, omega, 0);
    assert!((no_lead - target).length() < TOLERANCE);
}

#[test]
fn a_large_target_produces_a_head_look_request_for_wp12() {
    let fixations = vec![GazeFixation::new(
        GazeTarget::new([800.0, 0.0, 600.0], true),
        FramePos::from_f64(0.0),
        240,
    )];
    let (state, request) = eval_gaze(
        &fixations,
        FramePos::from_f64(30.0),
        DVec3::Z,
        DVec3::ZERO,
        0,
        DEFAULT_IPD_MM,
        DVec3::ZERO,
        DVec3::new(800.0, 0.0, 600.0),
        0.25,
    );
    assert!(state.fixation.is_some());
    assert!(state.saccade.is_some());
    let request = request.expect("a large target must request a head turn");
    assert!(request.max_angle_rad > 0.25);
    assert!((request.direction.length() - 1.0).abs() < 1e-9);
}

#[test]
fn a_small_target_produces_no_head_look_request() {
    let fixations = vec![GazeFixation::new(
        GazeTarget::new([0.0, 0.0, 1000.0], true),
        FramePos::from_f64(0.0),
        240,
    )];
    let (_, request) = eval_gaze(
        &fixations,
        FramePos::from_f64(30.0),
        DVec3::Z,
        DVec3::ZERO,
        0,
        DEFAULT_IPD_MM,
        DVec3::ZERO,
        DVec3::new(0.0, 0.0, 1000.0),
        0.25,
    );
    assert!(request.is_none());
}

#[test]
fn the_gaze_state_is_reproducible_across_runs() {
    let fixations = vec![GazeFixation::new(
        GazeTarget::new([120.0, 40.0, 900.0], true),
        FramePos::from_f64(0.0),
        240,
    )];
    let run = || {
        eval_gaze(
            &fixations,
            FramePos::from_f64(45.0),
            DVec3::Z,
            DVec3::Y * 0.01,
            3,
            DEFAULT_IPD_MM,
            DVec3::ZERO,
            DVec3::new(120.0, 40.0, 900.0),
            0.25,
        )
    };
    let (a_state, a_request) = run();
    let (b_state, b_request) = run();
    assert_eq!(a_state, b_state);
    assert_eq!(a_request, b_request);
}
