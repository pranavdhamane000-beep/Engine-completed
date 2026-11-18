# ADR-0024 — Accepting the export spine, and the four rules it forced

Date: 2026-11-19
Status: accepted, and CERTIFIED — `tools/verify_release.ps1 -AllowUnstagedBinaries` at
`22cda40` returned `GATE PASSED WITH 1 SKIPPED CHECK(S)` (packaging only) with
`long export completed (53504 bytes, 600 frames, adapter DiscreteGpu: …)`; the
long-export skip that had stood on every gate row since WP11 is gone. See the
`WP23 Task 1` row in `STATUS.md`'s gate log for the full number set, including the
earlier FAILED run at `7dd1178` (clippy 50 vs ceiling 47) and what it took to close it.
Supersedes: nothing; closes the gap ADR-0023 §9 disclosed (the §20.7 runner proved
determinism while §18 export proved nothing), and is the first WP23-class work after
Tier 3 closed.
Related: ADR-0004 (FFmpeg capability findings), ADR-0005 (ReplaceFileW write path),
ADR-0009 (sim clock and ticks), ADR-0012 (offline audio), ADR-0022 §item 25 (dead
surface), ADR-0023 §§6-9 (registers, task #13, task #12).

## Context

`STATUS.md` item 30 recorded the measurement that opened this: **no code path in this
repository turned a project file into a video.** `anim_headless export` parsed its
flags, printed them and returned `Ok(())` without writing a file; `ExportPipeline::execute`
had zero call sites and its stages were `Ok(())` comments; `spawn_ffmpeg` had zero
callers; `download_texture`/`unpad_rows` had zero callers outside `anim_render`;
`OfflineRenderer` had zero callers anywhere. `-SkipLongExport` had been masking a stub,
not a formality — the gate's own refusal at `verify_release.ps1:2155`
("exited 0 but produced no output file") would have fired the moment the fixture existed.

A second session then wrote the spine, briefed by `HANDOVER_ASTRA.md`. Its work arrived
**uncommitted** (11 modified files + 3 new) and its own test passed. The verdict here is
the review outcome: **the architecture is accepted, the state was not.** Three things
failed this tree's own gates and three more checks could not fail:

* `cargo clippy --workspace --all-targets` exited 101 — `execution.rs` used
  `chunks_exact_mut(4)` under `anim_export`'s `#![deny(clippy::all)]`.
* A previously green test went red: `anim_editor`'s
  `full_session_ink_undo_redo_transport_export`. Cause: `validate()` resolves FFmpeg,
  and the new resolution read the literal `"config/default.toml"`, i.e. **relative to
  the process working directory**. Production code had acquired a CWD dependency.
* The orphan register said 95 while the scan said 94 (`build_ffmpeg_args` had gained a
  production caller), so the two-directional ratchet failed as designed.
* `verify.rs` switched its **own audio check off** with the number it was supposed to
  police: `if expected.audio_samples > 0 { verify_audio(..) }`. Proven with a plant —
  expected 0 against a container holding 16,000 PCM frames **exited 0**.
* `verify.rs`'s "Verify frame rate" block parsed `r_frame_rate` into
  `_fps_num`/`_fps_den` and refused only a zero denominator. Nothing compared it to
  what was requested.
* `--fps` was never reconciled with the document. Measured: `--fps 30000/1001` against a
  `24/1` document exited 0 and produced 8 frames tagged 30000/1001, because production
  sampled the document through the document's own `frame_containing` — the frames
  actually emitted were `floor(n × 0.8008)` = 0,0,1,2,3,4,4,5. Duplicated and skipped
  document frames, silently, in the path the release gate itself uses.

## Decisions

### D1 — `--fps` is an assertion about the document, not an override

`ExportSettings::validate` now takes the document it was already being handed (the
parameter was `_project`) and refuses when the requested rate is not **equal in value**
to `document.frame_rate`. Equality is `anim_core::Rational`, so `48/2` and `24000/1000`
name the rate the document holds while `30000/1001` does not; `FrameRate::new` does not
reduce, so comparing its `num`/`den` fields literally would have refused its own alias.
The CLI now loads the document *before* choosing a rate: omitted `--fps` means "the
document's", which is what the gate's long-export line wanted all along and never got.

**Consequence:** `verify_output` takes an `fps` field and compares it. A container tagged
with a rate the export did not ask for is now `FrameRateMismatch`, not a pass.

### D2 — the audio expectation is typed, because a count can silence its own check

`ExpectedCounts.audio` is `AudioExpectation::{ None, Pcm { sample_frames }, Compressed }`
instead of `audio_samples: u64`.

* `None` asserts the container has **no audio stream** (`UnexpectedAudioStream`).
* `Pcm { sample_frames }` keeps the exact `duration_ts` + `time_base` arithmetic.
* `Compressed` claims presence only. It deliberately does **not** pretend to count
  samples, because AAC frames and sample counts are not the same quantity and a
  fabricated equality would be a worse lie than a narrower claim.

**Consequence:** this is a public API change to `anim_export::{ExpectedCounts,
verify_output}` plus two new `ExportError` variants (`FrameRateMismatch`,
`UnexpectedAudioStream`). Both are additive for matches — no exhaustive `match` on
`ExportError` exists in the workspace — and the only external constructors are
`execution.rs` and the export tests, all updated in this slice.

### D3 — configuration is located, never guessed from the working directory

New resolution order, in `anim_export::settings`: `$ANIM_ENGINE_CONFIG` → ancestor
search from the working directory → ancestor search from the executable → system `PATH`
(which is what `HEAD` did via `which::which`). Three outcomes are separated: *found*,
*absent anywhere* (PATH is then a legitimate answer, disclosed as the unpinned branch),
and *an explicit setting names no file* — which **refuses** instead of falling back,
because a typo'd override that silently degrades is the same class of bug as the CWD read.

**Why not "require the config file" outright:** the build cache here is
`D:\spare\anim_engine_target`, not under the repository, so an ancestor search from the
executable cannot find `config/default.toml`; a hard requirement would have replaced one
environmental accident with another. The two are now distinguishable in the error text.

### D4 — adapter choice is ranked, and the artifact says which device drew it

`anim_render::device::{adapter_rank, prefer_adapter}` now own the rule the WP00 GPU probe
already implemented inline (discrete → integrated → virtual → cpu/other, ties by
enumeration order, `min_by_key` so the first minimum wins). `execution.rs` calls it and
refuses with a typed `GpuRenderFailed` when nothing enumerates, replacing
`request_adapter(default)` plus an `eprintln!("Ensure the discrete GPU is active")` in
library code.

`ExportReport` gains `adapter: String` (`"<DeviceType>: <name>"`) — a **published JSON
shape change**, disclosed because the CLI prints this report. The release gate now parses
that report from the long-export run and refuses unless `video_frames == 600`,
`adapter` contains `DiscreteGpu`, and `output_hash` is a 64-hex blake3 digest. Without
it, a long export drawn on the iGPU would have been certified by a gate that had just
measured the RTX 3050 A.

**D-11 is unchanged:** `create_renderer` still receives caller-provided `Device`+`Queue`
and selects nothing. These are helpers for callers, documented as such at the definition.

### D5 — frames→ticks has one home, and the test's reference must use it

`SimulationClock::frame_to_tick` (spec §14.6) is the single rule. Production had derived
the same number by asking the tick-rate `FrameRate` to `frame_containing(time)` — right
when the sample point is exactly a frame start, and a second implementation of an
existing rule. The export test's reference render had a **third**: `while tick < i`,
which agreed with production only because this fixture happens to carry
`ticks_per_frame: 1`. At 2 it would have compared against half the simulation and still
printed green. Both call sites now use `frame_to_tick`.

### D6 — `prepare_alpha` refuses a partial pixel instead of dropping it

Clippy's fix (`chunks_exact_mut` → `as_chunks_mut`) silently ignores a remainder, which
for RGBA rows means shipping the last pixels un-composited. The tail is now measured and
refused with `MalformedOutput`. A lint fix that changes behaviour is not a lint fix.

### D7 — the committed long-export fixture must be reproducible

`benchmarks/scenes/long_export/long_export_project.anim.json` and its content-addressed
image object are inputs the gate exports 600 frames of. `test_a`..`test_e` have had a
byte-pin against their builder since ADR-0023 §8; the new fixture had none, and its
generator `#[ignore]`s itself if the file exists, so it could not be re-run to check.
`the_committed_long_export_fixture_is_reproducible` now byte-compares the committed file
with what the generator emits and checks the object is committed too. It passed as
written — the fixture was reproducible — but the assertion is the point: the next edit
that is *not* reproducible goes red.

### D8 — what the incoming work got right, kept unchanged

Not everything was a defect, and the parts that were good are recorded so nobody
"fixes" them later:

* The chain is real: `load_document` → `validate` → `SimulationContext::build` →
  `OfflineRenderer` → adapter/renderer → `ReadbackRing` → rawvideo on FFmpeg stdin →
  mux → ffprobe verify → `ReplaceFileW` publish, with typed refusals at each stage and
  `Drop` cleanup of the job's temp directory.
* It refused task #22 rather than papering over it: a scene whose cues carry resolvable
  assets is refused with "audio clips require mixer repair #22 before export", and the
  exported audio is silent-but-exact. That is the honest shape.
* Its positive control survived my plant. Freezing production on frame 0 made the pixel
  comparison fail with `max=187, mean=12.48` against its `max ≤ 12 && mean ≤ 1.0` bound —
  so the decoded-vs-reference pixel check genuinely has teeth, which is the property the
  whole acceptance rests on.
* `publish.rs` fsyncs before replacing and uses `ReplaceFileW` for overwrite per
  ADR-0005; a 600-frame run I aborted by deadline left no `.anim_export_tmp_*` and no
  partial destination file.
* FFmpeg stderr is now a bounded 64 KiB ring, and the encoder's stdin gets EOF before
  `wait()`, which is what lets FFmpeg finish a raw-video pipe at all.

## Contract changes (rule: every one needs an ADR — this section is that record)

| Change | Kind | Consumers updated here |
|---|---|---|
| `ExpectedCounts { video_frames, fps, audio: AudioExpectation }` | public API | `execution.rs`, `anim_headless/tests/export_pipeline.rs` |
| `AudioExpectation` enum | new public type | as above |
| `ExportError::FrameRateMismatch`, `UnexpectedAudioStream` | new variants | no exhaustive matches exist |
| `ExportReport.adapter` | new field in printed JSON | gate long-export step parses it |
| `ExportSettings::validate(&document)` now enforces the rate | behaviour | `anim_editor::Session::request_export` (already passed the document) |
| `--fps` optional; short `-f` no longer claimed by two args | CLI surface | gate line unchanged and now correct |
| `anim_render::device::{adapter_rank, prefer_adapter}` | new public helpers | `execution.rs`; the WP00 probe keeps its inline ranking |
| `.gitignore` + `.anim_export_tmp_*/` | repo hygiene | — |

## Evidence

Measured in this slice, in this tree (`fa039fb` + the incoming work + this slice):

* Three regressions written **before** their fixes and run red first, with the predicted
  cause in each message: `export must not depend on the working directory: Error: IO
  error: The system cannot find the path specified. (os error 3)`; the fps-mismatch
  refusal test failing on `!success`; `omitted_fps... assertion left == right failed: fps
  [] produced rate 24000/1001`.
* After the fixes: `cargo test -p anim_headless --test export_pipeline` → **7 passed,
  0 failed, 1 ignored**.
* `cargo test --workspace --locked --no-fail-fast` → **1311 passed, 0 failed, 6 ignored**
  (certified baseline was 1304; the incoming spine added 2, this slice added 5).
* `cargo clippy --workspace --all-targets` → exit 0. `cargo fmt --all` clean.
* Dead surface re-measured, not asserted: 2558 declared / 1093 cross-crate / 1371
  internal-only / **94 orphans**, name set diffed against the scan in both directions
  (empty), `build_ffmpeg_args` pruned. The register's own history block records why the
  previous 2555/1068/1392/95 moved.
* A plant against the *new* verifier, to prove it can fail: see D2 — the same
  `audio_samples: 0` plant that passed silently before is now one of the four typed
  controls in `eight_frame_export_publishes_video_and_exact_pcm`, and
  `silent_export_publishes_one_stream_and_verifies_its_absence` refuses both "PCM
  claimed" and "compressed claimed" against an audio-less container.

## Residuals — what this slice deliberately did NOT close

1. ~~**Long-export timing is unproven in release.**~~ **CLOSED by the certified gate
   run at `22cda40`** (2026-11-19, 01:47:58):
   `+ long export completed (53504 bytes, 600 frames, adapter DiscreteGpu: NVIDIA
   GeForce RTX 3050 A Laptop GPU)`. The release run fits inside the 300-second default
   `--timeout`, while the same command in DEBUG aborted at exactly 300 s having reached
   ~1.5 fps. So the default is now a measured value with a documented failure mode, and
   `-SkipLongExport` has not been passed on a certified run since.
2. ~~**`--audio` with real content is still refused**~~ — **CLOSED by ADR-0025**
   (task #22 fixed the same day): the mixer now normalises, preserves stereo, wraps on a
   checked modulo and contributes silence when a source is exhausted, and the export
   refusal was deleted rather than relaxed. `a_cue_with_a_real_asset_mixes_into_the_-
   container` exports a cue-bearing scene and reads the PCM back from the published
   file, asserting frame 100 is `L=400, R=-300` within ±2 — a value saturation would pin
   to ±32767 and up-mono would make identical.
3. **`--readback-slots` is still not consumed** (task #20). The export path now has a
   real `ReadbackRing` with a hard-coded capacity of 3, which is a better place to hang
   that flag than the determinism runner was, but plumbing it is Slice D.
4. ~~**`write_wav` still ignores `range.start`**~~ — **CLOSED by ADR-0025 D5** (task #21):
   the chunk loop now mixes at `range.start + written_frames`, so writing `[N, N+K)`
   produces the bytes it names instead of `[0, K)`.
5. **The editor cannot export.** `Session::request_export` validates and returns a
   random `JobId`; no job is launched. WP10's export integration is a separate slice, and
   this ADR must not be quoted as if it were done.
6. **`FfmpegTools` version/hash discovery happens inside `validate()`**, so a
   pre-launch check shells out to FFmpeg and hashes an executable. It is how `HEAD`
   behaved and the editor depends on it, but validation performing IO is a design smell
   worth its own refactor with its own ADR.
7. **ProRes pixel tolerance** (`max ≤ 12`, `mean ≤ 1.0`) is still a number the incoming
   test chose. Two runs of my frozen-frame plant produced `max=187` and `max=188`, which
   raised the question "is the export itself unstable?" — and it is not: two fresh
   processes produced byte-identical `.mov` files (`449da85a469b6c92…`), a property now
   asserted by `export_is_reproducible_across_two_fresh_processes`. So the bound only has
   to cover the *reference render*, not encoder drift. What remains open is deriving the
   number itself (or switching the comparison to a lossless codec) rather than leaving a
   12/1.0 pair that nothing explains.
