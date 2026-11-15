//! T2.d item 16 (ADR-0022): the camera math must do what its names and
//! validation say. These tests pin the unambiguous correctness bugs —
//! starting with the projection feeding AUTHORED DEGREES into a
//! radians-expecting matrix builder while params.rs validates a
//! degrees-domain quantity.

use anim_camera::params::{CameraParams, ProjectionMode};
use anim_camera::projection::projection_matrix;
use anim_core::Rational;

#[test]
fn perspective_matrix_consumes_the_authored_degrees_as_degrees() {
    // fov_vertical is a DEGREES-domain quantity (params.rs validate
    // converts with to_radians before range-checking 1..140). A 90°
    // perspective must therefore have y-scale 1/tan(45°) = 1. The
    // pre-fix line handed the raw 90.0 to perspective_rh, which reads
    // RADIANS: the matrix was the perspective of a 5156° frustum.
    let params =
        CameraParams { fov_vertical: Rational::new(90, 1).unwrap(), ..Default::default() };
    let aspect = Rational::new(1, 1).unwrap();
    let m = projection_matrix(&params, aspect).expect("valid params");
    let expected_y = 1.0 / ((90.0_f64.to_radians()) / 2.0).tan() as f32;
    assert!(
        (m.y_axis.y - expected_y).abs() < 1e-5,
        "y-scale must be cot(fov_deg/2 as RADIANS) = {expected_y}, got {}",
        m.y_axis.y
    );
    // A square aspect means x-scale equals y-scale.
    assert!(
        (m.x_axis.x - expected_y).abs() < 1e-5,
        "x-scale must match y-scale at aspect 1, got {}",
        m.x_axis.x
    );
}

#[test]
fn perspective_matrix_uses_the_supplied_aspect() {
    let params =
        CameraParams { fov_vertical: Rational::new(90, 1).unwrap(), ..Default::default() };
    let m = projection_matrix(&params, Rational::new(2, 1).unwrap()).expect("valid");
    let y = 1.0 / ((90.0_f64.to_radians()) / 2.0).tan() as f32;
    assert!(
        (m.x_axis.x - y / 2.0).abs() < 1e-5,
        "aspect 2 must halve the x-scale ({}), got {}",
        y / 2.0,
        m.x_axis.x
    );
}

#[test]
fn orthographic_size_bounds_match_the_authored_size() {
    let params = CameraParams {
        projection: ProjectionMode::Orthographic,
        ortho_size: Rational::new(10, 1).unwrap(),
        ..Default::default()
    };
    let m = projection_matrix(&params, Rational::new(2, 1).unwrap()).expect("valid");
    // half_h = 5, half_w = 10: x-scale = 1/10 * ... orthographic_rh
    // puts 2/(r-l) in x_axis.x = 2/20 = 0.1.
    assert!((m.x_axis.x - 0.1).abs() < 1e-6, "x-scale {}", m.x_axis.x);
    assert!((m.y_axis.y - 0.2).abs() < 1e-6, "y-scale {}", m.y_axis.y);
}

// ---------------------------------------------------------------------------
// Item 16 (T2.d1): track cycle wraparound, pan hold, framing epsilon
// ---------------------------------------------------------------------------

use anim_camera::component::ConstraintSet;
use anim_camera::track::{evaluate_track, CameraKeyframe, CameraTrack, ExtrapolationMode};
use anim_camera::{Easing, FramePos};
use glam::{Quat, Vec3};

fn key_at(frame: i64) -> CameraKeyframe {
    CameraKeyframe {
        time: FramePos::new(frame, Rational::zero()).unwrap(),
        position: Vec3::new(frame as f32, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        roll: 0.0,
        fov_vertical: Rational::new(45, 1).unwrap(),
        easing: Easing::Linear,
    }
}

/// Item 16: Cycle pre-extrapolation used Rust's sign-keeping `%` on a
/// NEGATIVE f64 offset: `target_time` landed BEFORE keys[0], interp_at
/// found no bracketing segment and returned None — the camera simply
/// vanished before its first key. A cycle must wrap into the key span.
#[test]
fn cycle_pre_extrapolation_wraps_into_the_span_instead_of_vanishing() {
    let track = CameraTrack {
        keys: vec![key_at(10), key_at(20)],
        pre_extrapolation: ExtrapolationMode::Cycle,
        post_extrapolation: ExtrapolationMode::Hold,
    };
    // Frame 5 is five frames BEFORE the first key; a cycle of length 10
    // must land the evaluation at the same content as frame 15
    // (position x = 15), not None.
    let at = FramePos::new(5, Rational::zero()).unwrap();
    let got = evaluate_track(&track, at);
    let wrapped = got.expect("a cycled track must NEVER vanish before its first key");
    let reference = evaluate_track(&track, FramePos::new(15, Rational::zero()).unwrap())
        .expect("frame 15 is inside the span");
    assert!(
        (wrapped.position.x - reference.position.x).abs() < 1e-5,
        "cycle at frame 5 must equal frame 15 content ({}), got {}",
        reference.position.x,
        wrapped.position.x
    );
}

/// Item 16: pan deltas must HOLD past the span end instead of snapping
/// back to zero (returning None outside the span made the composed
/// camera jump the full pan delta backwards at the last frame).
#[test]
fn pan_holds_its_delta_past_the_span_end() {
    let layer = {
        use anim_camera::motion::pan::pan_layer;
        use anim_camera::motion::MotionLayerId;
        pan_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            90.0,
            0,
        )
    };
    let after = anim_camera::motion::pan::pan_at(
        &layer,
        FramePos::new(200, Rational::zero()).unwrap(),
    );
    assert!(after.is_some(), "a finished pan must hold its delta, not return None");
    assert!(
        (after.unwrap().to_f64() - 90.0).abs() < 1e-6,
        "the held delta must be the full authored pan, got {:?}",
        after.map(|r| r.to_f64())
    );
    let before = anim_camera::motion::pan::pan_at(
        &layer,
        FramePos::new(-50, Rational::zero()).unwrap(),
    );
    assert!(before.is_some(), "a not-yet-started pan must evaluate as zero, not vanish");
    assert!(before.unwrap().to_f64().abs() < 1e-6);
}

