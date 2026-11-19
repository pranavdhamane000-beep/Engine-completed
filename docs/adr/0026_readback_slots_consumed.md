# ADR-0026 — `--readback-slots` gets a consumer, and the slot-equivalence claim moves to where the ring is

Date: 2026-11-19
Status: accepted
Closes: task #20 (the last open Tier-3 defect item besides #14).
Related: ADR-0023 §9 (why the runner did not consume it), ADR-0024 D4 (the typed
adapter refusal that removed the original obstacle), spec §20.7.

## Context

Spec §20.7 lists readback slot count among the tunables that must not change the
result. Task #20 recorded that `--readback-slots` was **echoed, not consumed**, and
ADR-0023 §9 explained why that was left alone rather than faked:

> `--readback-slots` is echoed and NOT consumed, deliberately — the only ring needs a
> `&wgpu::Device` and production has no typed no-adapter refusal, so faking a CPU
> consumer would re-open exactly the class of defect this tier closes.

Two things have changed since. ADR-0024 D4 added a production adapter helper with a
typed refusal (`anim_render::device::prefer_adapter`), and ADR-0024 put a real
`ReadbackRing` into the export path — with its capacity hard-coded to `3` in the middle
of `execution.rs`, while the CLI flag that names that exact number sat on a different
subcommand that never touches a ring.

So the property was claimed in the one place that could not demonstrate it and
implemented, unparameterised, in the place that could.

## Decisions

### D1 — the ring capacity becomes a live export input

`ExportSettings.readback_slots: u32`, `#[serde(default = "default_readback_slots")]`
(3), so existing v1 documents load unchanged, which is the rule every schema addition
follows here. `execution.rs` builds `ReadbackRing::new(..., settings.readback_slots)`
instead of the literal 3. `anim_headless export --readback-slots N`.

### D2 — `validate` refuses 0, because a refusal is what distinguishes consumption from decoration

A slot count of 0 cannot build a ring. Accepting it and defaulting would make the flag
look consumed while behaving as a constant. Measured: `--readback-slots 0` now exits
nonzero, names "readback slots", and publishes no file.

### D3 — byte-invariance alone was rejected as the proof

`export_slot_count_cannot_change_the_artifact` runs the same scene at 1, 3 and 8 slots
and asserts the published files are **identical**. It passes, and on its own it proves
almost nothing: an *ignored* tunable produces identical bytes just as faithfully as a
consumed one. That is the same trap this project hit with the pre-#12 determinism gate
(hashes of an arithmetic sequence) and with the variant test below.

So the proof is three-part: identical bytes across counts (the property), the number
**echoed back in the artifact** (`ExportReport.readback_slots`, asserted equal to what
was passed), and a value that cannot work being **refused** (D2). Only the combination
separates "consumed and harmless" from "never read".

### D4 — the determinism runner's variant test is scoped, not silently left vacuous

`determinism_cadence_variant_produces_identical_hashes` still passes different slot
counts and still sees identical hashes. Its doc comment now says plainly that this part
of the assertion is **not** evidence of slot-equivalence — nothing in that runner
consumes the value, so identical hashes are what an ignored input always gives.
`readback_exercised: false` remains asserted in the report test, which is the mechanism
that stops the test quietly promoting itself into evidence.

The runner's `readback_note` was also found to be **stale about its own reason**: it
still said "no production adapter helper exists with a typed no-adapter refusal", which
ADR-0024 D4 made false. It now states the current reason — the runner folds no GPU
artifact at all, so rendering there would be scope, not a missing capability — and
points at this ADR. Correcting it mattered because the note was the kind of sentence a
later reader would trust as a decision record while it described a tree that no longer
exists.

### D5 — the gate's determinism line changed from RESIDUAL to SCOPED

The release gate used to print `RESIDUAL: readback slots are echoed, not consumed — the
§20.7 slot-equivalence claim stays unverified`. It now prints `SCOPED:`, naming where
the property is actually proven. The word matters: a residual is something still owed,
and after this slice the only thing still owed is the runner's own GPU artifact, which
is out of scope by choice, not by inability.

### D6 — contract changes

| Change | Kind | Consumers updated here |
|---|---|---|
| `ExportSettings.readback_slots` | new field, serde-defaulted | `cli.rs`, `anim_export/tests/faults.rs`, `anim_editor/tests/end_to_end.rs`; `Default` carries it |
| `ExportReport.readback_slots` | new field in the printed JSON | gate long-export step, `export_slot_count_cannot_change_the_artifact` |
| `anim_headless export --readback-slots` | new CLI flag | gate line unchanged (takes the default) |
| `readback_note`, variant-test comment, gate determinism wording | prose that was describing an older tree | ADR-0023 §9 is historical and is NOT rewritten |

## Evidence

* `export_slot_count_cannot_change_the_artifact` — 1/3/8 slots, report echoes `[1, 3,
  8]`, three published files byte-identical.
* `export_refuses_zero_readback_slots` — nonzero exit, message names "readback slots",
  and no file at the destination.
* `cargo test -p anim_headless` → **11 passed, 1 ignored** in `export_pipeline`; every
  other anim_headless suite green.
* `cargo clippy --workspace --all-targets --message-format=short`, counted with the
  gate's own pattern → **47 == ceiling 47**, and no warning in `anim_export`,
  `anim_headless` or `anim_audio`.
* `cargo test --workspace --locked --no-fail-fast` → **1318 passed, 0 failed,
  2 ignored**. The arithmetic reconciles against the Slice C certified run's 1316: +2 is
  exactly the two tests added here, and ignored stays at 2 (`regenerate_frozen_fixtures`
  and `regenerate_long_export_fixture`).
* The certified gate for this slice is recorded as its own `STATUS.md` gate-log row,
  including whether the §20.7 digests moved. They are expected not to — nothing in this
  slice changes what the runner folds — and if the run shows otherwise, that is a defect
  in this slice, not a re-baseline.

## Residuals

1. **The determinism runner still produces no GPU artifact**, so §20.7's slot clause is
   verified against the export container rather than against `pcm_hash`/`event_hash`.
   Adding readback to the runner would slow the 10,000-frame step by roughly the render
   cost and would need a device inside that step; it is a scoping decision, recorded
   here, not an oversight.
2. **Slot invariance is proven at 64×48 over 3 frames.** It says nothing about
   throughput and no measurement of the capacity's performance effect was taken; a
   future §44 hardware-envelope run is where that belongs.
3. **`ReadbackRing::read_texture` is synchronous**, so the ring's slots are used
   round-robin but never overlapped — the capacity is currently a memory allocation
   count, not a concurrency setting. Making it actually pipeline is an optimisation
   with its own correctness consequences, and naming it here prevents the "3 slots = 3
   frames in flight" reading.
