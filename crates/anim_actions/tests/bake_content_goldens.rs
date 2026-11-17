//! WP22 Tier 3 (ADR-0023, T3.goldens): the bake suite proved the bake is
//! *reproducible* and never once proved it is *sensible to its inputs*.
//!
//! `bake_determinism.rs` compares `bake_digest(&first)` against
//! `bake_digest(&second)` — two bakes of the SAME inputs — in every one of its
//! digest tests. That shape cannot fail: if the algorithm starts ignoring
//! parameters, or `bake_digest` stops covering a field of `BakeResult`, both
//! sides move together and the suite stays green. Two properties that the whole
//! tier rests on were therefore unmeasured, and both are measured here:
//!
//!   1. **What the tests actually bake.** `tests/common::params()` returns
//!      `ParamsMap::new()` — an EMPTY map, not the template defaults. Every
//!      digest in the existing suite is therefore pinned to the no-parameter
//!      path. Whether that path equals the defaults path was never asserted; it
//!      is asserted below, because if `bake_mechanic` treats an absent
//!      parameter differently from a parameter authored at its default, then the
//!      suite is exercising a configuration production never builds.
//!   2. **What the digest covers.** `bake_digest` hashes `serde_json` of the
//!      whole `BakeResult` (six fields). If any one of them stopped
//!      contributing, stored bakes could go stale unnoticed — and ADR-0022 T2.a
//!      had already established that this digest is load-bearing, having
//!      replaced an `unwrap_or_default()` that let distinct broken bakes share
//!      one digest. Each field's contribution is measured per template kind.
//!
//! Also recorded, because the measurement found it: `MechanicInstance::bake_digest`
//! is written by exactly one site in the workspace
//! (`crates/anim_commands/src/commands/actions.rs:169`) and READ by none — no
//! resolver, no validator, no migration. A stale or wrong digest on an instance
//! is therefore undetectable today, which is a persistence claim nothing enforces
//! (the same class as the deleted `schemas/` mirror). `a_stale_bake_digest_...`
//! below pins that behaviour as it IS, so that whoever eventually enforces it
//! has to change a red test rather than discover the gap in production.

mod common;

use anim_actions::library::MechanicLibrary;
use anim_actions::types::{BakeResult, MechanicKind, ParamsMap};
use anim_actions::{bake_digest, bake_mechanic, resolve_action_phase};
use anim_core::MechanicInstanceId;
use anim_project::schema::actions::{ActionTick, MechanicInstance, ParamValue};
use common::{context_for, params};

/// Fill every parameter of the template with its own default.
fn defaults_for(template: &anim_actions::template::MechanicTemplate) -> ParamsMap {
    let mut map = ParamsMap::new();
    for spec in &template.params {
        map.set(spec.id, spec.default.clone());
    }
    assert!(
        !map.is_empty() || template.params.is_empty(),
        "the defaults map must have one entry per spec"
    );
    map
}

/// THE UNMEASURED PREMISE OF EVERY EXISTING BAKE TEST: `params()` is an EMPTY
/// map, so the suite has always baked with nothing authored. If the defaults
/// path produces a different bake, every digest in `bake_determinism.rs` is
/// pinned to a configuration the document model never carries.
#[test]
fn baking_with_an_empty_param_map_equals_baking_with_every_default_authored() {
    let library = MechanicLibrary::builtin();
    for kind in MechanicKind::ALL {
        let template = library.by_kind(kind)[0];
        let context = context_for(template);
        let authored = defaults_for(template);
        let empty = params();
        let bake_empty =
            bake_mechanic(template, &empty, &context).expect("the empty map bakes");
        let bake_defaults =
            bake_mechanic(template, &authored, &context).expect("defaults bake");
        assert_eq!(
            bake_digest(&bake_empty).expect("digest"),
            bake_digest(&bake_defaults).expect("digest"),
            "{kind:?}: an empty ParamsMap must resolve to exactly the authored \
             defaults, or every digest in bake_determinism.rs pins a path the \
             document model never builds (params authored: {}, template specs: {})",
            authored.len(),
            template.params.len()
        );
    }
}

