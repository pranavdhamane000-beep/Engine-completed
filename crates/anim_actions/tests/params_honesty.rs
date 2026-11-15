//! T2.a item 13 (ADR-0022): authored parameters and correction data must
//! either act or be disclosed — never silently no-op.

mod common;

use anim_actions::library::MechanicLibrary;
use anim_actions::overrides::generate;
use anim_actions::phases;
use anim_actions::resample::check_clip_frames;
use anim_actions::types::{
    ActionPhase, CorrectionKind, DiagnosticCode, DiagnosticSeverity, MechanicKind,
};
use anim_actions::{params, ActionError};
use common::params as empty_params;

#[test]
fn check_clip_frames_honours_the_available_count() {
    // The pre-fix code returned Ok for ANY Some(_): a clamp-mode answer
    // of 3 usable frames against 10 requested passed the check.
    let err = check_clip_frames("short_clip", Some(3), 10)
        .expect_err("3 usable frames cannot cover 10 requested");
    match err {
        ActionError::InsufficientClipFrames { clip, available, requested } => {
            assert_eq!(clip, "short_clip");
            assert_eq!(available, 3, "the REAL available count must be reported");
            assert_eq!(requested, 10);
        }
        other => panic!("expected InsufficientClipFrames, got {other:?}"),
    }
    assert!(check_clip_frames("ok_clip", Some(12), 10).is_ok());
    assert!(check_clip_frames("exact_clip", Some(10), 10).is_ok(), "boundary is inclusive");
    assert!(check_clip_frames("none_clip", None, 5).is_err());
}

#[test]
fn missing_correction_bone_is_reported_not_fabricated_at_origin() {
    let library = MechanicLibrary::builtin();
    let template =
        library.by_kind(MechanicKind::Walk).first().cloned().expect("walk template");
    let resolved = params::resolve(&template, &empty_params()).unwrap();
    let total = 32i64;
    let ph = phases::allocate(&template.phases, total).unwrap();
    // Only ONE of the two FootPlant bones has a position.
    let mut positions = std::collections::BTreeMap::new();
    positions.insert("foot_l".to_string(), [0.4, 0.0]);
    let plan = generate(&template, &resolved, &ph, &positions, 0.08);
    let missing: Vec<_> =
        plan.diagnostics.iter().filter(|d| d.code == DiagnosticCode::MissingBone).collect();
    assert!(
        !missing.is_empty(),
        "foot_r has no authored position: the plan must say MissingBone \
         instead of fabricating an override aimed at [0, 0]"
    );
    assert!(
        !plan.ik_overrides.iter().any(|o| o.bone == "foot_r"),
        "the missing bone must be skipped, not aimed at the world origin"
    );
    assert!(
        !plan.contact_locks.iter().any(|l| l.bone == "foot_r"),
        "no contact may be pinned at a fabricated origin position"
    );
}

/// SEMANTICS, PINNED: `IkOverride` is a whole-window record with a single
/// weight, so the documented envelope (weight_at) is not representable per
/// frame in the output type. The repair chose envelope-at-window-midpoint
/// (which is 1.0 for the triangular envelope) over the previous hardcoded
/// 1.0 — the VALUES coincide, but the emitted number is now DERIVED from
/// the documented rule instead of bypassing it. This test pins the
/// invariant so any future divergence fails loudly.
#[test]
fn override_weight_is_derived_from_the_documented_envelope() {
    let library = MechanicLibrary::builtin();
    let template =
        library.by_kind(MechanicKind::Walk).first().cloned().expect("walk template");
    let resolved = params::resolve(&template, &empty_params()).unwrap();
    let ph = phases::allocate(&template.phases, 32).unwrap();
    let mut positions = std::collections::BTreeMap::new();
    for bone in template.corrections.bones_for(CorrectionKind::FootPlant) {
        positions.insert(bone.clone(), [0.1, 0.2]);
    }
    for bone in template.corrections.bones_for(CorrectionKind::PelvisHeight) {
        positions.insert(bone.clone(), [0.1, 0.2]);
    }
    let plan = generate(&template, &resolved, &ph, &positions, 0.08);
    for o in &plan.ik_overrides {
        let span = o.valid_to.frame() - o.valid_from.frame();
        let mid = o.valid_from.frame() + span / 2;
        let phase = phase_covering(&ph, mid);
        let expected = anim_actions::overrides::weight_at(phase, mid);
        assert!(
            (o.weight - expected).abs() < 1e-9,
            "override on {} carries weight {} but the envelope at the window \
             midpoint is {} — the emitted value must be DERIVED from weight_at",
            o.bone,
            o.weight,
            expected
        );
    }
    // The FootPlant bake-time no-op must be DISCLOSED, not silent.
    let disclosed = plan.diagnostics.iter().any(|d| {
        d.code == DiagnosticCode::UnderAuthored && d.severity == DiagnosticSeverity::Info
    });
    assert!(
        disclosed
            || template.corrections.kinds.iter().all(|k| format!("{k:?}") != "FootPlant"),
        "FootPlant resolves against the current pose; that no-op must appear \
         as an Info diagnostic in the plan"
    );
}

fn phase_covering<'a>(ph: &'a [ActionPhase], frame: i64) -> &'a ActionPhase {
    ph.iter()
        .find(|p| p.start.frame() <= frame && frame <= p.end.frame())
        .expect("window midpoint lies inside a phase")
}
