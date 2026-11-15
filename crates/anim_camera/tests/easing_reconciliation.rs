//! ADR-0022 T2.c (user decision "Canonical 3 + mapping"): the camera's
//! authored Easing vocabulary must MAP onto the canonical anim_project
//! set {Linear, Smooth, Step}, not fork it.
//!
//! `Easing::EaseInOut` is the camera name for the canonical `Smooth`
//! curve (EASE v1: u²(3−2u)). At HEAD the camera instead evaluated a
//! piecewise quadratic (u<0.5 ? 2u² : 1−2(1−u)²), so the same authored
//! curve disagreed with scene-property evaluation: at u=1/4 the camera
//! produced 0.125 while the canonical Smooth produces 0.15625.

use anim_camera::track::{CameraKeyframe, CameraTrack, ExtrapolationMode};
use anim_camera::{Easing, FramePos, Rational};

fn fp(tick: i64) -> FramePos {
    FramePos::new(tick, Rational::zero()).unwrap()
}

fn track_key(tick: i64, x: f64, easing: Easing) -> CameraKeyframe {
    CameraKeyframe {
        time: fp(tick),
        position: glam::Vec3::new(x as f32, 0.0, 0.0),
        rotation: glam::Quat::IDENTITY,
        roll: x,
        fov_vertical: Rational::new(50, 1).unwrap(),
        easing,
    }
}

/// The mapping table itself, pinned at every site the camera uses.
/// `apply_easing` is the ONE implementation (track.rs); this test was
/// compile-red at HEAD (the function did not exist) and pins:
/// EaseInOut BIT-EXACTLY equals the canonical EASE v1 expression
/// (same operand order as anim_scene::properties::apply_easing_f64),
/// EaseIn/EaseOut stay pure-power camera internals, Step holds the
/// preceding value, and the endpoints are exact for every variant.
#[test]
fn mapping_table_is_pinned_for_every_camera_easing_variant() {
    for i in 0..=100u32 {
        let u = f64::from(i) / 100.0;
        // Canonical Smooth, operand order identical to the scene
        // evaluator's EASE v1 arm - agreement is bit-exact, not a
        // tolerance match.
        assert_eq!(
            anim_camera::apply_easing(Easing::EaseInOut, u),
            u * u * (3.0 - 2.0 * u),
            "EaseInOut must BE the canonical Smooth expression at u={u}"
        );
        assert_eq!(anim_camera::apply_easing(Easing::Linear, u), u);
        assert_eq!(anim_camera::apply_easing(Easing::EaseIn, u), u * u);
        assert_eq!(
            anim_camera::apply_easing(Easing::EaseOut, u),
            1.0 - (1.0 - u) * (1.0 - u)
        );
        let step = anim_camera::apply_easing(Easing::Step, u);
        assert_eq!(step, if u < 1.0 { 0.0 } else { 1.0 });
    }
    // Endpoints exact for the in/out curve (document invariants).
    assert_eq!(anim_camera::apply_easing(Easing::EaseInOut, 0.0), 0.0);
    assert_eq!(anim_camera::apply_easing(Easing::EaseInOut, 1.0), 1.0);
    // The midpoint where the old piecewise quadratic and the canonical
    // curve happened to agree: 0.5.
    assert_eq!(anim_camera::apply_easing(Easing::EaseInOut, 0.5), 0.5);
}
/// The documented mapping: camera EaseInOut evaluated through
/// evaluate_track at exactly 1/4 of the span must equal the canonical
/// smoothstep coefficient 0.15625 (= (1/4)²·(3−2·(1/4))), which is
/// exact in binary floating point. Baseline (piecewise quadratic 2u²)
/// produced 0.125 — a 25% relative disagreement at the quarter point.
#[test]
fn camera_ease_in_out_matches_the_canonical_smooth_coefficient() {
    let track = CameraTrack {
        keys: vec![track_key(0, 0.0, Easing::EaseInOut), track_key(4, 1.0, Easing::Linear)],
        pre_extrapolation: ExtrapolationMode::Hold,
        post_extrapolation: ExtrapolationMode::Hold,
    };
    let at_quarter =
        anim_camera::track::evaluate_track(&track, fp(1)).expect("inside the segment");
    let expected = 0.15625_f64;
    assert!(
        (at_quarter.roll - expected).abs() < 1e-12,
        "EaseInOut at u=1/4 must be the canonical Smooth value {expected}, \
         got {} (piecewise quadratic 2u^2 = 0.125 is NOT the canonical curve)",
        at_quarter.roll
    );
    assert!(
        ((at_quarter.position.x as f64) - expected).abs() < 1e-6,
        "position mix must use the same eased coefficient, got {}",
        at_quarter.position.x
    );
}

/// Cross-pipeline reconciliation: evaluate the SAME fractional position
/// through the canonical scene-property evaluator (Smooth easing, EASE
/// v1) and through the camera track (EaseInOut); the two must agree.
#[test]
fn camera_and_scene_agree_on_the_in_out_curve() {
    // Canonical: keys at exact rational times 0 and 4, Float 0.0 -> 1.0,
    // Smooth easing; evaluate at t = 1 (u = 1/4).
    let canonical_track = anim_project::PropertyTrack {
        default: Some(anim_project::PropertyValue::Float(0.0)),
        keys: vec![
            anim_project::PropertyKey {
                time: Rational::new(0, 1).unwrap(),
                value: anim_project::PropertyValue::Float(0.0),
                easing: anim_project::Easing::Smooth,
            },
            anim_project::PropertyKey {
                time: Rational::new(4, 1).unwrap(),
                value: anim_project::PropertyValue::Float(1.0),
                easing: anim_project::Easing::Linear,
            },
        ],
    };
    let canonical = anim_scene::properties::evaluate_property(
        &canonical_track,
        &Rational::new(1, 1).unwrap(),
        "camera_test_subject",
    )
    .expect("canonical evaluation");
    let anim_project::PropertyValue::Float(canonical_u) = canonical else {
        panic!("expected a float property value");
    };

    let track = CameraTrack {
        keys: vec![track_key(0, 0.0, Easing::EaseInOut), track_key(4, 1.0, Easing::Linear)],
        pre_extrapolation: ExtrapolationMode::Hold,
        post_extrapolation: ExtrapolationMode::Hold,
    };
    let camera =
        anim_camera::track::evaluate_track(&track, fp(1)).expect("inside the segment");

    assert!(
        (camera.roll - canonical_u).abs() <= 1e-15,
        "camera EaseInOut ({}) and canonical Smooth ({}) evaluated at the \
         same 1/4 interval fraction must be the same number",
        camera.roll,
        canonical_u
    );
}
