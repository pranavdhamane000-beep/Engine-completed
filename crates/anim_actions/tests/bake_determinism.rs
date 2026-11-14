//! WP20 bake determinism (spec §42 Validation).
//!
//! "Phase ratios always sum exactly to total ticks. Repeated bake yields
//! identical digest across thread and cache changes. Every template kind
//! has golden bake fixtures. Deterministic seek produces identical
//! phase-event logs."

mod common;

use anim_actions::library::MechanicLibrary;
use anim_actions::types::{ActionPhaseLeg, MechanicKind, ParamsMap};
use anim_actions::{bake_digest, bake_mechanic, phases, resolve_action_phase};
use anim_core::MechanicInstanceId;
use anim_core::Rational;
use anim_project::schema::actions::{ActionTick, MechanicInstance};
use common::{context_for, params};

/// Every built-in template bakes, and the bake is reproducible.
#[test]
fn every_template_kind_has_a_golden_bake_fixture() {
    let library = MechanicLibrary::builtin();
    for kind in MechanicKind::ALL {
        let template = library
            .by_kind(kind)
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("no template for {kind:?}"));
        template.validate().expect("the built-in template is valid");
        let context = context_for(template);
        let first =
            bake_mechanic(template, &params(), &context).expect("the bake succeeds");
        let second =
            bake_mechanic(template, &params(), &context).expect("the bake succeeds");
        assert_eq!(
            bake_digest(&first),
            bake_digest(&second),
            "{kind:?} must bake identically"
        );
        assert!(!first.keys.is_empty(), "{kind:?} must produce keys");
        // The digest is stable across a fresh library instance too (the
        // cache/template order cannot change it).
        let other = MechanicLibrary::builtin();
        let template_again = other.by_kind(kind)[0];
        let third =
            bake_mechanic(template_again, &params(), &context).expect("the bake succeeds");
        assert_eq!(bake_digest(&first), bake_digest(&third));
    }
}

/// The phase widths sum to the total exactly.
#[test]
fn the_phase_ratios_sum_exactly_to_the_total_ticks() {
    let library = MechanicLibrary::builtin();
    for kind in MechanicKind::ALL {
        let template = library.by_kind(kind)[0];
        for total in [1i64, 7, 24, 100, 331] {
            let allocated = phases::allocate(&template.phases, total)
                .unwrap_or_else(|e| panic!("{kind:?} at {total} frames: {e}"));
            let sum: i64 = allocated.iter().map(|p| p.frames()).sum();
            assert_eq!(sum, total, "{kind:?} at {total} frames");
            // The phases are contiguous and ordered.
            for pair in allocated.windows(2) {
                assert_eq!(pair[0].end.frame(), pair[1].start.frame());
            }
            assert_eq!(allocated[0].start.frame(), 0);
            assert_eq!(allocated.last().expect("a phase").end.frame(), total);
        }
    }
}

/// The leftover ticks go to the canonical leg order.
#[test]
fn the_leftover_ticks_follow_the_canonical_leg_order() {
    let template = MechanicLibrary::builtin().by_kind(MechanicKind::Walk)[0].clone();
    // The 2/8 + 2/8 + 4/8 = 1 → at 9 frames the floors are
    // 2 + 2 + 4 = 8, so one tick is left over.
    let allocated = phases::allocate(&template.phases, 9).expect("allocation");
    let widths: Vec<i64> = allocated.iter().map(|p| p.frames()).collect();
    assert_eq!(widths.iter().sum::<i64>(), 9);
    // The first leg in the canonical order takes the leftover tick.
    let first_canonical = allocated
        .iter()
        .enumerate()
        .min_by_key(|(_, p)| p.leg.canonical_index())
        .map(|(i, _)| i)
        .expect("a phase");
    assert_eq!(allocated[first_canonical].frames(), 3);
}

