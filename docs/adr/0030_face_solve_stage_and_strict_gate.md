# ADR-0030 — The face-solve stage is driver-composed; strict cel-key enforcement is an opt-in gate

**Date**: 2026-11-20
**Status**: accepted
**Related**: ADR-0016 (WP19 solver), ADR-0017 (integration layer; this lands its
last deferred `anim_sim` entry), ADR-0029 (scene-layer resolution; its D1
direction argument reused here), spec §41 lines 2445/2459/2468, §18.4.

## Context

Spec §41 requires the face solver to run in production and states the rule
verbatim at extract line 2468: **"Missing L0 cel key blocks strict export."**
The WP19 file list names the homes as `crates/anim_sim/src/stages/face_solve.rs`
and `face_cel_select.rs`. Measured against the tree, those homes cannot hold
the solver call:

- `anim_character` depends on `anim_sim` (`crates/anim_character/Cargo.toml`:
  core, project, assets, commands, scene, sim). An `anim_sim` stage importing
  `eval_face` would close a **hard cycle**. The `ActionPhaseStage` precedent
  works only because its math lives in `anim_actions`, BELOW `anim_sim`; the
  face solver lives above it.
- Spec §18.4's dependency list for `anim_export` excludes `anim_character`
  (the rule ADR-0029 used to decide where cel resolution could live), so the
  export loop cannot call the solver either — but it is the loop that must be
  blocked when the key is missing.
- There is no stage registry: "stages" today are ad-hoc modules and the
  hard-coded `step_once` pipeline (`anim_sim/src/step.rs:19-63`). Order
  constants exist (`CAMERA_STAGE_ORDER = 320`) with no consumer.
