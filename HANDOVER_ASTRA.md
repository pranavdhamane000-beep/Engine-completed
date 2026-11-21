# HANDOVER — the export spine and what hangs off it

> **2026-11-21**: this document handed off the export spine (2026-11-18). The spine, the whole
> WP23 face line, packaging provenance and WP23 E2a/E2b/E2c + E3 (authored cameras in export) have
> since landed and certified — STATUS.md items 38→49 and ADR-0028…0035 are the live record; the
> §-level claims below are history and §4 is marked superseded. Read it for WHY decisions went the
> way they did, not for what remains.

**For:** an agent working from a checkout of this repository (branch `main`, HEAD `fa039fb`).
**Mission, in order:** (1) build the real end-to-end export path; (2) wire the draw
integrations that make this an animation engine rather than a library collection;
(3) land the four open Tier-3 defect items and spec §44; (4) packaging, the long-export
fixture, publication.

Everything below was measured in this tree on 2026-11-18 unless it is explicitly marked
**UNVERIFIED** — re-measure those before relying on them. If anything here disagrees with
the code, the code is right and this file is the defect.

---

## 0. Read these first (in this order)

| Doc | Why |
|---|---|
| `STATUS.md` → "## Gate log" (last ~6 rows) | What was actually certified, by which run, with which numbers. The rows are long and each one names its own log file. |
| `docs/adr/0023_wp22_tier3_blind_spot_closures.md` | §§6–9: the register discipline, task #13, and task #12 (the determinism runner now measures the engine). Read §9 before quoting ANY determinism digest. |
| `docs/adr/0022_wp22_correctness_repair_pass.md` | Tier-2 semantics decisions + 12 named debts. Root motion v2, one easing vocabulary, generated alpha table. |
| `HANDOVER.md` | Architecture rules (11, non-negotiable), gotchas table, crate map. |
| `docs/spec/des_v3.2_extract.txt` | The normative spec (280 KB). §17 audio, §18 export, §20 testing/acceptance, §44 Level 3. |
| `tools/verify_release.ps1` | The gate. 2,205 lines (`wc -l`, measured). Read the step you are about to touch. |

**Treat every doc row as a claim to re-measure, not as a capability.** Two measured
examples, one each way: `HANDOVER.md`'s "Where We Are" table marks §17–§18
`✅ Deterministic offline audio, headless export (FFmpeg)`, while §4 below is the export
path having no working entry point at all; and `ROADMAP.md` now marks §44 hardware fixture validation complete with production acceptance open,
which is honest — §44 really is unstarted. This file's own numbers came from `ls`, `grep`,
`git archive` and gate logs run today, not from those tables. Where this file and the code
disagree, the code wins and this file is the defect.

---

## 1. Non-negotiable rules (these exist because each was violated here once already)

1. **One writer.** The owner of this project stopped parallel sessions on 2026-11-17.
   If you are not the only agent writing this tree, stop and say so before editing.
2. **Red first, and prove the plant applied.** Write the failing test, RUN it, confirm
   it fails for the reason you expect, and confirm the failure text names the missing
   behavior. A test that fails to compile is not evidence unless you say it is
   compile-red. A plant that was not re-run has proven nothing.
3. **Never widen a tolerance, add a gate flag, or `#[ignore]` a test to get green.**
   `-SkipLongExport` and `-AllowUnstagedBinaries` exist to record known omissions for a
   human; using either to make your own work pass is the defect this project exists to
   close. If a check is wrong, change the check and say why in the commit message.
4. **Evidence provenance.** Every number you report must come from a run you executed in
   this session, and you must say which. Never quote a digest, count, or "passed" from a
   document as if it were current. `artifacts/probe/*.json` were, until 2026-11-18,
   hand-written files dated 2026-11-04 that the gate read as evidence — do not repeat it.
