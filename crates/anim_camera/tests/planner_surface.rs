//! WP22 Tier 3 (ADR-0023): the planner's IMPLEMENTED surface had no test, and
//! its UNIMPLEMENTED surface had the only ones.
//!
//! The Tier-3 audit asked for "positive controls beside every typed refusal" in
//! this module, using `choreography.rs:58-90` as the example. Reading the source
//! shows the suggested fix is impossible as stated: `dry_run`, `run`,
//! `replan_all` and `replan_from` are `NOT IMPLEMENTED (ADR-0022)` and return
//! `Err(Unsupported)` unconditionally — there is no success path to exercise, and
//! creating one is the planner implementation itself, which is feature work this
//! verification-only pass excludes.
//!
//! But the same reading exposed the real inversion. `ActionAwareCameraPlanner`
//! also has two methods that ARE implemented — `set_override` and
//! `clear_override` — and they had **zero test references anywhere in the
//! workspace** (no test, no other crate, nothing). So the suite documented the
//! absence of a feature and left the presence of one unprotected: `clear_override`
//! deletes by a compound predicate (`shot_id == x && field == y`) and a bug there
//! — dropping the `field` term, or matching on `!=` — would silently destroy
//! authored override keyframes with nothing failing.
//!
//! This file does the two things that are actually available:
//!   1. positive, structural controls for the implemented methods (what is stored,
//!      what survives, what is removed — asserted on the map contents, never on
//!      `is_ok()`);
//!   2. a LEDGER of the unimplemented methods, which fails the moment one starts
//!      succeeding. That is the useful form of "positive control" here: today a
//!      half-built planner (say `run` implemented, `replan_from` forgotten) is
//!      invisible to every test in the repo.

use anim_camera::choreography::{
    ActionAwareCameraPlanner, ChoreographyConfig, OverrideField, OverrideKeyframe,
    OverrideKeyframeId, OverrideValue, ShotId,
};
use anim_camera::{CameraError, CameraId};
use anim_core::{FramePos, Rational};
use glam::DVec3;

fn planner() -> ActionAwareCameraPlanner {
    ActionAwareCameraPlanner::new(CameraId::from_u64(1), ChoreographyConfig::default())
}

fn frame(n: i64) -> FramePos {
    FramePos::new(n, Rational::zero()).expect("integral frame position")
}

fn keyframe(id: u64, shot: u64, field: OverrideField, x: f64) -> OverrideKeyframe {
    OverrideKeyframe {
        id: OverrideKeyframeId::from_u64(id),
        shot_id: ShotId::from_u64(shot),
        field,
        value: OverrideValue::Position(DVec3::new(x, 0.0, 0.0)),
        frame_range: (frame(0), frame(12)),
    }
}

/// `set_override` must not merely return Ok — the keyframe has to be stored
/// exactly as given. This is the assertion `assert!(result.is_ok())` cannot make.
#[test]
fn set_override_stores_the_keyframe_structurally() {
    let mut p = planner();
    assert!(
        p.overrides.is_empty(),
        "a fresh planner must hold no overrides, got {:?}",
        p.overrides.keys().collect::<Vec<_>>()
    );

    let kf = keyframe(7, 3, OverrideField::Position, 4.5);
    p.set_override(kf.clone()).expect("set_override on a valid keyframe must succeed");

    assert_eq!(p.overrides.len(), 1, "exactly one keyframe must be stored");
    let stored = p
        .overrides
        .get(&OverrideKeyframeId::from_u64(7))
        .expect("the stored keyframe must be addressable by its own id");
    assert_eq!(stored, &kf, "the stored keyframe must equal what was passed");
    // Named checks, so a structurally-equal-looking drift still localises:
    assert_eq!(stored.shot_id, ShotId::from_u64(3));
    assert_eq!(stored.field, OverrideField::Position);
    assert_eq!(stored.value, OverrideValue::Position(DVec3::new(4.5, 0.0, 0.0)));
    assert_eq!(stored.frame_range, (frame(0), frame(12)));
}

/// Same id twice is a REPLACE, not a duplicate — otherwise the shot's override
/// set grows without bound across a session and the last write is not the one
/// that wins.
#[test]
fn set_override_replaces_by_id_rather_than_appending() {
    let mut p = planner();
    p.set_override(keyframe(1, 10, OverrideField::Fov, 1.0)).expect("first insert");
    p.set_override(keyframe(1, 10, OverrideField::Fov, 2.0))
        .expect("second insert with the same id");

    assert_eq!(p.overrides.len(), 1, "re-inserting an id must replace, not grow the map");
    let stored_value = &p.overrides[&OverrideKeyframeId::from_u64(1)].value;
    match stored_value {
        OverrideValue::Position(v) => assert_eq!(v.x, 2.0, "the later write must win"),
        other => panic!("stored value was replaced by a different variant: {other:?}"),
    }
}