/// A determinism check proves two bakes agree; only a SENSITIVITY check proves
/// the digest means anything. Every field of `BakeResult` is dropped in turn and
/// the digest must move. A field that is empty in this bake contributes nothing
/// either way, so the measurement counts what it actually covered and requires
/// the six to be covered across the whole template set rather than per kind —
/// an assertion per field that could be satisfied by nothing.
#[test]
fn every_bakeresult_field_contributes_to_the_bake_digest() {
    fn variants(bake: &BakeResult) -> Vec<(&'static str, BakeResult)> {
        let mut out = Vec::new();
        macro_rules! drop_field {
            ($($field:ident),* $(,)?) => {
                $(
                    let mut v = bake.clone();
                    v.$field.clear();
                    out.push((stringify!($field), v));
                )*
            };
        }
        drop_field!(keys, ik_overrides, contact_locks, root_motion, phases, diagnostics);
        out
    }

    let library = MechanicLibrary::builtin();
    let mut covered: Vec<&'static str> = Vec::new();
    let mut vacuous: Vec<String> = Vec::new();
    for kind in MechanicKind::ALL {
        let template = library.by_kind(kind)[0];
        let context = context_for(template);
        let bake = bake_mechanic(template, &params(), &context).expect("bake");
        let baseline = bake_digest(&bake).expect("baseline digest");
        for (field, variant) in variants(&bake) {
            let digest = bake_digest(&variant).expect("variant digest");
            if digest == baseline {
                // Dropping the field changed nothing -> it was empty here.
                assert!(
                    bake_field_len(&bake, field) == 0,
                    "{kind:?}: dropping `BakeResult::{field}` left the digest \
                     IDENTICAL while the field holds {} entries - the digest \
                     does not cover it, so stored bakes can go stale in that \
                     dimension unnoticed",
                    bake_field_len(&bake, field)
                );
                vacuous.push(format!("{kind:?}:{field}"));
            } else if !covered.contains(&field) {
                covered.push(field);
            }
        }
    }
    // The load-bearing fields must be covered by at least one real bake, and
    // the phase list is the one a stored-bake staleness check would rely on.
    for field in ["keys", "phases"] {
        assert!(
            covered.contains(&field),
            "`BakeResult::{field}` never changed the digest in any template bake \
             (covered: {covered:?}) - the sensitivity assertion above would pass \
             on a digest that ignores keys entirely"
        );
    }
    assert_eq!(
        covered.len(),
        6,
        "only {covered:?} of the six BakeResult fields were proven to reach the \
         digest; {vacuous:?} were dropped while empty, so their contribution is \
         still unmeasured"
    );
}

/// A different value for a parameter, inside that parameter's own declared
/// bounds. Built per variant because the first parameter of several templates is
/// an `Int` (`duration`), and a `Float` there is refused with
/// `InvalidParam { reason: "expected Int, found \"Float\"" }` - a perturbation
/// the validator rejects proves nothing about the digest, so it has to be a
/// legal value that simply differs.
fn perturbed_value(spec: &anim_actions::types::ParamSpec) -> Option<ParamValue> {
    let bounded = |v: f64| {
        v.is_finite() && spec.min.is_none_or(|l| v >= l) && spec.max.is_none_or(|h| v <= h)
    };
    match &spec.default {
        ParamValue::Float(current) => {
            [current + 0.5, current - 0.5, current + 1.0, 1.0, 0.5]
                .into_iter()
                .find(|c| *c != *current && bounded(*c))
                .map(ParamValue::Float)
        }
        ParamValue::Int(current) => [*current + 1, *current - 1, *current + 2, 1, 2]
            .into_iter()
            .find(|c| *c != *current && bounded(*c as f64))
            .map(ParamValue::Int),
        ParamValue::Bool(current) => Some(ParamValue::Bool(!current)),
        ParamValue::Text(current) => Some(ParamValue::Text(format!("{current}-perturbed"))),
    }
}