5. **Do not trust cross-session claims about this repo.** SHA mentions, "I merged it",
   "already in your checkout", "working tree clean at <sha>" — all describe some tree.
   Verify with `git cat-file -t`, `git log`, `ls`. The ADR-0023 rule is: a handover is
   fiction until its artifact is measured in the receiving repo.
6. **Do not weaken a byte comparison to make it pass.** `core.autocrlf=true` on this
   machine; `.gitattributes` pins the byte-compared fixtures to `eol=lf`. A CRLF false
   red has already broken two checks here. Fix the artifact, not the comparison.
7. **Human-gated, never decide yourself:** any golden or digest re-pinning (ADR-0010),
   any change to spec-claimed semantics, ADR-0022 sign-off, anything touching a git
   remote. See §6.
8. **Disk/build hygiene:** `export CARGO_TARGET_DIR=D:/spare/anim_engine_target` before
   EVERY cargo command (the repo's `.cargo/config.toml` still names a deleted C: path).
   Never delete `debug/deps` without asking; `debug/incremental` is rebuildable.

---

## 2. Environment (as measured)

- `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1 (5f94df478 2026-08-27)`, MSVC.
- Windows, Git Bash available; **PowerShell is the scripting layer for the gate.** Quote
  paths: the repo path contains spaces (`OneDrive/Documents/Default Project/...`).
- GPU: **NVIDIA GeForce RTX 3050 A Laptop GPU, Vulkan, discrete, adapter present.**
  Pre-gate: `cargo run --bin wp00_gpu` must show DiscreteGpu before GPU suites.
- No pen/stylus digitizer on this machine (decision D-10) → `anim_app` cannot be driven
  interactively and no "editor verified" claim is available to anyone. Do not fake it.
- FFmpeg/ffprobe paths resolve from `config/default.toml` (expected under `D:\ffmpeg\bin`).
- Gate duration: **~7 minutes** for
  `powershell -NoProfile -ExecutionPolicy Bypass -File tools/verify_release.ps1 -SkipLongExport -AllowUnstagedBinaries`;
  longer unflagged. Run it in the background, redirect to a log, then grep the log — do
  not read a whole build stream.
- There is no unit test that can substitute for the gate; the gate is the deliverable.

---

## 3. Certified baseline — do not move these without saying so in the commit

From the most recent full gate (`94e4aad`, log `D:/spare/logs/full_gate_94e4aad_audio.log`,
banner `GATE PASSED WITH 2 SKIPPED CHECK(S)`, exit 0):

- `test suite (debug) green: 1304`; `test suite (release) green: 1304`.
- `fault suites (test-faults) green: 22`; `anim_audio (preview-audio) green: 18`
  (= 4 lib + 7 offline + 7 preview).
- GPU: `golden 8 passed / 0 failed`, `smoke 2`, `post_wiring 8`,
  `extract_pipeline_truth 4`, `gpu_adapter_gate 3`, `motion_edge_renorm 1` — 6 suites,
  26 checks. **Zero golden movement is the standing expectation.**
- `clippy --workspace --all-targets`: **47 warnings == the frozen ceiling**
  (`tools/clippy_warning_ceiling.txt`), 0 errors. Raising it needs an ADR entry.
- Dead surface: **95 orphans / 2555 declared / 1068 consumed cross-crate / 1392
  internal-only** (`tools/orphan_exports.txt`; its header four numbers are enforced by
  the gate, so regenerate the header with `-DeadSurfaceReport` rather than editing it).
- `tools/weak_assertions.txt` 71 across 12 crates · `tools/allow_suppressions.txt` 14
  across 7 files · both ratchet **in both directions** (a number that goes DOWN and is
  not re-measured also fails the gate).
- Bin targets: 11, of which **3 are built but never run** — `anim_app`, `budget_report`,
  `export` (`tools/bin_target_allowlist.txt`).
- Lib crates with **zero dependents**: `anim_camera`, `anim_combat`
  (`tools/unlinked_crates_allowed.txt` — the gate fails if one gains a dependent and the
  entry is not removed deliberately).
- §20.7 determinism (pinned in `crates/anim_headless/tests/determinism.rs`): document
  `56b867728e31809b83a8a35dd58f9f50ddbf54b665895693b35a287ed162c03f`, 10,000 frames =
  20,000,000 sample frames at 48000/24, cadence 120 ticks, 4 scheduled event occurrences,
  scene measures 4 nodes / 4 tracks / 2 events, plus four `PINNED_TEST_A_96` digests.
  **`pcm_hash` is currently a digest of digital silence plus plan shape** (see #22 below),
  and `--readback-slots` is echoed, not consumed (`cli.rs:314` sets
  `"readback_exercised": false`).

---

## 4. TASK 1 — the export spine (the actual work)

**SUPERSEDED 2026-11-19 — read this before the table below.** This section described the
tree at `fa039fb` and is no longer true. An agent worked from this brief, built the
chain, and the result was reviewed with plants, hardened and certified in `7dd1178` /
`22cda40` (ADR-0024, plus the `WP23 Task 1` row in `STATUS.md`'s gate log). What exists
now: `anim_headless export` loads the document, steps `anim_sim`, evaluates
`anim_scene`, renders through `anim_render::render_scene`, reads the texture back, pipes
rawvideo into FFmpeg, mixes via `OfflineRenderer`, muxes, ffprobe-verifies and publishes
atomically; the release gate runs 600 frames of it and prints
`long export completed (53504 bytes, 600 frames, adapter DiscreteGpu: …)` with no
`-SkipLongExport` passed.

What is STILL owed, and is the real successor to this brief: the editor cannot export
(`Session::request_export` returns a random `JobId` and launches nothing); real audio
cues are refused pending task #22 (the mixer indexes interleaved samples as frames AND
feeds raw i16 magnitudes into an accumulator that clamps to [-1,1], so it both overruns
and saturates); `--readback-slots` still has no consumer (#20); `write_wav` still
ignores `range.start` (#21); the ProRes pixel bound (`max<=12, mean<=1.0`) is still an
unexplained pair of numbers, though export reproducibility is now a measured property
(two fresh processes produce `.mov` files with identical sha256) rather than a hope; and
Spec §44 Level 3 has since received fixture and hardware validation. Production acceptance remains open; see `docs/production/level-3-capability-matrix.md`.

The rest of this section is kept as the record of what was found, because *how* the stub
was discovered is the reusable part.

**State as measured 2026-11-18 (now superseded): no code path in this repository turned a
project file into a video.** Every layer existed and was individually tested; nothing
chained them.

The stubs, with line numbers:

| Site | What it does today |
|---|---|
| `crates/anim_headless/src/cli.rs:130` `run_export(_project, ...)` | The project path parameter is **unused** (prefixed `_`). Parses/validates 6 flag groups, builds `ExportSettings`, prints `Export settings validated successfully` (:179), returns `Ok(())`. **Writes no file.** |
| `crates/anim_export/src/pipeline.rs:55` `ExportPipeline::execute()` | **Zero call sites anywhere** in the workspace (`ExportJob`/`ExportPipeline` appear only in `lib.rs:23` and their own definition). |
| `pipeline.rs:152` `prepare_simulation` | `let _first_frame = ...; Ok(())`. |
| `pipeline.rs:158` `render_audio` | Comment "handled by OfflineRenderer in the full pipeline", then `Ok(())`. |
| `pipeline.rs:166` `start_encoder` | `Ok(())`. |
| `pipeline.rs:171` `render_and_encode` | Loops `0..total_frames` calling `check()` and `on_progress()`. Renders nothing. |
| `pipeline.rs:183` `finalize_encoder`, `:187` `mux` | `Ok(())`. |
| `pipeline.rs:191` `verify_output` | Real — calls `verify::verify_output` + ffprobe. It would fail today, because there is no output. |
| `crates/anim_export/src/ffmpeg.rs:32` `spawn_ffmpeg` | Real, `pub`, **zero callers** outside its own file. `rawvideo`/`libx264rgb`/`stdin()` appear in this one file and nowhere else in the tree. |
| `render_scene(` | 1 non-test caller (`crates/anim_headless/src/budget_report.rs`) + 20 test call sites. |
| `download_texture` / `unpad_rows` | **Zero callers outside `anim_render`** — the framebuffer never leaves the GPU in any product path. |
| `OfflineRenderer` | **Zero callers anywhere.** |
| `crates/anim_export/Cargo.toml` | Declares `anim_audio`; `grep "anim_audio::" crates/anim_export/src` → 0 hits. `FILE_INDEX.md` claims a `src/write_wav.rs` that does not exist (corrected 2026-11-18). |

**The chain to build** (the stub's own comments number these: spec §18.5 steps 4–8, with
encode/mux/verify under §18.6, §18.7 and §18.9):
`project.anim.json` → `anim_project::load_document` → per-frame
`anim_scene::evaluate_frame` + `anim_sim::step_once`/`SimulationContext` → draw list →
`anim_render::render_scene` → `download_texture` + `unpad_rows` (256-byte padded rows) →
`rawvideo` into FFmpeg stdin (`spawn_ffmpeg`) → `anim_audio::OfflineRenderer` +
`compile_plan`/`mix_range` → `write_wav` → mux → `verify::verify_output` via ffprobe →
atomic publish (`anim_export::publish`, `anim_core::atomic_replace` / ReplaceFileW).

**Definition of done — one artifact, and it must fail before it passes:**

> An 8-frame export of `benchmarks/scenes/test_a/project.anim.json` (or a scene you add
> for the purpose) written by `anim_headless export`, then **decoded back** with ffprobe,
> where the decoded frame bytes are compared against the rendered frames, the container
> has 1 video + 1 audio stream, and the audio sample count equals
> `frames × rate_num / rate_den × sample_rate` exactly.

Sequence:
1. Write that test first. It must fail with "produced no output file" — that failure is
   your red, and it is the proof the test is wired to the binary and not to a stub.
2. Replace `run_export`'s print-only body with a real call into `ExportPipeline` (or
   delete `ExportPipeline` and write the pipeline honestly — say which you did and why).
3. Wire readback: `download_texture` + `unpad_rows` → contiguous RGB24 per frame. Do not
   re-pad by hand.
4. Wire audio through `OfflineRenderer` + `write_wav`. **Note #22 below — the mixer
   panics on a non-empty plan, so a scene with real audio cues cannot be exported until
   that is fixed.** For the spine's first landing, use a silent plan and say so; do not
   paper over the mixer.
5. Mux + ffprobe-verify + atomic publish; then add the `long_export` fixture and remove
   `-SkipLongExport` from your own runs.
6. Re-run the full gate twice (debug+release already covered by it) and paste the banner
   line into your report verbatim.

**Why this is the highest-value work:** `tools/verify_release.ps1:2155` already contains
the check `long export exited 0 but produced no output file`. The moment the missing
fixture (`benchmarks/scenes/long_export/long_export_project.anim.json`, directory does not
exist) is added, the gate will **fail** — correctly. `-SkipLongExport` is currently
masking a stub, not a formality.

---

## 5. TASKS 2–4

**Task 2 — draw integrations** (each is a feature pass, not a repair; pixel consequences):

| Integration | Measured state |
|---|---|
| Face → render | **0** face-draw references in `crates/anim_render/src`: a case-insensitive grep for `face` returns 21 hits and every one is inside the word `surface` (`SurfaceLost`, surface presentation, …), and `anim_character` is not even listed in `anim_render/Cargo.toml`. WP19's authored data, commands and solver exist and are tested; nothing draws them. |
| `anim_camera` → product | Zero dependents. Choreography (`ARC_PAN`, `CRANE`, `WHIP_PAN`, `RACK_FOCUS`, `HANDHELD`, `ADAPTIVE_FRAMING`) is reachable only from its own truth tests. Consumer would be `anim_app`'s camera panel or `anim_render`'s cinematic pass. |
| `anim_combat` → product | Zero dependents. `anim_actions` carries its own separate combat-event path, so consuming combat here is a real design decision, not plumbing. |
| VFX arena GPU upload | **UNVERIFIED.** `anim_vfx` IS linked: `anim_render/Cargo.toml` depends on it and `crates/anim_render/src` has 32 `anim_vfx::` sites. The arena is `crates/anim_render/src/gpu_arena.rs` (top level, NOT `passes/gpu_arena.rs` — `HANDOVER.md:310` groups it wrongly; verified by `ls crates/anim_render/src/passes`, which has 10 files and no arena). The claimed remaining gap is buffer upload + pipeline draw inside `MAIN_PASS_SEQUENCE`; `passes/{particles,secondary,stylized}.rs` all reference the arena. Read them before repeating that claim. |
| Mechanic preview overlay | Measured, and a handover bullet in `HANDOVER.md` oversells it either way, so here is the state: `crates/anim_editor/src/overlays/mechanic_preview.rs` DOES consume production types (`use anim_actions::types::{ActionPhase, ActionPhaseLeg, BakeResult, RootKey}` at :7), and it is declared + re-exported (`overlays/mod.rs:5`, `lib.rs:29`) — but `MechanicPreview` is constructed in exactly one place outside its own `impl`: its own module test at :118. Nothing in `anim_app`, `anim_render` or the egui layer builds or draws it, and `crates/anim_editor/tests/` has no preview file. So the owed half of that row is the DRAW, not the data model. |

**Task 3 — the four open Tier-3 items:**

- **#22 (needs the human's go — it moves `pcm_hash`).** `crates/anim_audio/src/mix.rs:113`
  `let out_idx = offset_in_output + i * 2;` walks INTERLEAVED samples while treating `i`
  as a frame index, then touches `out_idx` and `out_idx + 1`, so the first non-empty clip
  overruns the accumulator. Measured panic: `index out of bounds: the len is 2048 but the
  index is 2048`. The same lines up-mono an already-stereo sample. Pinned by
  `mix_range_cannot_mix_a_non_empty_plan_yet` in `crates/anim_audio/tests/offline.rs`
  (its message tells the fixer to delete it and un-ignore four properties:
  `chunk_size_invariance`, `chunked_output_matches_one_shot`, `exact_fades_and_loops`,
  `range_offset_is_absolute`). Also note `plan.rs` hard-codes `looped = false` — the fade
  and loop properties are unexercised, not passing.
- **#21** `crates/anim_audio/src/wav.rs:51` chunk loop always starts at
  `SampleOffset(written_frames)` from 0, ignoring the requested range start. Currently
  unreachable behind #22. Land it with #22.
- **#20** `--readback-slots` is echoed, never consumed (`cli.rs:314`). Either give it a
  real typed consumer (the only ring needs `&wgpu::Device`, and production has no typed
  no-adapter refusal — that is why it was left honest rather than faked) or formally
  descope the §20.7 slot-equivalence claim in the spec's language. Do not invent a CPU
  fake to make the flag look used.
- **#14** Tests B/C/E carry `SceneContent::NotSynthesized`
  (`crates/anim_test_support/src/scenes.rs:327/345/381`) and their waiver rows stay; the
  §20.7 runner refuses those three scenes by name. Hand/face rigging, prop sockets and
  2.5D layers are WP12+ art systems. Matching three counters with anonymous nodes would
  produce a fake acceptance scene — that is explicitly the wrong fix.

**Task 4 — spec §44 (WP22 Level 3) + delivery.** At the time of this handoff §44 was **not started**: `MISSING` for
`docs/production/`, `config/production_envelopes.json`,
`crates/anim_test_support/src/{level3,scene_budget,performance_telemetry}.rs`,
`tests/production/`, and `benchmarks/scenes/level3_*` (that directory holds only
`test_a`…`test_e`). Then packaging (`anim_headless.exe`, `anim_app.exe`, `ffmpeg.exe`,
`ffprobe.exe` unstaged), the long-export fixture (only worth adding after Task 1), and
publication.

---

## 6. Stop and ask the human before doing any of these

1. Re-pinning or accepting ANY digest/golden movement — including #22, which moves
   `pcm_hash` by design. He approved the last re-baseline explicitly ("approve the
   re-baseline") and it was a decision, not a step.
2. Changing what a spec section claims (e.g. descoping §20.7 readback equivalence),
   editing `tools/clippy_warning_ceiling.txt` upward, or any register ceiling.
3. Anything touching a git remote. The configured GitHub remote is **off-limits and
   empty of this work** (`origin` holds only `758369b refs/heads/main`; nothing from
   WP21/22 was ever published). The owner is creating a new repo; the current instruction
   is a ONE-TIME read-only allowance for `git fetch`/`git ls-remote`, nothing more.
4. Deleting or renaming public API, or removing an allowlist entry as a shortcut.
5. Long/destructive disk operations (the 37 GB C: cache purge happened only with explicit
   approval).

---

## 7. Reporting format expected of you

- One commit per slice, message saying **what changed, why, and what measured evidence
  proves it** — including any claim of your own that a run disproved, corrected in place.
- After a slice: append a row to `STATUS.md` "## Gate log" citing the commit sha, the
  start timestamp taken from log line 1, the exit code **captured from the run**, the log
  path under `D:/spare/logs/`, and the banner quoted verbatim. Record failed runs too,
  with their cause — they are how the next reader avoids the same trap.
- Fingerprint the tree before and after every gate run (`git status --porcelain` empty,
  plus `sha256sum` of files you touched). Never edit source while a gate is running: the
  run will compile your plant and report a spurious red.
- If you cannot run something (no pen, no adapter, a feature-gated suite), say that it is
  unexercised and what remains owed. A claim you cannot measure is a TODO, not a result.

## 8. Gotchas that cost hours here (condensed from `HANDOVER.md`)

- `Rational` is **seconds**, never a frame count. Frames→time conversion happens once, at
  the stamp. Getting this wrong hid 24× timing bugs and made two different scenes hash
  identically.
- `Rational::new` reduces by GCD; overflow fixtures need a prime denominator and a
  ≥2^120 numerator difference — then verify the red.
- `serde_json` f64 round-trip is 1-ULP lossy; assert exact times + ULP on values.
- Derived `Default` on a versioned schema section sets `version: 0` and fails validation —
  hand-write `Default` calling `new()`.
- Derived `Ord` on `Vec<T>` gives id-order, not time-order; sort by the real key.
- Multi-item moves that rewrite times must pair payloads **by index**, never re-find by
  the rewritten time.
- `f64::to_bits()` sorts negatives reversed; use a sortable-bit mapping.
- Same enum NAME ≠ same FUNCTION (camera `EaseInOut` was not canonical `Smooth`); one
  `apply_easing`, and a reconciliation test driving both evaluators at the same fraction.
- Validate the AUTHORED value at first consumption; laundering at intake then policing the
  laundered value hides bugs.
- A golden built from hand-crafted inputs can prove a pass works while production never
  reaches it — drive proofs through `extract_frame`/real entry points.
- A prediction about goldens ("this WILL move G5") is a claim until the suite runs.
- `assert!(x.is_ok())` is a weak assertion; the register counts 71 and refuses new ones.
  Assert the typed variant.
- PowerShell: bash double quotes eat `$vars`; the CLI wraps commands in single quotes so
  apostrophes in prose terminate them; `.Replace()` with backticks corrupts files. Prefer
  the edit tool, and write file paths with forward slashes in PowerShell strings to avoid
  escape damage (a `\f` already injected a form-feed byte into `HANDOVER.md`).
- `cargo` output is long; log to a file and grep the banner/step lines. Never summarize a
  build stream from memory.


