# ADR-0025 — The mixer mixes: normalisation, interleave arithmetic, fades that fade, and one rule per frames→ticks

Date: 2026-11-19
Status: accepted, and it moves PCM for every non-empty plan
Supersedes: ADR-0012's silence on the matter (WP08 recorded the mixer as delivered);
closes tasks #22 and #21; ADR-0024 residuals 2 and 4.
Related: ADR-0012 (offline audio), ADR-0023 §9 (`pcm_hash` is a digest of silence),
ADR-0024 (the export spine, which refused audio cues pending exactly this), spec §17.7.

## Context

Task #22 was found by writing the audio tests that had previously contained no
assertions (`crates/anim_audio/tests/offline.rs`, ADR-0023 §9 follow-up): four of the
five properties the file is named for had to be `#[ignore]`d because **`mix_range`
panics on any non-empty plan**. The export path then refused any cue carrying a
resolvable asset rather than pretend (ADR-0024).

Reading `mix.rs:93-115` against spec §17.7 showed **three** defects, not the one the
task named:

1. **Interleave arithmetic.** `for (i, &sample) in asset_data.iter().enumerate()` walked
   INTERLEAVED samples (two per frame) while computing `out_idx = offset_in_output + i * 2`
   and then writing `out_idx` **and** `out_idx + 1`. For a 1024-frame window the source
   yields 2048 samples and the loop reaches index 4095 in a 2048-slot accumulator.
   Measured panic: `index out of bounds: the len is 2048 but the index is 2048`.
2. **Up-mono.** Those two writes put ONE sample into both channels. `get_pcm` documents
   its output as canonical **48 kHz stereo** interleaved, so this destroyed the right
   channel of every stereo asset. Spec §17.7 says "Convert mono to stereo using the
   declared gain; **preserve stereo**".
3. **No normalisation.** `accum[...] += sample as f64 * gain` adds a raw i16 magnitude
   (up to 32767.0) into an accumulator that is then "clamped to [-1,1] and rounded once"
   — so any non-zero source saturated to full scale. The clamp is only meaningful if the
   samples arrive in [-1,1].

