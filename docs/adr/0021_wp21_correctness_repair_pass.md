# ADR-021: WP21 Correctness Repair Pass — Timing Tools Measurement Integrity

**Date**: 2026-11-15
**Status**: Accepted
**Supersedes**: — (amends ADR-0020 decisions D11, D13, D17 wording; adds bounds D22–D25)
**Related**: ADR-0007 (command contract), ADR-0020 (WP21 delivery), D-12 (disk), D-13 (measure-don't-judge)

---

## Context

ADR-0020 shipped WP21 with the workspace gate green — 1098 tests proving
*reproducibility*. A defect audit then established that a green suite says
nothing about *correctness*: several WP21 code paths computed wrong answers
deterministically, and their tests were shaped so the wrongness could not
show. This pass repairs the confirmed WP21 defects. Engine-semantics defects
outside WP21 (sim event tick formula, pose rotation extraction, todo!()
exports) are Tier 2 and are NOT here.

Discipline applied to every fix: a test that fails against the committed
baseline (`e79b402`) before the change and passes after; the negative control
is re-run after going green by disabling the fix; no assertion was ever
adjusted to accommodate a defect.

## Repairs

### R1 — MoveKeys carry-pairing (commit 37099c6)

`move_keys` extracted carried keys in `pairs` order but re-searched them by
`find(|k| k.time == *from)` while earlier iterations were rewriting times.
For a contiguous chain ((1→2),(2→3),(3→4)) every payload walked one key too
far — value A landed on 3 s, B on 2 s — silently, because the resulting TIME
SET was legitimate. `ScaleKeys`/`NudgeKeys` inherit via delegation.
Fix: pair by index (extraction order == pairs order). The old tests missed it
twice over: fixture times (0, 601/576, 2) never have a `to` equal to another
`from`, and they asserted time sets, not value↔time pairing. New test uses
adjacent whole-second times and asserts the VALUE AT EACH RESULTING TIME,
plus undo exactness and redo pairing.

### R2 — PlaceKey undo byte-exactness (commit 3bb0f1a)

Undoing the first key ever placed on a property left an empty `PropertyTrack`
inserted where no map entry existed — a different document digest (absent key
≠ empty vec). Fix: `set_track` purges the artifact state (keys empty AND
default none) by removing the map entry; an authored empty-with-default track
is untouched (the materialized track carries its default through delete
paths, verified by a sibling test). A heavier `RestoreTrack` command variant
was implemented, measured (both defect shapes fully covered without it), and
REVERTED — the minimal fix ships, no new command surface.

### R3 — Bounded view windows (commit a49477e)

`ViewConfig::validate` rejected `end < start` but had no span cap; a
0..1_000_000 window made the dope sheet grind per-frame
`resolve_action_phase` (O(W·I²)). The same uncapped loop shape existed in
`XSheetView::from_model`, `measure_phases`, `staged_path`, `sample_row`,
`to_cadence`/`back_to_ones` (the last O(W²) via `changes.contains()`).
Fix: one `validate_window(start, end, what)` gate,
`MAX_WINDOW_FRAMES = 250_000` inclusive ≈ 2.9 h at 24 fps — beyond any real
shot, small enough that the quadratic paths stay interactive.
`XSheetView::from_model` also gained the honest-contract fix: it validates
the config window itself instead of trusting the caller (the sub-item of the
same list shipped here rather than in R8).

### R4 — Exposure map key/group consistency (commit cddf9cc)

`TimingData::validate` iterated `exposures.values()` only, so
`{node A → map{group: B}}` passed schema validation while `reexpose_range`
refuses the identical payload — a hand-edited document could persist a
schedule no tool can address. Validation now asserts `map.group == key`,
mirroring the existing marker/ghost key checks. Tests added in a new
`anim_project/tests/timing_schema.rs` (negative + positive).

### R5 — Onion depth bounded at persistence (commit 88e4d23)

`TimingPreferences::validate` checked `xsheet_step` but not
`onion_before/onion_after`: `SetTimingPreferences` could persist 200, after
which `onion_skin`'s documented 16-frame bound fails on stored data forever.
`TimingPreferences` gained `MAX_ONION_DEPTH: u8 = 16` with validation; the
editor's magic 16 became `anim_editor::timing::MAX_ONION_DEPTH`; a
cross-check test ties the two authorities (the schema crate cannot depend on
the editor — dependency direction — so agreement is tested, not imported).

### R6 — Clipboard intake canonicalizes before validating (commit 91e8765)

`parse_external` ran the order-strict `validate()` on arrival order, while
`digest()` sorts internally: intake rejected a legitimate out-of-order
payload that hashing considered identical data. Fix: `canonicalize()` after
the serde parse, before validate. Field/version gates stay strict — only
ORDER is forgiven. Test reverses the entries array of a serialized canonical
payload and asserts parse-equality to the canonical payload, digest
equality, and continued refusal when an unknown field is also present.

### R7 — TimingReport digest framing (commit 515e2f6)

The digest concatenated variable-length fields with no length framing:
("ab","c") and ("a","bc") hashed identically, silently defeating any
batch-cache comparator built on it; `Diagnostic.at` was omitted, so the same
warning at different frames collided. Every string field is now u64-LE
length-framed and `at` is hashed (i64::MIN = None). Stability (identical
reports agree) is asserted alongside collision.

### R8 — Honesty defects (commits de7ef95, 223c28f)

- `spacing.rs`: a floor that does not fit i64 is reported as
  `DistanceOverflow` and the gap skipped — `unwrap_or(0)` used to publish
  `whole_frames = 0` and fabricate a `CoincidentFrames` reading. True
  sub-frame gaps keep the legitimate zero. `try_measure_spacing` no longer
  passes a DIAGNOSTIC COUNT into `InsufficientSamples` as "samples
  available"; it returns a Validation error naming the overflow. Fixture
  lesson recorded: `Rational::new` reduces by GCD, and i64-scale numerator
  differences reach only ~3.6e10 frames after division — two false fixtures
  were caught by running the test, not by reading it.
- `capture_ghost` refuses a missing scene with `MissingScene` instead of
  returning Ok with an EMPTY capture a `SetGhost` would persist as a
  fabricated pose (siblings already errored).
- `CAMERA_PROPERTY_NAMES` is now built from the `anim_scene::hierarchy`
  constants themselves (single source of truth). It had drifted: omitted
  `scale_x/scale_y/z` (silently classified camera-node scale/depth tracks as
  plain Property). `opacity`/`visible` remain EXCLUDED by decision — render
  channels every node carries, not camera-ness data.
- `TimingError::NonfiniteSample` and `PasteCollision` REMOVED: never
  constructed anywhere. Nonfinite handling is the gap diagnostic; paste
  collisions are refused at the command layer with `CommandError::Validation`.
  Unconstructible variants advertised handling no caller produced.
- Two stale comments corrected to actual behavior: `x_sheet.rs` claimed
  `KeySlot`'s Ord was id-major (it is time-major by declaration order — the
  explicit max-by-time pick now says so); `model.rs::resolve_selection`
  claimed canonical MODEL order (it sorts by (row id, BLAKE3 key id) handle
  order — not chronological; the doc now says exactly that).

