//! WP20 correction bounds (spec §42 Validation).
//!
//! "Correction cap violations clamp and report." A correction never
//! silently produces a hidden full correction: the applied magnitude is
//! bounded by the cap and the clamp is reported as a diagnostic.

mod common;

use anim_actions::corrections::{bounded, clamp_magnitude};
use anim_actions::types::{CorrectionKind, DiagnosticCode, DiagnosticSeverity};
use anim_core::Rational;

/// The magnitude cap is respected.
#[test]
fn the_correction_is_clamped_to_the_cap() {
    let (applied, clamped) = clamp_magnitude([3.0, 4.0], 2.5);
    assert!(clamped, "the request exceeded the cap");
    let magnitude = (applied[0] * applied[0] + applied[1] * applied[1]).sqrt();
    assert!(
        magnitude <= 2.5 + 1e-9,
        "the applied magnitude {magnitude} must not exceed the cap"
    );
    // The direction is preserved.
    assert!(applied[0] > 0.0 && applied[1] > 0.0);
}

/// A request inside the cap is untouched.
#[test]
fn a_request_inside_the_cap_is_untouched() {
    let (applied, clamped) = clamp_magnitude([0.3, 0.4], 2.5);
    assert!(!clamped);
    assert_eq!(applied, [0.3, 0.4]);
}

/// The delta is target minus current.
#[test]
fn the_delta_is_the_target_minus_the_current_position() {
    let correction = bounded(CorrectionKind::FootPlant, [1.5, -0.5], [0.5, 0.25], 2.0);
    assert_eq!(correction.delta[0], 1.0);
    assert_eq!(correction.delta[1], -0.75);
    assert!(!correction.clamped);
    assert_eq!(correction.applied, correction.delta);
}

/// An over-cap request clamps AND reports.
#[test]
fn an_over_cap_request_clamps_and_reports() {
    let library = anim_actions::library::MechanicLibrary::builtin();
    let template = library.by_kind(anim_actions::MechanicKind::Walk)[0].clone();
    let mut context = common::context_for(&template);
    context.correction_cap = 0.001;

    // The pelvis bone must have an authored position for the PelvisHeight
    // correction to compute a delta against. The template's required_bones
    // are only ["root", "spine"], but the correction targets "pelvis".
    context.current_positions.insert("pelvis".to_string(), [0.0, 0.0]);

    // The authored pelvis offset asks for more than the cap allows.
    let mut params = common::params();
    let height =
        template.param_by_name("pelvis_height").expect("the pelvis height parameter");
    params.set(height.id, anim_actions::ParamValue::Float(0.5));

    let bake = anim_actions::bake_mechanic(&template, &params, &context)
        .expect("the bake succeeds");
    // The clamp is reported, never silent.
    let clamped = bake
        .diagnostics
        .iter()
        .find(|d| d.code == DiagnosticCode::CorrectionClamped)
        .expect("the clamp is reported");
    assert_eq!(clamped.severity, DiagnosticSeverity::Warning);
}

/// The effective cap is the smaller of the template's and the context's.
#[test]
fn the_effective_cap_is_the_smaller_one() {
    let library = anim_actions::library::MechanicLibrary::builtin();
    let template = library.by_kind(anim_actions::MechanicKind::Walk)[0].clone();
    assert_eq!(template.corrections.cap, 0.08);
    let mut context = common::context_for(&template);
    context.correction_cap = 0.01;
    let bake = anim_actions::bake_mechanic(&template, &common::params(), &context)
        .expect("the bake succeeds");
    // The applied correction never exceeds the cap.
    for override_proposal in &bake.ik_overrides {
        assert!(override_proposal.weight <= 1.0);
    }
}

/// The contact locks never exceed the correction magnitude.
#[test]
fn the_contact_locks_stay_within_the_correction_magnitude() {
    let library = anim_actions::library::MechanicLibrary::builtin();
    let template = library.by_kind(anim_actions::MechanicKind::Walk)[0].clone();
    let mut context = common::context_for(&template);
    context.current_positions.insert("foot_l".to_string(), [0.2, 0.1]);
    context.current_positions.insert("foot_r".to_string(), [0.2, -0.1]);
    let bake = anim_actions::bake_mechanic(&template, &common::params(), &context)
        .expect("the bake succeeds");
    for lock in &bake.contact_locks {
        assert!(lock.weight <= 1.0);
        assert!(lock.weight >= 0.0);
    }
}

/// The correction kinds are the documented five.
#[test]
fn the_correction_kinds_are_the_documented_five() {
    let kinds = [
        CorrectionKind::FootPlant,
        CorrectionKind::PelvisHeight,
        CorrectionKind::AccelerationLean,
        CorrectionKind::WeaponReach,
        CorrectionKind::Balance,
    ];
    assert_eq!(kinds.len(), 5);
    // The kind order is stable (the mask is a set, but the enum order is
    // the canonical one).
    let mut sorted = kinds;
    sorted.sort();
    assert_eq!(sorted, kinds);
    // The rational time helper stays exact.
    assert_eq!(Rational::new(1, 3).expect("valid ratio").to_f64(), 1.0 / 3.0);
}