/// The dangerous one. `clear_override` retains everything NOT matching
/// (shot_id, field) — so the compound predicate has to stay compound. Losing the
/// `field` term would clear a whole shot when the caller asked for one channel;
/// losing `shot_id` would clear that channel on every shot.
#[test]
fn clear_override_removes_exactly_one_shot_and_one_field() {
    let mut p = planner();
    // shot 1: Position + Fov ; shot 2: Position + Fov ; plus an unrelated id
    p.set_override(keyframe(11, 1, OverrideField::Position, 1.0)).unwrap();
    p.set_override(keyframe(12, 1, OverrideField::Fov, 2.0)).unwrap();
    p.set_override(keyframe(21, 2, OverrideField::Position, 3.0)).unwrap();
    p.set_override(keyframe(22, 2, OverrideField::Fov, 4.0)).unwrap();
    assert_eq!(p.overrides.len(), 4);

    p.clear_override(ShotId::from_u64(1), OverrideField::Fov);

    let left: Vec<(u64, u64)> =
        p.overrides.values().map(|k| (k.id.0, k.shot_id.0)).collect();
    assert_eq!(p.overrides.len(), 3, "exactly one keyframe must be removed, left {left:?}");
    assert!(
        !p.overrides.contains_key(&OverrideKeyframeId::from_u64(12)),
        "the targeted (shot 1, Fov) keyframe must be gone"
    );
    // The three survivors, each ruling out one way the predicate can go wrong:
    assert!(
        p.overrides.contains_key(&OverrideKeyframeId::from_u64(11)),
        "same shot, DIFFERENT field must survive - losing the `field` term clears the shot"
    );
    assert!(
        p.overrides.contains_key(&OverrideKeyframeId::from_u64(22)),
        "same field, DIFFERENT shot must survive - losing the `shot_id` term clears the channel everywhere"
    );
    assert!(p.overrides.contains_key(&OverrideKeyframeId::from_u64(21)));
}

/// Over-deletion is the expensive failure mode for an editor API, so pin the
/// no-op case explicitly.
#[test]
fn clear_override_touches_nothing_for_an_unmatched_key() {
    let mut p = planner();
    p.set_override(keyframe(31, 5, OverrideField::CutTiming, 9.0)).unwrap();
    let before = p.overrides.clone();

    p.clear_override(ShotId::from_u64(6), OverrideField::CutTiming);
    assert_eq!(p.overrides, before, "an unmatched shot must leave the map untouched");

    p.clear_override(ShotId::from_u64(5), OverrideField::OrthoSize);
    assert_eq!(
        p.overrides, before,
        "an unmatched field on a matching shot must leave the map untouched"
    );

    p.clear_override(ShotId::from_u64(5), OverrideField::CutTiming);
    assert!(p.overrides.is_empty(), "the matching pair must now clear it");
}

// ————————————————— the unimplemented-surface ledger —————————————————

/// Does `hay` mention `needle` as a WHOLE word?
///
/// This is not pedantry — the naive `hay.contains(needle)` version of this check
/// FAILED its own control: `"dry_run requires scene queries".contains("run")` is
/// true, so `dry_run`'s refusal would satisfy `run`'s ledger entry and one
/// hardcoded message would whitewash the whole surface. Underscore counts as an
/// identifier character, which is what makes `dry_run` a single word. Same class
/// as the `SET_VERSION` / `VISEME_SET_VERSION` substring trap in
/// `anim_core/tests/version_discipline.rs`.
fn mentions_word(hay: &str, needle: &str) -> bool {
    let id_char = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0usize;
    while let Some(rel) = hay[from..].find(needle) {
        let start = from + rel;
        let end = start + needle.len();
        let before_ok =
            start == 0 || !id_char(hay[..start].chars().next_back().expect("nonempty"));
        let after_ok =
            end >= hay.len() || !id_char(hay[end..].chars().next().expect("nonempty"));
        if before_ok && after_ok {
            return true;
        }
        from = end;
    }
    false
}

/// Which planner methods currently refuse, and whether the refusal names the
/// method that produced it.
fn refusal_names(method: &str, err: &CameraError) -> bool {
    match err {
        CameraError::Unsupported(msg) => mentions_word(msg, method),
        _ => false,
    }
}

