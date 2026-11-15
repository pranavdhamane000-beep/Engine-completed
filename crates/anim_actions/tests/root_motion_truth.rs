//! T2.f item 11 (ADR-0022): the root-motion unit contract. Version 1
//! stamped key times as FRAMES wearing a seconds type while integrating
//! in seconds, silently reused the first profile for repeated phase
//! kinds, fell back to speed 0 for unmatched phases, and returned an
//! empty Vec for a zero frame rate. Version 2: exact rational seconds,
//! positional profile binding validated against the phase legs, typed
//! refusals.

use anim_actions::root_motion::{integrate, ROOT_MOTION_ALGORITHM_VERSION};
use anim_actions::types::{ActionPhase, ActionPhaseLeg, RootMotionLeg};
use anim_core::{FramePos, FrameRate, Rational};

fn leg(kind: ActionPhaseLeg, speed: f64) -> RootMotionLeg {
    RootMotionLeg { leg: kind, speed, acceleration: 0.0 }
}

fn phase(kind: ActionPhaseLeg, start: i64, end: i64) -> ActionPhase {
    ActionPhase {
        leg: kind,
        start: FramePos::new(start, Rational::zero()).unwrap(),
        end: FramePos::new(end, Rational::zero()).unwrap(),
        ratio: Rational::new(1, 3).unwrap(),
    }
}

#[test]
fn algorithm_is_versioned_at_two() {
    // Pure runtime-red on baseline (constant was 1): the bake records
    // carry this value (T2.a), so documents integrated by the mixed-unit
    // version 1 are DETECTABLE and rebakeable.
    assert_eq!(
        ROOT_MOTION_ALGORITHM_VERSION, 2,
        "the unit contract changed; the algorithm version must move with it"
    );
}

#[test]
fn key_times_are_exact_rational_seconds() {
    let rate = FrameRate { num: 24, den: 1 };
    // Contact emits at EVERY frame, giving an exact key per offset.
    let keys = integrate(
        &[leg(ActionPhaseLeg::Contact, 2.0)],
        &[phase(ActionPhaseLeg::Contact, 0, 4)],
        rate,
        FramePos::new(0, Rational::zero()).unwrap(),
    )
    .expect("valid inputs");
    assert_eq!(keys.len(), 4, "a 4-frame contact phase emits 4 keys");
    // The frame-1 key sits at EXACTLY 1/24 s - not frame 1 masquerading
    // as 1 second (version 1 stamped Rational(1,1) here).
    assert_eq!(
        keys[1].time,
        Rational::new(1, 24).unwrap(),
        "key time must be the frame in exact rational SECONDS (1/24), got {:?}",
        keys[1].time
    );
    // Exactness: 2 frames at 24 fps is EXACTLY Rational(1,12).
    let two = Rational::new(2, 24).unwrap();
    assert!(
        keys.iter().any(|k| k.time == two),
        "key times must be exact rationals (2/24 = 1/12 present), got {:?}",
        keys.iter().map(|k| k.time).collect::<Vec<_>>()
    );
}

#[test]
fn repeated_phase_kinds_bind_profiles_positionally() {
    // Two Contact phases with DIFFERENT authored speeds: version 1's
    // find-by-kind made BOTH use the first entry (speed 1.0).
    let rate = FrameRate { num: 24, den: 1 };
    let phases = [
        phase(ActionPhaseLeg::Contact, 0, 2),
        phase(ActionPhaseLeg::Setup, 2, 4),
        phase(ActionPhaseLeg::Contact, 4, 6),
    ];
    let profile = [
        leg(ActionPhaseLeg::Contact, 1.0),
        leg(ActionPhaseLeg::Setup, 2.0),
        leg(ActionPhaseLeg::Contact, 3.0),
    ];
    let keys =
        integrate(&profile, &phases, rate, FramePos::new(0, Rational::zero()).unwrap())
            .expect("positional binding is valid");
    // Velocity at the START of each contact block reflects its OWN
    // entry: the second contact begins at speed 3, not 1.
    let late: Vec<f64> = keys
        .iter()
        .filter(|k| k.time.to_f64() >= 4.0 / 24.0 - 1e-9)
        .map(|k| k.velocity[0])
        .collect();
    assert!(
        late.iter().any(|v| (*v - 3.0).abs() < 1e-9),
        "the second Contact phase must run its OWN profile entry (speed 3.0); \
         version 1 reused the first Contact entry (speed 1.0) for both, got {:?}",
        late
    );
}

#[test]
fn profile_mismatch_and_dead_rates_are_typed_refusals() {
    let rate = FrameRate { num: 24, den: 1 };
    // Wrong profile length: version 1 silently integrated the missing
    // leg at speed 0.0.
    let r = integrate(
        &[leg(ActionPhaseLeg::Setup, 1.0)],
        &[phase(ActionPhaseLeg::Setup, 0, 2), phase(ActionPhaseLeg::Contact, 2, 4)],
        rate,
        FramePos::new(0, Rational::zero()).unwrap(),
    );
    assert!(r.is_err(), "profile/phase length mismatch must be a typed refusal");
    // Misordered kinds at the same position are also a refusal (the
    // leg field stays meaningful under positional binding).
    let r2 = integrate(
        &[leg(ActionPhaseLeg::Contact, 1.0)],
        &[phase(ActionPhaseLeg::Setup, 0, 2)],
        rate,
        FramePos::new(0, Rational::zero()).unwrap(),
    );
    assert!(r2.is_err(), "position/kind mismatch must be refused, not silently accepted");
    // Zero frame rate: version 1 returned an EMPTY Vec, hiding that
    // the document cannot be integrated at all.
    let dead = FrameRate { num: 0, den: 1 };
    let r3 = integrate(
        &[leg(ActionPhaseLeg::Setup, 1.0)],
        &[phase(ActionPhaseLeg::Setup, 0, 2)],
        dead,
        FramePos::new(0, Rational::zero()).unwrap(),
    );
    assert!(r3.is_err(), "a zero frame rate must be a typed refusal, not an empty bake");
}