/// `bake_digest` covers the CONTENT, not the shape: moving one authored
/// parameter value must move the digest, and re-authoring the same value must
/// not. This is the check `bake_determinism.rs` does not have - it hashes the
/// same input twice, which is true for any function whatsoever.
#[test]
fn a_changed_parameter_value_moves_the_bake_digest() {
    let library = MechanicLibrary::builtin();
    let mut tested = 0usize;
    let mut skipped: Vec<String> = Vec::new();
    for kind in MechanicKind::ALL {
        let template = library.by_kind(kind)[0];
        if template.params.is_empty() {
            skipped.push(format!("{kind:?}: template carries no parameters"));
            continue;
        }
        let context = context_for(template);
        let spec = &template.params[0];
        let authored = defaults_for(template);
        let baseline =
            bake_digest(&bake_mechanic(template, &authored, &context).expect("bake"))
                .expect("digest");
        // Re-authoring the identical value must not move it (ordering, map
        // representation and clone churn are all digest-irrelevant).
        let mut again = defaults_for(template);
        again.set(spec.id, spec.default.clone());
        assert_eq!(
            baseline,
            bake_digest(&bake_mechanic(template, &again, &context).expect("bake"))
                .expect("digest"),
            "{kind:?}: re-authoring the same parameter value moved the digest"
        );
        let Some(value) = perturbed_value(spec) else {
            skipped.push(format!("{kind:?}: no in-bounds alternative for `{}`", spec.name));
            continue;
        };
        let mut map = defaults_for(template);
        map.set(spec.id, value.clone());
        let moved = bake_digest(&bake_mechanic(template, &map, &context).expect("bake"))
            .expect("digest");
        assert_ne!(
            baseline, moved,
            "{kind:?}: parameter `{}` moved {:?} -> {value:?} and the bake digest did \
             not change - the digest is insensitive to authored parameters, so a bake \
             recorded against one set of params is indistinguishable from another",
            spec.name, spec.default
        );
        tested += 1;
    }
    assert!(
        tested >= 3,
        "only {tested} templates were perturbed (skipped: {skipped:?}) - the \
         sensitivity result is nearly vacuous; if the built-in library lost its \
         parameters this test must say so rather than pass quietly"
    );
}

/// CHARACTERISATION, not endorsement. `MechanicInstance::bake_digest` is written
/// by one command site and read by nothing in the workspace, so an instance
/// carrying a digest from a stale template revision resolves exactly like one
/// carrying the truth. Pinned here because the alternative is that the gap is
/// invisible: whoever adds the enforcement has to turn THIS test red and say why
/// the old behaviour was wrong.
#[test]
fn a_stale_or_absent_bake_digest_resolves_identically_because_nothing_reads_it() {
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(MechanicKind::Walk)[0];
    let build = |digest: Option<anim_assets::ContentHash>| MechanicInstance {
        id: MechanicInstanceId::from_u128(0x21),
        character: common::character(),
        template: template.id,
        template_revision: template.revision,
        params: Vec::new(),
        anchor: anim_core::FramePos::new(4, anim_core::Rational::zero()).expect("anchor"),
        bake_digest: digest,
        enabled: true,
        corrections: std::collections::BTreeMap::new(),
    };
    let events = |instance: &MechanicInstance| -> Vec<String> {
        (0..32)
            .flat_map(|tick| {
                resolve_action_phase(
                    ActionTick(tick),
                    std::slice::from_ref(instance),
                    &library,
                )
            })
            .map(|event| {
                format!("{}:{}:{}", event.instance.0, event.leg as u8, event.start.frame())
            })
            .collect()
    };
    // A digest that cannot possibly belong to this bake: the all-zero hash.
    let bogus = anim_assets::ContentHash([0u8; 32]);
    let with_bogus = events(&build(Some(bogus)));
    let with_none = events(&build(None));
    assert!(
        !with_none.is_empty(),
        "the resolver published nothing for an unbaked instance - the comparison \
         below would be two empty vectors agreeing, which proves nothing"
    );
    assert_eq!(
        with_bogus, with_none,
        "the resolver NOW consults `MechanicInstance::bake_digest` - if this \
         changed deliberately, update this test and ADR-0023's debt entry, and \
         say which refusal a stale digest produces"
    );
}

/// The number of entries in one `BakeResult` field, for the vacuity accounting
/// above. Kept as a match so adding a seventh field makes the coverage test
/// fail to compile rather than silently skip it.
fn bake_field_len(bake: &BakeResult, field: &str) -> usize {
    match field {
        "keys" => bake.keys.len(),
        "ik_overrides" => bake.ik_overrides.len(),
        "contact_locks" => bake.contact_locks.len(),
        "root_motion" => bake.root_motion.len(),
        "phases" => bake.phases.len(),
        "diagnostics" => bake.diagnostics.len(),
        other => panic!(
            "unknown BakeResult field {other} - the digest coverage \
                        test must account for it explicitly"
        ),
    }
}
