# ADR-0033 — Export warms its range through `prepare_export`, and the face stream replays from a position

**Date**: 2026-11-21
**Status**: accepted
**Related**: ADR-0030 (the solver/driver seam), ADR-0031 (the deform packet),
ADR-0032 D5 (which found `prepare_export` dead code and deferred this slice),
spec §14.9/§14.10, §41 line 2429, spec line 724.

## Context

Spec line 724 says it in one clause: *"Export calls `prepare_export` before
producing its first frame."* ADR-0032 D5 measured that this was not true: the
production export loop reached the range's first tick by stepping `step_once`
in a `while state.tick.0 < target_tick` at the top of its per-frame body.
`prepare_export` had no production caller at all — its only other mention was
its own re-export.

Two consequences of that gap are worth separating:

1. The mandated function was decorative, so nothing distinguished "warmed
   through `prepare_export`" from "silently started wherever the initial state
   happened to be". At a non-zero `--frames start` the old loop still reached
   the right state, but by an unowned mechanism that the spec does not name.
2. The face oracle is stateful per frame position (§41:2429). A range export
   that begins solving at `start` enters its first rendered frame with a fresh
   solver, while a full export enters it having solved `0..start`.

The user approved closing both on 2026-11-21, and approved warm-up (not a typed
refusal) as the non-zero-start rule.

## Decisions

**D1 — the simulation half moves to `prepare_export`, and the loop now requires
it.** `execution.rs` gained `prepare_export_state` (which resolves
`frame_to_tick(first_frame)` and calls `anim_sim::step::prepare_export` with
`SimulationMode::WarmUp`) and calls it once in `run()`, before the encoder exists
and before any frame is rendered. The per-frame `while` catch-up was replaced by
a guard:

```
export frame {i} needs tick {t} but the simulation is at tick {s}: `prepare_export`
must land the range's first frame before rendering starts (spec line 724)
```

Refusing rather than catching up is deliberate: silently stepping here would
recreate exactly the deviation the line forbids, and the message names the
mandate. State is advanced for later rendered frames by a tail step at the END
of each iteration (`if frame_index + 1 < end`), so the tail can never substitute
for the warm-up. `first_frame == 0` is the identity case — `prepare_export`
returns the initial state unchanged when the target tick is 0.

Warm-up captures no checkpoints (`WarmUp` mode; §14.10). Export never reads the
cache, so capturing during warm-up would be pure memory.

**D2 — the face half warms `0..start` ascending, through the render loop's own
mapping, and discards what it solves.** `warm_face_oracle` maps each skipped
index with `settings.fps.time_of(FramePos::new(i, 0))` then
`project.frame_rate.frame_containing(time)` — the same two calls the render loop
uses to turn an export frame index into a project `FramePos` — and calls
`solve_at` once per frame in ascending order, which is the stage's documented
monotonic contract (`solve_at` resets and replays forward on a backwards or
repeated position).

What crosses the boundary is **stream position only**. Verdicts and deform
packets from the skipped frames are dropped. The strict L0 refusal remains bound
to RENDERED frames: a range that excludes a covered frame has not asked the gate
to certify it, so warming may not manufacture a refusal for a frame nobody
rendered. This keeps #29-a's meaning intact rather than widening it.

**D3 — blink is position-pure, and the record says what that means for tests.**
`advance_blink` recomputes from `(epoch, draws, next_start, active)` and the
profile; `FaceSolverState`'s only other carried value is LOD hysteresis
(`select_face_lod(..., state.lod)`). Consequences, each measured rather than
assumed:

- Warming to `start` and solving `start` yields the same blink state as solving
  `start` from a default state — the replayed prefix consumes the same events.
- **Measured:** reverting only `crates/anim_export/src/execution.rs` to HEAD
  (old loop, no `prepare_export`, no face warm-up) and running
  `range_export_matches_the_same_frames_of_a_full_export` is GREEN. Zero pixel
  movement for that fixture. So the range fix is parity/exactness insurance,
  not a pixel change, and this slice must not claim otherwise.
- Therefore no face-bearing pixel test was added. A pixel assertion over a warmed
  versus a fresh oracle cannot fail today, which is the decorative-test trap
  ADR-0032 D4 records ("regeneration hides a lying restore"). The face half's
  fail-capable evidence is the unit seam below, planted by deleting the warm-up.
- LOD hysteresis is the piece that is genuinely NOT position-pure. If a future
  range start lands after a screen-height threshold crossing inside `0..start`,
  the warm-up becomes pixel-load-bearing automatically; until such a fixture
  exists, its correctness rests on the certified replay tests, not on pixels.

**D4 — the two halves are one seam, because one call owns both facts.**
`prepare_export_range(initial, schedule, context, project, fps, oracle,
first_frame)` runs the sim warm-up then the face warm-up and returns the state.
Production calls this once, so a test can assert both halves where production
does instead of testing two helpers in isolation. `oracle` is `None` for a
face-less document — every existing certified fixture — and then the face half
is a documented no-op while the simulation half must still run.

## Measured

- `anim_export` unit seams 3/3: `prepare_export_state_lands_on_the_first_frame_and_matches_manual_stepping`
  (canonical-hash equality against manual `step_once`, plus a non-vacuous
  particle assertion so "prepared" and "initial" cannot be indistinguishable);
  `warm_face_oracle_solves_every_skipped_frame_in_order`;
  `prepare_export_range_warms_both_the_simulation_and_the_face`.
- `anim_headless --test export_pipeline`: 21 passed, 0 failed, 1 ignored.
- Plant A — deleting the production `prepare_export_range` call turns the range
  acceptance test red with the exact D1 message above. Restored green.
- Plant B — emptying the face half inside `prepare_export_range` turns the
  combined seam red (`left: []` against `[0, 1, 2]`). Restored green.
- Pre-change control — HEAD's production loop, same acceptance test: green
  (zero pixel movement, D3).
- Dead surface **2614 / 1146 / 1374 / 94**, with the two movers measured by
  diffing the scanner's `InternalOnly` list at HEAD against the same list after
  the change: `anim_sim::prepare_export` (real production caller) and
  `anim_sim::SimulationMode` (named only by the new doc comment; a cross-crate
  reference under the register's raw-sweep definition, not a code edge). Orphan
  name set unmoved.

## Residuals, named

- No pixel-observable fixture exercises the face warm-up (D3). Closing that
  needs either a LOD-threshold crossing inside a range start or authored cels
  whose key depends on `lid`; neither exists today.
- Epoch bumping still has no authoring command (ADR-0032 residual): every
  snapshot's epoch is the default, so the warm-up's epoch path is untested in
  production.
- Seek-time `stage.restore` still has no production caller; this slice consumes
  the forward stream only.
- Full-gate certification numbers are recorded in STATUS item 47, not here.