- `eval_face` had **zero production callers** before this slice (verified by
  citation sweep: every caller is inside `anim_character`'s own tests), and
  `anim_headless` — the binary that drives both loops — did not even link
  `anim_character`.

## Decisions

**D1 — the stage lives in `anim_character::face::stage`; the spec's file names
are honored as module basenames, not directories.** `FaceSolveStage`
(from_face_data/solve_at) is a thin forward driver over `eval_face`, owning the
`FaceSolverState` the blink stream and LOD hysteresis require. Deviation from
the spec's `anim_sim` path is recorded here because the spec's §41 dependency
claim ("anim_sim depends on face solver types", extract 2397) is unsatisfiable
in the current graph; any re-home requires first moving the solver below
`anim_sim`, which is a bigger change than this slice and would still need an ADR.

**D2 — the cross-boundary shape is a plain-data verdict and a driver-implemented
oracle.** `anim_export::face_gate` defines `FaceVerdict { lod, cel_key_resolved }`,
`trait FaceOracle`, and `check_strict` — the ONE place the blocking sentence becomes
`ExportError::MissingL0CelKey`. `anim_headless`, the leaf binary that may depend
on both, implements `StageOracle` over the stage. No forbidden edge is created;
`anim_export` still never names `anim_character`.

**D3 — the solver publishes `solved_key` beside `override_key` (want vs match).**
`eval_face` computes the cel key from the solved weights, then swallows a library
miss into `override_key: None`; a gate that only sees `None` cannot distinguish
"key unresolved" from "no close-up", and recomputing the buckets outside the solver
would be a second implementation of the key rule (the frames-to-ticks lesson at
`execution.rs:239-247`). `FaceSolution.solved_key` is the built key itself.
`the_stage_delegates_to_eval_face_exactly` pins that the stage adds no semantics
of its own — the same "test the mapping, not the label" discipline as #42.

**D4 — side channel, not state: zero hash movement by construction.** Nothing
enters `SimState` or `checkpoint::encode_state` (a fixed hand-written field list,
`checkpoint.rs:62-161`), so `simulation_hash`, the pinned digests
`56b86772…`/`17b5e488…` and every golden are byte-untouched — verified by the
certification run, not asserted. The spec's stronger demand "Blink stream mismatch
forces checkpoint replay" (extract 2450) would put solver state INSIDE
`encode_state` — that is a hash-moving, re-pin-requiring slice this deliberately
defers (residual R2).

**D5 — strict mode is a new, explicit CLI opt-in (`export --strict`); default
bytes are invariant.** No strict concept existed anywhere in the code (verified:
grep). The existing certified pixel tests author a record whose key does NOT
match the solved key and pass by resolving the cel NAME — proving default mode
never consulted the solver; flipping the default would have silently broken
them, so the flag starts off, and `strict_export_refuses_an_unresolved_l0_key_where_default_mode_draws`
runs the SAME document both ways (refusal vs certified pass) with the flag as the
only difference. `strict_over_an_empty_face_is_byte_identical_to_default` pins the
no-op claim to artifact bytes, not to a green checkmark. With his ADR-0010 sign-off
standing for #37's successor work, this slice still moved zero pixels — the sign-off
was not needed and is recorded as unused.

**D6 — the oracle is consulted for EVERY frame of a strict export, refusal binds
only covered frames.** The blink stream must advance exactly once per rendered
frame (the solver's own comment; face_blink tests pin one-draw-per-frame), so a
lazy oracle invoked only on covered frames would solve a different face. Frames
no record covers pass through ungated — the spec sentence names the close-up case.

## Measured (all from runs executed 2026-11-20)

- `face_stage` suite 4/4, including the solved-vs-resolved pair test that makes
  both the refusal and the pass case reachable, and the delegation-equality test.
- `anim_export --lib face_gate` 2/2 (tier rule + wording: names the spec
  sentence, contains no GPU word — the `FaceDraw` discipline).
- `export_pipeline` 18/18 including the 3 strict tests; **plant:** neutering
  `check_strict` failed BOTH the unit test and the CLI-level refusal with the
  solved key printed in the message; restored and re-green.
- Register trap caught by re-measurement, not by trust: a doc comment in
  `anim_export` naming `FaceLod::applies_cels` made the scan count that
  registered orphan as consumed (93), because the scanner reads comment
  mentions. Prose that consumes a ratcheted orphan is vacuous wiring, so the
  mentions were reworded and the register returned to 94 BEFORE any entry was
  pruned. New rule recorded here: never reference a registered orphan's
  identifier in comment prose outside its crate.
- After the last code edit: clippy 44 == ceiling (six findings of this slice's
  own making — one `ok_or_else` closure, five clones of a `Copy` key — fixed at
  source, ceiling untouched); dead surface **2598 / 1127 / 1377 / 94**
  (identity 1127+1377+94 = 2598 ✓): declared +9, cross +11 — the first face
  slice to move `consumed_cross_crate` upward through PRODUCTION names (D2's
  oracle edges), the scanner's membership split beyond the new items is not
  individually attributed (named residual, standing rule); workspace 111 suites
  green; certification gate row in STATUS.

## Residuals, named

- **R1**: LOD inputs are placeholders until camera wiring (#8): `screen_height`
  and `camera_side` come from `FaceContext::default()` (close-up assumed), so
  today the gate is conservative — it always evaluates the L0 branch. When
  WP15 shot data lands, non-close-up frames must stop gating; that is a
  behavior change needing its own tests.
- **R2**: blink epoch is not checkpointed (spec 2450 unmet by choice, D4); a
  seek within an export re-solves forward from tick 0 via the stage's reset rule
  — correct but O(position); the checkpoint slice moves hashes and needs re-pins.
- **R3**: `FaceLod::applies_cels` remains a registered orphan; the gate
  duplicates its tier-0 rule as `FaceVerdict::L0` because D2 forbids the import.
  The duplication is deliberate and named, per ADR-0027's style.
- **R4**: deformed-parts rendering (`draw_bones.rs`, `shaders/face.wgsl`) is
  still absent — the cull the gate protects still omits ordinary draw items,
  and the spec's non-strict "falls back to deform only" clause (extract 2361,
  WP18) has no product meaning until then.
