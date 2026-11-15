//! T2.a (ADR-0022): bakes anchored away from frame 0 must place their
//! keys at anchor + [0, duration) exactly — never frame-shifted, never
//! with a frozen head or truncated tail.

mod common;

use anim_actions::library::MechanicLibrary;
use anim_actions::types::MechanicKind;
use anim_actions::{bake_digest, bake_mechanic};
use anim_core::{FramePos, Rational};
use common::{context_for, params};

fn bake_at(anchor_frame: i64) -> anim_actions::types::BakeResult {
    let library = MechanicLibrary::builtin();
    let template =
        library.by_kind(MechanicKind::Walk).first().cloned().expect("walk template");
    let mut context = context_for(template);
    context.anchor = FramePos::new(anchor_frame, Rational::zero()).unwrap();
    bake_mechanic(template, &params(), &context).expect("bake succeeds")
}

fn first_channel_times(bake: &anim_actions::types::BakeResult) -> Vec<Rational> {
    let prop = &bake.keys[0].property;
    bake.keys.iter().filter(|k| &k.property == prop).map(|k| k.time).collect()
}

#[test]
fn anchored_bake_is_the_frame_zero_bake_translated_exactly_once() {
    let at0 = bake_at(0);
    let at60 = bake_at(60);
    let shift = Rational::new(60, 1).unwrap();

    let t0 = first_channel_times(&at0);
    let t60 = first_channel_times(&at60);
    assert!(!t0.is_empty(), "fixture produces keys");
    assert_eq!(
        t0.len(),
        t60.len(),
        "the anchor must not change the KEY COUNT — a count change means \
         the bake frame-shifted into a frozen head or truncated tail"
    );
    assert_eq!(t0[0], Rational::zero(), "unanchored bake starts at t = 0");
    assert_eq!(t60[0], shift, "anchor-60 bake starts at t = 60 s");
    for (a, b) in t0.iter().zip(t60.iter()) {
        let expected = a.checked_add(shift).unwrap();
        assert_eq!(b, &expected, "every key lands at anchor + relative time exactly once");
    }

    // Distinct times stay distinct: a frozen head would duplicate t = 60.
    let mut uniq = t60.clone();
    uniq.dedup();
    assert_eq!(uniq.len(), t60.len(), "no duplicated (frozen) key times");
}

#[test]
fn digest_serialization_failure_is_an_error_not_empty_bytes() {
    // bake_digest previously did to_vec(..).unwrap_or_default(): a
    // serialization failure hashed EMPTY bytes, so distinct broken bakes
    // shared the all-zero-input digest. The repaired signature is fallible.
    let at0 = bake_at(0);
    let at60 = bake_at(60);
    let d0 = bake_digest(&at0).expect("canonical bake serializes");
    let d60 = bake_digest(&at60).expect("canonical bake serializes");

    assert_ne!(d0, d60, "different bakes must differ in digest");
    assert_ne!(d0.0, [0u8; 32], "a real digest can never equal the empty-bytes artifact");
}