/// Item 16: the framing solver must not decide feasibility with exact
/// float equality: a required distance that differs from the clamp
/// boundary by 1e-13 is FEASIBLE, not a hard-constraint failure with a
/// sub-ULP residual.
#[test]
fn framing_feasibility_uses_a_tolerance_not_float_equality() {
    let subject =
        anim_camera::SubjectBounds { min_x: 0.0, max_x: 2.0, min_y: 0.0, max_y: 1.0 };
    let target = anim_camera::FramingSpec {
        target_screen_size: 1.0,
        enabled: true,
        ..Default::default()
    };
    // The exact required distance for this geometry at fov pi/4:
    let required = (2.0_f64 / 2.0) / ((std::f64::consts::PI / 4.0) / 2.0).tan();
    let constraints = ConstraintSet {
        min_distance: required * (1.0 + 1e-13),
        max_distance: 1e9,
        min_pitch: -1.0,
        max_pitch: 1.0,
        hard_constraints: true,
    };
    let solution = anim_camera::framing::solve_framing(&subject, &target, &constraints);
    assert!(
        solution.feasible,
        "a {} relative shortfall past the clamp is float noise, not infeasibility \
         (residual {})",
        1e-13, solution.residual
    );
    assert!(
        solution.residual < 1e-9,
        "residual must be ~0 at noise level, got {}",
        solution.residual
    );
}

/// Item 16: the ramp must follow the AUTHORED easing on layer.amount.
/// Midway through an EaseIn layer, the amount is u² = 0.25, not the
/// fabricated linear 0.5 the pre-fix loop emitted regardless of the
/// authored curve.
#[test]
fn motion_amount_respects_the_authored_easing() {
    use anim_camera::motion::{
        evaluate_motion_layers, MotionKind, MotionLayer, MotionLayerId,
    };
    let fp = |f: i64| FramePos::new(f, Rational::zero()).unwrap();
    let mut layer = MotionLayer::default();
    layer.id = MotionLayerId::from_u64(7);
    layer.kind = MotionKind::Pan { delta: Rational::new(90, 1).unwrap() };
    layer.span = (fp(0), fp(100));
    layer.amount = CameraKeyframe {
        time: fp(0),
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        roll: 0.0,
        fov_vertical: Rational::new(45, 1).unwrap(),
        easing: Easing::EaseIn,
    };
    let out = evaluate_motion_layers(std::slice::from_ref(&layer), fp(50));
    let (_, _, amount) = &out[0];
    assert!(
        (amount.to_f64() - 0.25).abs() < 1e-6,
        "EaseIn at the halfway point must yield 0.25, got {} \
         (the pre-fix ramp ignored the authored easing and said 0.5)",
        amount.to_f64()
    );
}

/// Item 16: equal priorities must tie-break by layer id, so insertion
/// order cannot leak into the evaluation order.
#[test]
fn motion_layers_tie_break_by_id_not_insertion_order() {
    use anim_camera::component::CameraComponent;
    use anim_camera::motion::{add_motion_layer, MotionKind, MotionLayer, MotionLayerId};
    let fp = |f: i64| FramePos::new(f, Rational::zero()).unwrap();
    let mk = |id: u64| {
        let mut layer = MotionLayer::default();
        layer.id = MotionLayerId::from_u64(id);
        layer.kind = MotionKind::Pan { delta: Rational::new(10, 1).unwrap() };
        layer.span = (fp(0), fp(10));
        layer.priority = 5;
        layer
    };
    let mut component = CameraComponent::default();
    // Insert in DESCENDING id order at EQUAL priority.
    add_motion_layer(&mut component, mk(3)).unwrap();
    add_motion_layer(&mut component, mk(1)).unwrap();
    let order: Vec<u64> = component.motion.iter().map(|l| l.id.as_u64()).collect();
    assert_eq!(
        order,
        vec![1, 3],
        "equal priorities must canonicalize to id order (stable-insertion \
         order made this [3, 1] pre-fix)"
    );
}
