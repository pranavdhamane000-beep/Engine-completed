# ADR-0032 — The blink stream is checkpoint data: a gated append, not a format break

**Date**: 2026-11-21
**Status**: accepted
**Related**: ADR-0009 (checkpoint hashing), ADR-0030 D1/D4 (the seam and the
side channel this amends), ADR-0031 (the deform packet), spec §41 lines
2429/2470, §14.7.

## Context

§41:2429 states the requirement outright: *"Only blink scheduling has a
stream position. Its seed, epoch and consumed draw count are checkpointed. A
seek restores those fields and replays forward; it never assumes previous
mutable stream state."* And §41:2470 makes a mismatch an error-handling rule:
*"Blink stream mismatch forces checkpoint replay."* ADR-0030 D4 had
deliberately kept solver state OUT of `SimState` to ship #29-a with zero
digest movement; this slice is the amendment it deferred (residual R2).
He approved the slice on 2026-11-21 explicitly as the ADR-0010 re-pin
decision ("start R2" after the hash-moving consequence was stated twice).

## Decisions

**D1 — gated append, measured before anything was wired.** `encode_state` is
a hand-written LE sequence with no decoder anywhere (verification RE-ENCODES
from typed fields); an unconditional presence byte would have moved every
pinned digest in the repo — §20.7's `17b5e488…`/`56b86772…` and the seven
G4 seek-path hashes in `cross_process.rs`. So the face block emits bytes ONLY
when `SimState.face` is `Some`. The discipline was proven in SECONDS before
driver work started: field + gated block, then `cross_process` (capture →
evict → verify → restore → replay against its seven pinned lines) green
unchanged. **The granted re-pin approval was therefore never exercised: no
existing digest moved, because face-less states — every pinned scene — encode
exactly their pre-R2 bytes.** If persistence is ever added, the marker-only
framing here cannot distinguish "absent" from "truncated"; that limitation is
recorded, not hidden (the `0xF1` labels, it does not self-describe length).

**D2 — what counts as the stream, from the solver's own comments, not from
invention.** `face/mod.rs:380-384`: blink `{epoch, draws, active,
rate_multiplier, next_start}` + LOD hysteresis are the whole stream position;
*`next_start` had to be added to the spec's struct sketch (extract 2452)
because the code carries it and a restore without it is wrong*. Gaze is
derived-per-tick from absolute fixations and was deliberately NOT
checkpointed — storing it would fabricate a stream the solver says does not
exist. `FaceStreamState` lives in `anim_sim` (runtime state, not authored
schema) reusing `anim_project`'s plain blink types, per the direction rule
that `anim_sim` can never name `anim_character` (ADR-0030 D1).

**D3 — the mismatch check sits in `verify_checkpoint`, and is not the hash
check.** `stream_signature` = `blink_stream_signature(character_id, epoch)`
captured at snapshot time; `verify_checkpoint` recomputes and compares BEFORE
the hash is consulted, so a re-keyed epoch that was re-hashed to stay
self-consistent still refuses, typed (`SimError::BlinkStreamMismatch` — the
variant's message names §41:2470 and the mandated response). Placement in
`verify_checkpoint` means seek's existing corrupted-suffix discard IS the
"forces checkpoint replay": an untrusted face checkpoint falls out of the
candidate set exactly like a corrupted byte. The stage mirrors the rule at
its own boundary (`restore` refuses re-keyed epochs AND foreign characters,
typed `FaceError::StreamMismatch`).

**D4 — the trap this slice found: regeneration hides a lying restore.**
Because `advance_blink` deterministically re-chains draws from `(character_id,
epoch)`, a `restore()` that seeded NOTHING would still replay the tail
identically — the continuity assertion alone cannot tell a seeded stage from
a regenerating one. The test was found decorative BEFORE it could certify
anything, and fixed by pinning the seed directly (`snapshot == snap` after
restore); plant: dropping one seed line turns exactly that assertion red.
What checkpointing buys here is what §41:2429 says it is for — the position
is data, restored not re-derived — plus LOD hysteresis carry-over, the one
piece regeneration genuinely cannot reproduce (previous-tier input to
`select_face_lod`).

**D5 — the driver stamps; today's export never consumes, and says so.**
`execution.rs` writes `state.face = Some(out.stream)` each solved frame, so
any state hashed or captured from a face-bearing drive covers the stream
(`the_digest_covers_the_stream` proves the fold moves with it). The export
loop steps `step_once` directly and captures nothing — which surfaced an
adjacent finding: **`prepare_export` is dead code** (its only other mention
is its re-export), while spec line 724 demands "Export calls prepare_export
before producing its first frame". That gap predates this slice; naming it
here keeps it on the books instead of letting the stamp look like it wired
something it did not. Seek-time re-seeding of the stage (restore →
`stage.restore`) has no production caller yet — the mechanism, its refusal
paths, and its equivalence tests are landed so the day export adopts
`advance()`/seek, the face stream rides it already verified.

## Measured

`anim_sim/tests/face_determinism.rs` (the spec's own file name) 4/4;
`face_stage` 6/6 with the seed pin and both refusal paths; canary trio
`cross_process` + `checkpoint_versions` + `determinism` green BEFORE any
driver code (gated-append proof); workspace 112 suites green; clippy
**44 == ceiling** after three own findings fixed at source (redundant struct
update, two `err().expect()`); dead surface **2614 / 1144 / 1376 / 94**
(identity ✓, orphans unchanged). Certification gate row in STATUS.

## Residuals, named

- Export still never captures (D5); adopting `advance()`/`prepare_export` is
  its own slice with spec-724 as its mandate.
- Epoch bumping has no authoring surface (`FaceData` carries none): today
  every snapshot's epoch is the default. The plumbing is test-proven; the
  command that exercises it for real does not exist yet.
- O(position) re-chaining remains the fallback and stays correct (§41:2429
  "replays forward" is exactly that); the checkpointed position makes it O(1)
  only once consumers use the seed.
- ADR-0030's R1 (camera-fed LOD) and `face.wgsl`/cross-fade remain open;
  blink stream mismatch detection at the SIM level now exists, the solver's
  ±1-frame viseme claim was already pinned elsewhere and is untouched.