## New persistent invariants

1. **Artifact tracks never persist**: a defaultless, key-less `PropertyTrack`
   map entry is an execution artifact of the read-materialize-write path;
   `set_track` removes the entry instead of writing it.
2. **Windowed timing views share one bound**: every per-frame loop admits
   only windows ≤ 250 000 frames, enforced before any frame resolves, via
   `validate_window` — views validate themselves, callers are not trusted.
3. **Schema and command layers refuse the same documents**: anything
   `ReexposeRange` refuses at payload level (key/group mismatch) is also
   schema-invalid.
4. **Persisted preferences must stay inside the view bounds that read them**
   (onion depth ≤ 16 at BOTH authorities, test-tied).
5. **External clipboard intake canonicalizes; strictness applies to fields
   and version, never to arrival order.**
6. **Report digests length-frame every variable-length field**; a digest
   that two different reports can share is treated as a defect, not a
   curiosity.

## Accepted scope limits and decisions NOT taken

- `to_cadence` still reports `from: Cadence::Ones` unconditionally (audit
  item 8g). The conversion math only ever treated the source as ones; the
  honest generalization is a signature change (`from` derived from the row's
  installed schedule) rippling through callers and tests. Named debt, not
  silent debt.
- `NonfiniteSample`/`PasteCollision` were deleted rather than wired into new
  pre-check helpers: wiring would ADD public API to retire a comment, and the
  real refusal paths are already typed at their layers.
- The `RestoreTrack` command variant was implemented, measured, and reverted
  (see R2) — byte-exactness needed the purge only.
- Face-row editing, per-cel silhouette extents and screen-space arc
  projection stay deferred per ADR-0020 (D14/D17/D16).

## Validation

| Test (added/extended) | Proves | Red on baseline? |
|---|---|---|
| `moving_keys_along_a_contiguous_chain_carries_each_payload_with_its_own_key` | value↔time pairing, undo, redo | yes (Float(20.0) at 3 s) |
| `undoing_the_first_key_on_a_fresh_property_leaves_no_track_behind` | absent ≠ empty-track byte-exactness | yes |
| `undoing_the_first_key_on_an_authored_default_track_restores_the_default` | purge boundary spares authored data | (guard) |
| `pathological_windows_are_refused_not_hung` | refusal, boundary legality, X-sheet self-validation | yes (cap disabled → accepts 1M) |
| `timing_schema.rs` ×2 | exposure key/group parity | yes (invalid doc validated clean) |
| `preferences_round_trip_through_undo` extended | onion caps + cross-authority agreement | yes (200 persisted) |
| `out_of_order_external_payload_is_canonicalized_not_rejected` | intake↔digest agreement | yes (rejected on order) |
| `report_digest_frames_strings_and_includes_diagnostic_positions` | collision + `at` inclusion + stability | yes (collided) |
| `spacing_overflow_is_reported_as_overflow_never_as_zero_or_sample_count` | overflow honesty | yes (published 0-frame gap) |
| `ghost_capture_of_a_missing_scene_errors_instead_of_capturing_nothing` | no fabricated empty capture | yes (Ok(empty)) |
| `camera_property_names_are_the_scene_hierarchy_constants` | single source + role | yes (drift) |

Workspace gate (2026-11-15): fmt=0 · clippy --workspace --all-targets = 0
errors (pre-existing warnings outside WP21 remain scheduled for Tier 2/3) ·
`cargo test --workspace --locked` = 0 failures, **1109 tests passing**
(+11 over the WP21 baseline) · `wp00_gpu` pre-gate = DiscreteGpu,
selected_rank = 0. Environment: build cache migrated to
`D:\spare\anim_engine_target` (C: reached 100% mid-package; D-12 was NOT
exercised — no artifacts deleted).