A fourth surfaced the moment a non-empty plan survived: the fade-out branch computed
`source_len - abs_pos` **unsigned**, and panicked on underflow once `abs_pos` passed
`source_len` (measured at `mix.rs:103` in this slice's own red run). Its ramp was also
inverted — `fade_gain(fade_out_len - fade_pos, fade_out_len)` rises toward the end of a
clip, so the "fade-out" faded *in*.

All of this was invisible for two work packages because nothing ever planned a clip:
acceptance scenes carry no audio assets, so the plan has zero clips and the mixer wrote
exact-length silence. Which is also why `pcm_hash` could be a digest of silence and still
be a true statement about the engine.

## Decisions

### D1 — samples are normalised on input, on the documented scale

`f64::from(sample) / 32768.0`. This maps -32768 → exactly -1.0 and 32767 → 0.99997, so
the clamp at [-1,1] becomes a statement about the SUM of contributing clips, which is
what §17.7 means. The output rule is unchanged (symmetric round-half-away, ×32767 positive
/ ×32768 negative).

**This is the change that alters PCM for non-empty plans.** It changes no digest for the
acceptance scenes, and that is measured, not assumed: `the_pinned_digest_is_the_current_-
engine_output` still passes against the four pinned `PINNED_TEST_A_96` values plus
document `56b867728e31809b…`, because those plans contain zero clips. There is therefore
**no re-baseline in this slice** — which is itself the clearest evidence that the pinned
`pcm_hash` never contained real audio.

### D2 — the accumulator is indexed by interleave, and channels are preserved

Channel `c` of frame `k` is at `2k + c`, full stop; `i` walks the interleaved buffer
directly. `frame` for fade purposes is `i / 2`.

### D3 — fades are clip-relative, and the fade-out actually falls

`fade_gain_at(clip, frame)` indexes by position within the PLANNED CLIP, not by position
in the asset, so a cue that starts mid-asset fades over its own first frames, and an
export range that begins after the fade has elapsed does not replay it. EqualPower is
`sin(t·π/2)` evaluated so the endpoints are explicit over a window of F frames:

```
fade-in : frame 0     -> sin(0)          = 0        frame F-1 -> ~1
fade-out: window 0    -> sin(π/2·(F-1)/F) ~ 1       last    -> sin(0) = 0
```

`exact_fades_and_loops` asserts all eight frames of `[0, 6270, 11585, 15136, 16384,
16384, 11585, 0]` on BOTH channels, plus monotonic rise and monotonic fall. Those numbers
are derived in the test from three spec rules written out once (unit, gain curve,
rounding), and the test's own stale NOTE told me to re-derive rather than copy — the old
expectation of 6269 came from an un-normalised value through a truncating cast.

### D4 — exhaustion and looping are decided against the ASSET, not the plan

New trait method `PcmAssetSource::frame_len(asset_id) -> AudioResult<u64>`. `mix_range`
asks the source how many stereo frames it actually holds and uses that for
"checked modulo by canonical source length" and "exhausted nonlooping sources contribute
silence".

**Why not `PlannedClip::source_len`:** the planner fabricates it — every cue gets exactly
one second regardless of the asset (`plan.rs:72-90`, ADR-0023's named debt, whose comment
already admitted "in practice this would come from the decoded asset"). Deciding a wrap or
an exhaustion against a fabricated length means trusting the number that is the lie, and
`get_pcm` answers an over-read with an error rather than a panic only by accident.
**That fabrication is still there and is now the loudest remaining audio defect** — it
changes planned ranges, so fixing it is feature work with its own digest consequences
(new task, D6).

### D5 — `write_wav` honours `range.start` (task #21)

The chunk loop passed `SampleOffset(written_frames)` — 0, 1024, 2048… — regardless of
where the requested range began, so writing `[N, N+K)` silently produced `[0, K)`. Now
`SampleOffset(range.start.0 + written_frames)`. `range_offset_is_absolute` pins the same
property at mixer level; this was where it reached a file.

### D6 — what this slice did NOT do

* **Cue duration is still fabricated at one second.** Deriving it from decoded asset
  frames is §17 feature work; it changes planned timeline ranges and therefore every
  digest that covers a cue-bearing scene. Opened as a new defect item with that reason.
* **`looped` is still hard-coded `false` in `plan.rs:110`.** The mixer now *can* wrap —
  `exact_fades_and_loops` says so explicitly rather than letting the equality imply it:
  the assertion holds because the planner never sets the flag, and its message tells the
  next reader to write the real loop test when planning arrives.
* **Gain and fades are still planner defaults** (`gain = 1.0`, `fade_in/out = 0`) — no
  authored data reaches them yet.
* **A partial plan is still unmeasured for AAC**: `AudioExpectation::Compressed` claims
  presence only, per ADR-0024 D2.

## Contract changes

| Change | Kind | Effect |
|---|---|---|
| `mix_range` output values for non-empty plans | behaviour | PCM differs from any pre-2026-11-19 mix. No committed digest moved (measured), because no committed scene plans a clip. |
| `PcmAssetSource::frame_len` | new required trait method | every implementor must provide it; `MemoryAssetSource` does, and it is the only implementor in the workspace |
| `AudioError::ShortAssetRead { asset, expected, actual }` | new variant | a partial or odd-length asset read is refused by name instead of surfacing as a capacity error about the output buffer |
| fades clip-relative + fade-out direction | behaviour | a clip that previously "faded in" at its end now fades out |
| `write_wav` respects `range.start` | behaviour | `[N, N+K)` produces the bytes it names |
| `anim_export`'s `#22` refusal deleted | behaviour | a cue-bearing scene exports instead of being refused; proven by `a_cue_with_a_real_asset_mixes_into_the_container` |

## Evidence

* Red first: un-ignoring the four properties and deleting the characterization test (its
  own instructions) produced **4 failures** — three `index out of bounds` at `mix.rs:114`
  (`len is 2048 / index is 2048`, `len is 16 / index is 16`, `len is 8 / index is 8`) and
  one **unsigned subtraction panic at `mix.rs:103`**, which was defect #4 and had no name
  before it was measured.
* The export refusal fired first, quoted: `export refused a real audio cue: Export error:
  invalid export settings: audio clips require mixer repair #22 before export`.
* After the fix: `cargo test -p anim_audio` → **10 offline + 4 lib + 7 preview green,
  zero ignored**; `anim_headless/tests/export_pipeline` → **9 passed, 1 ignored**;
  `the_pinned_digest_is_the_current_engine_output` → green with no re-pin.
* The container-level assertion is the interesting one, because it checks what the mixer
  *cannot fake*: the exported PCM decodes to a ramp whose frame 100 is `L=400, R=-300`
  within **±2**, measured — the tolerance started at ±96 "for safety", was re-run at ±2,
  and passed, so the number is a measurement and not a hedge. Saturation would pin it to
  ±32767; up-mono would make R equal L. Two exports of the cue-bearing scene are
  byte-identical.
* One fixture bug found by its own test: the first WAV ramp multiplied the frame index by
  120, which overflows i16 at frame 273 and panicked in the *builder*, not the code under
  test; and the first asset was 240 frames against an 8000-frame range, which made the
  "mostly non-zero" assertion fail for the RIGHT reason (exhausted source → silence). Both
  are recorded in the test's comments because both were easy to paper over.

## Residual effect on the ledger

Tasks #22 and #21 close. ADR-0024's residuals 2 and 4 close. `pcm_hash` is now a digest
that *would* contain audio if any committed scene planned a clip — none does, so the
honest sentence remains: **the acceptance digests cover silence**, and the first non-empty
plan in the repository is a test fixture, not a frozen scene. Cue duration, `looped`
planning, and authored gain/fade remain open, each with its reason above.