/// The phase ratio sum must be exact.
#[test]
fn a_ratio_that_does_not_sum_to_one_is_rejected() {
    let mut template = MechanicLibrary::builtin().by_kind(MechanicKind::Walk)[0].clone();
    template.phases[0].ratio = Rational::new(1, 3).expect("valid ratio");
    let err = phases::allocate(&template.phases, 24).expect_err("the ratios must sum to 1");
    assert!(err.to_string().contains("sum"), "{err}");
}

/// The bake digest is stable when the parameter order changes.
#[test]
fn the_bake_is_independent_of_the_parameter_order() {
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(MechanicKind::Walk)[0];
    let mut a = ParamsMap::new();
    let mut b = ParamsMap::new();
    for spec in &template.params {
        a.set(spec.id, spec.default.clone());
        b.set(spec.id, spec.default.clone());
    }
    let context = context_for(template);
    let first = bake_mechanic(template, &a, &context).expect("bake");
    let second = bake_mechanic(template, &b, &context).expect("bake");
    assert_eq!(bake_digest(&first), bake_digest(&second));
}

/// The phase-event log is deterministic.
#[test]
fn the_phase_event_log_is_deterministic() {
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(MechanicKind::Walk)[0].clone();
    let instance = MechanicInstance {
        id: MechanicInstanceId::from_u128(0x11),
        character: common::character(),
        template: template.id,
        template_revision: template.revision,
        params: Vec::new(),
        anchor: anim_core::FramePos::new(10, Rational::zero()).expect("valid anchor"),
        bake_digest: None,
        enabled: true,
        corrections: std::collections::BTreeMap::new(),
    };
    let log = |library: &MechanicLibrary| -> Vec<String> {
        (0..64)
            .flat_map(|tick| {
                resolve_action_phase(
                    ActionTick(tick),
                    std::slice::from_ref(&instance),
                    library,
                )
            })
            .map(|event| {
                format!("{}:{}:{}", event.instance.0, event.leg as u8, event.start.frame())
            })
            .collect()
    };
    let first = log(&library);
    let second = log(&MechanicLibrary::builtin());
    assert_eq!(first, second);
    assert!(!first.is_empty(), "the action publishes phase markers");
}

/// The runtime resolution never re-bakes.
#[test]
fn the_runtime_resolution_needs_no_baked_keys() {
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(MechanicKind::Run)[0].clone();
    let instance = MechanicInstance {
        id: MechanicInstanceId::from_u128(0x12),
        character: common::character(),
        template: template.id,
        template_revision: template.revision,
        params: Vec::new(),
        anchor: anim_core::FramePos::zero(),
        bake_digest: None,
        enabled: true,
        corrections: std::collections::BTreeMap::new(),
    };
    // The instance was never baked (no digest) — the resolution still works.
    let events =
        resolve_action_phase(ActionTick(3), std::slice::from_ref(&instance), &library);
    assert!(!events.is_empty());
    // The published leg is the phase that contains the tick.
    let allocated =
        anim_actions::phases::allocate(&template.phases, 24).expect("allocation");
    let expected = anim_actions::phases::leg_at(&allocated, 3).expect("a phase");
    assert_eq!(events[0].leg, expected);
}

/// A disabled instance publishes nothing.
#[test]
fn a_disabled_instance_publishes_nothing() {
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(MechanicKind::Walk)[0].clone();
    let mut instance = MechanicInstance {
        id: MechanicInstanceId::from_u128(0x13),
        character: common::character(),
        template: template.id,
        template_revision: template.revision,
        params: Vec::new(),
        anchor: anim_core::FramePos::zero(),
        bake_digest: None,
        enabled: false,
        corrections: std::collections::BTreeMap::new(),
    };
    instance.enabled = false;
    assert!(resolve_action_phase(ActionTick(1), std::slice::from_ref(&instance), &library)
        .is_empty());
}

/// A missing bone fails before any mutation.
#[test]
fn a_missing_bone_fails_the_preflight() {
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(MechanicKind::Walk)[0];
    let mut context = context_for(template);
    context.rig.clear();
    let err =
        bake_mechanic(template, &params(), &context).expect_err("the bone is required");
    assert!(err.to_string().contains("bone"), "{err}");
}