/// THE LEDGER: these four are unimplemented, and this test is what makes a
/// partial implementation visible. If one starts returning Ok, the set below no
/// longer matches and this fails with instructions — that is deliberate. The
/// planner's real behaviour is a documented absence in ADR-0022's debt list, and
/// the debt cannot be closed silently by a commit that "only" wired one method.
#[test]
fn the_unimplemented_planner_surface_is_exactly_four_named_methods() {
    let mut p = planner();
    let doc = {
        use anim_core::{FrameRate, SceneId};
        use anim_project::{ProjectDocument, SceneData};
        let mut d = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
        let sid = SceneId::from_u128(0xC0DE);
        d.scenes.insert(sid, SceneData::new("planner_surface"));
        d
    };
    let snapshot = anim_scene::SceneEvaluator::evaluate(
        &doc,
        {
            use anim_core::SceneId;
            SceneId::from_u128(0xC0DE)
        },
        frame(0),
    )
    .expect("evaluate fixture scene");
    let mut context = anim_sim::state::SimulationContext::build(
        doc.clone(),
        anim_core::SceneId::from_u128(0xC0DE),
        0,
        4,
    )
    .expect("build sim context");
    let schedule = context.schedule.clone();
    let sim = anim_sim::state::initial_state(&snapshot, &schedule, &mut context)
        .expect("initial sim state");
    let events: Vec<anim_camera::SceneEvent> = Vec::new();
    let mut processor = anim_commands::CommandProcessor::new(doc);

    // Every one of these must be a refusal that NAMES itself.
    let dry = p.dry_run(frame(0), &snapshot, &sim, &events);
    let run = p.run(frame(0), &snapshot, &sim, &events, &mut processor);
    let replan_all = p.replan_all(&snapshot, &sim, &events, &mut processor);
    let token = anim_camera::choreography::ReplanToken {
        id: Default::default(),
        affected_start: frame(0),
        affected_end: frame(0),
        reason: "probe".into(),
    };
    let replan_from = p.replan_from(token, &snapshot, &sim, &events, &mut processor);

    let mut refusing: Vec<&str> = Vec::new();
    for (name, outcome) in [
        ("dry_run", dry.as_ref().err()),
        ("run", run.as_ref().err()),
        ("replan_all", replan_all.as_ref().err()),
        ("replan_from", replan_from.as_ref().err()),
    ] {
        match outcome {
            // A payload that does not name its own method is treated as NOT
            // accounted for, so a copy-pasted message cannot hide a fifth hole.
            Some(err) if refusal_names(name, err) => refusing.push(name),
            Some(other) => panic!(
                "`{name}` returned {other:?} — an Unsupported refusal must name \
                 `{name}`, otherwise the ledger cannot tell which method refused"
            ),
            None => panic!(
                "`{name}` no longer refuses. THE LEDGER MUST BE UPDATED, not \
                 deleted: implementing a planner method is the closure of an \
                 ADR-0022 debt item and needs the real behavioural tests for it. \
                 Remove `{name}` from this list only in the commit that \
                 implements it."
            ),
        }
    }
    assert_eq!(
        refusing,
        vec!["dry_run", "run", "replan_all", "replan_from"],
        "the recorded unimplemented set does not match what refused"
    );
}

/// Control for the ledger: the payload check must DISCRIMINATE. Without this,
/// `refusal_names` could be `|_| true` and the test above would still pass.
#[test]
fn control_the_ledger_checks_the_payload_not_just_the_variant() {
    let right = CameraError::Unsupported("run requires the planner implementation".into());
    assert!(refusal_names("run", &right), "a matching payload must be accepted");

    // Copy-pasted message: right variant, wrong method named.
    let stale = CameraError::Unsupported("dry_run requires scene queries".into());
    assert!(
        !refusal_names("run", &stale),
        "a refusal whose payload names a DIFFERENT method must not be counted as \
         that method's ledger entry - otherwise one hardcoded message whitewashes \
         the whole surface"
    );

    // Not a refusal at all.
    let other = CameraError::ShotConflict("nope".into());
    assert!(!refusal_names("run", &other));

    // Empty payload must not satisfy the check either.
    assert!(!refusal_names("run", &CameraError::Unsupported(String::new())));

    // The whole-word rule, exercised directly, including the adjacency cases a
    // substring check gets wrong in both directions.
    assert!(mentions_word("dry_run requires scene queries", "dry_run"));
    assert!(
        !mentions_word("dry_run requires scene queries", "run"),
        "`run` inside `dry_run` is not a word match"
    );
    assert!(mentions_word("see run and dry_run together", "run"));
    assert!(
        !mentions_word("replan_from requires the incremental planner", "from"),
        "a fragment of a compound identifier must not match either"
    );
}
