# ADR-0034 — Blink epoch is now an authorable field

**Date**: 2026-11-21
**Status**: accepted
**Related**: ADR-0032 (blink stream checkpointing), ADR-0030 (face seam), spec §41:2429.

## Context

ADR-0032 checkpointed the blink stream (`epoch`, `draws`, `active`, `next_start`,
`rate_multiplier`, `lod`). The epoch re-keys the Philox stream and is carried in
`FaceStreamState`, verified by `blink_stream_signature(character_id, epoch)` at
restore time. However, the epoch had no authoring surface: every document's
epoch was the default (`0`), and the generator `regenerate_blinks` always used
epoch 0. The spec §41:2429 says "Regeneration/import commands store the
resulting cue list as part of the transaction", and an epoch bump is exactly
such a command — it re-keys the stream without changing the profile or the
schedule.

## Decision

Add `blink_epoch: u32` to `FaceData` (with `skip_serializing_if = "is_zero_u32"`
so pre-epoch documents are byte-identical), and a command `set_blink_epoch`
that mutates it and returns the exact inverse (`SetBlinkEpoch { epoch:
previous }`). The stage's `from_face_data` now seeds the solver with
`BlinkState::seeded(data.blink_epoch, &data.blink_profile)` instead of
`FaceSolverState::default()`, so an authored epoch is respected at the first
solve.

The epoch is a single `u32` — no validation beyond finiteness is needed (it's
unsigned). The inverse is the previous value, so undo/redo restores the
pre-state exactly.

## Consequences

- `regenerate_blinks` is NOT modified — it still regenerates the schedule from
  the *current* epoch. An author who wants a new stream writes the epoch first,
  then regenerates (two commands, both recorded in the transaction).
- The checkpoint signature already covers epoch (ADR-0032), so a checkpoint
  captured after an epoch bump will refuse to restore into a document with a
  different epoch — the typed `StreamMismatch` path is exercised.
- Byte-neutrality: epoch 0 is not serialized, so documents written before this
  change load with epoch 0 and are byte-identical to their saved form.
- The face solver now starts with the authored epoch's stream position from
  tick 0; `warm_face_oracle` (E2b) already advances it across skipped frames,
  so a range export with a non-zero epoch is correctly replayed.

## Tests

- `anim_commands` face_commands.rs: `setting_the_blink_epoch_is_undone_exactly`
  (epoch 1 → undo → epoch 0), `setting_the_blink_epoch_to_zero_is_undone_exactly`
  (idempotent zero).
- Existing blink tests unchanged (epoch 0 default path).
- Cross-process determinism: epoch is part of the saved document, so fresh
  processes agree on the stream position (the canary trio in ADR-0032 already
  covers this for epoch 0; the same mechanism now covers non-zero).

## Measured

- `anim_commands` 23/23 tests green (2 new).
- Workspace build clean, clippy warnings unchanged (pre-existing only).
- Dead surface to be measured at certification gate.