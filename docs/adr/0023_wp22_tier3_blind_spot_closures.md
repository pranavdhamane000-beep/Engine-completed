# ADR-023: WP22 Tier 3 Correctness Repair Pass — Blind-Spot Closures

**Date**: 2026-11-17
**Status**: Accepted — Tier 3 CLOSED 2026-11-18 at 1708c73; final spec §20.12 gate: PASSED WITH 2 SKIPPED CHECKS (long export; packaging binaries not staged)
**Supersedes**: — (completes ADR-0022's "Tier 3 awaits approval" handoff; amends the register claims inside its own scope)
**Related**: ADR-0022 (Tier 2, engine semantics), ADR-0021 (Tier 1, WP21 tools), ADR-0010 (G5 goldens), ADR-0002/0003 (adapter rule), ADR-0009 (sim checkpoints)

---

## Context

Tier 2 repaired what the suite could see. Tier 3 asked the adjacent question:
**what does a green suite certify that nobody measured?** The user's decision
for this tier was *verification-only* — close blind spots with checks and
registers, implement no features. Every item below is therefore a defect class
where the gates reported health without measuring it, paired with the check
that now catches it. All numbers in this ADR are copied from the measured
ledger of 2026-11-17 at commit `3d034d8` (branch main); where an earlier file
or commit stated a different number, it was re-measured and the correction is
recorded here and in the register file itself.

## The defect classes and the checks that catch them

### 1. Prose can move a count — `Remove-RustProse`

The weak-assertion scan counted a **doc comment** as an assertion: an ad-hoc
sweep said 71 sites, the then-gate said 72, and the note claimed "the rule,
not the earlier number, is what the gate enforces". Both numbers were the same
rule measured twice — the 72nd "site" was prose, my own doc comment at
`crates/anim_camera/tests/planner_surface.rs:62` quoting
`assert!(result.is_ok())` to explain what it replaced. Prose is not an
assertion. **Check**: `Remove-RustProse` (tools/verify_release.ps1) strips
comments and string contents before any count-based scan; self-test control
9f plants prose next to a real attribute and requires the count NOT to move,
paired with the real-attribute control that proves the scan is not simply
disabled. The honest total is **71 weak assertions across 12 crates**
(tools/weak_assertions.txt, re-measured 2026-11-17).

### 2. A register with no enforcing check

A register file nothing reads is décor: it records a ceiling nobody enforces
and rots. **Check**: every register under `tools/` now has an enforcing gate
that fails on growth **and** (ratchet) on shrinkage — `Test-DeadSurface`
(orphan_exports.txt), `Test-AllowSuppressions` (allow_suppressions.txt),
`Test-WeakAssertions` (weak_assertions.txt), `Test-ClippyCeiling`
(clippy_warning_ceiling.txt = **47**), `Test-CrateLinkage`
(unlinked_crates_allowed.txt), plus `Test-BinTargetCoverage` and
`Test-ReferencedDataFiles`. A register may only shrink deliberately.

### 3. A control that cannot distinguish "the rule did not match" from "the register is honest"

Self-test controls **9e and 9f both had this bug**: a control that only plants
a violation proves the gate CAN fail, not that the measured count equals the
register. A gate whose baseline scan silently returns nothing passes its own
"must fail" control while certifying a vacuous number. **Check**: the controls
are now **paired** — one plants a violation (must fail), one proves the
baseline scan produces exactly the register's numbers from code-only text
(must pass) — and a control that cannot fail both ways is rewritten. The
planted-violation controls additionally distinguish *why* they failed (control
9f reports "a // comment quoting #[allow(dead_code)] moved the site count" vs
"the real attribute next to it proves the scan is not disabled").
`verify_release.ps1 -SelfTest` (run 2026-11-17) reports every control fired
and the real-tree registers in step.

### 4. A text-pinned checker broken by line endings — `normalize_newlines` + the paired non-vacuity control

`crates/anim_render/tests/wgsl_layout.rs` parses raw `include_str!` text; a
single CRLF-converting editor write broke its exact-string control ("the
synthetic reorder did not apply"). The defect is not the editor — it is a
checker whose verdict depends on an accident of the writing tool. **Check**:
every parsed source passes through `normalize_newlines`, and the new test
`line_endings_cannot_change_a_layout_verdict` proves the layout verdict is
identical under LF, CRLF and CR-only — with a paired **non-vacuity control**:
if the helper is deleted, the test fails rather than silently reverting to the
line-ending-sensitive checker.

### 5. Schemas deleted as unenforced

`schemas/*.schema.json` had already drifted — `project_v1.schema.json` pinned
`"schema_version": { "const": 1 }` while `anim_project/src/document.rs` emits
`PROJECT_SCHEMA_VERSION = 2`, and `additionalProperties: false` meant no real
v2 document could validate — and **nothing read them**. Unenforced copies of
the contract are drift waiting to be re-checked-out. **Check**: the files were
deleted and `Test-NoSchemaDirectory` pins the ABSENCE: the directory must not
return, and no source, tool or config file may name `schemas/` (the gate file
itself excepted). The Rust types in `anim_project`/`anim_commands` ARE the
contract.

### 6. `MAX_SCENE_Z` derived, not copied

`graph::MAX_SCENE_Z` is the *derivation* `PARTICLE_LAYER_ORDER / LAYER_QUANTUM`
(not a restated literal) — but the first drift guard written around it used a
tolerance `(derived − MAX_SCENE_Z).abs() < 1.0`, which was **wider than the
failure it existed to catch**: a wrong constant could move by almost a full
unit and still pass. T3.10 tightened the guard to exact derivation equality
plus boundary behavior: `z == MAX_SCENE_Z` extracts, `MAX_SCENE_Z + 1.0` is a
typed `ZOutOfRange` refusal (draw_list tests).

### 7. Checkpoint version fields invisible to the hash

`capture_checkpoint` records `SIMULATION_INPUT_VERSION` and
`SIM_ALGORITHM_VERSION` (`anim_sim/src/checkpoint.rs:172-173`), but
`restore_checkpoint` only calls `verify_checkpoint`, whose hash is computed
over the evolving STATE payload and **deliberately excludes the envelope**
(`checkpoint.rs:191-194`). So the field that commit `85fea7b` (T2.9) bumped
1 → 2 with the stated justification "old captures must not masquerade as
new-semantics ones" was **unread by anything** — the protection the bump
claimed did not exist. **Check**: `crates/anim_sim/tests/checkpoint_versions.rs`
— a capture stamped with a stale algorithm version is REFUSED typed by
`restore_checkpoint`, and the hash-invisibility itself is pinned
(`version_fields_are_invisible_to_the_checkpoint_hash`) so the guarantee is
enforced at the API boundary. Disclosed honestly: `Checkpoint` is never
persisted in this repo today (in-process `CheckpointCache` only), so this is a
missing reader on a documented guarantee, not live data loss.

### 8. The GPU adapter gate

Two failures in one place: the release gate checked the GPU adapter **after
both test suites had already run** (step 9), and the GPU tests passed by
SKIP on an adapterless box — a green "gate" could be reported from an Intel
fallback without any suite ever touching the dGPU. **Check**: the adapter
pre-gate (`Invoke-AdapterPreGate`) now runs BEFORE the suites, and
`crates/anim_render/tests/gpu_adapter_gate.rs` with
`tests/support/gpu_device.rs` make a missing adapter a **FAILURE** (with the
test's own positive and negative controls), so an adapterless machine can no
longer produce a green GPU suite — the pre-gate becomes diagnostic and
machine-recording rather than the only line of defense.

### 9. Unlinked crates

ADR-0022 item 25 deleted `crates/anim_anim_core`: tracked in git, in NO
workspace member, invisible to every gate. Tier 3 found the same defect one
level up: a lib member **inside** the workspace with **zero dependents** is
compiled, clippy-checked and tested by `cargo test --workspace` — healthy in
every number the project reports — while no product path can ever reach its
code. **Check**: `Test-CrateLinkage` fails on any lib member with zero
dependents not listed in `tools/unlinked_crates_allowed.txt`, and fails on any
listed entry that HAS gained a dependent (the exception must be removed
deliberately). Registered: `anim_camera` (choreography library, tested,
consumed by no member) and `anim_combat` (mechanics library, tested, consumed
by no member) — verification-only decision, each entry carries a revisit
condition; wiring them in is feature integration above a repair tier.

## Constructions closed (test evidence)

* **T3.8** — property names had two homes and **thirteen** version constants
  had no reader; both closed with guards, and the stricter guard found 3 more
  than the original measurement did (`41a8e3a`).
* **T3.9** — the Rust↔WGSL layout mirrors were checked by SIZE, in one case,
  in a comment that was wrong — the four VFX shaders declared `CameraBlock`
  as "128 bytes" while the parsed struct is **112 bytes** and no Rust type of
  that shape exists (`f02dfd3`); replaced by 10 measured layout tests
  (naga-parsed spans/offsets vs `size_of!`/`offset_of!`).
* **T3.11** (merged from branch `tier3-wgsl`, commit `151cd10`, merge
  `c8ef6b1`, review-fix `3d034d8`) — the layouts became single-source **by
  construction**: `anim_render::device::wgsl_source` composes GENERATED
  layout blocks (members ordered by measured `offset_of!`, printed offsets
  measured, loud refusals on unrepresentable layouts) over the five MAIN-pass
  shader files' hand-typed blocks **at module creation**, so the GPU consumes
  generated text; `tests/wgsl_generated_layout.rs` (17 tests) verifies the
  REAL composed source including failure controls. The frozen oracle
  `tests/wgsl_layout.rs` WAS edited in the review-fix `3d034d8`: the T3.11
  merge had made one of its 10 controls CRLF-blind (a `\n`-pinned reorder
  pattern no longer matched `scene.wgsl` once `core.autocrlf` delivered it with
  CRLF), so `normalize_newlines` was added inside `parse` and
  `line_endings_cannot_change_a_layout_verdict` was added — **11/11 green**, with
  a paired non-vacuity control that asserts the LF-pinned pattern does NOT match
  raw CRLF text, so deleting the normalizer fails the test rather than inerting it.
* **T3.asserts p1** (`611a584`) — the assertion-strength registers and the
  planner-surface work: `ActionAwareCameraPlanner`'s IMPLEMENTED methods
  (`set_override`/`clear_override`) had **zero test references workspace-wide**
  while its UNIMPLEMENTED methods (typed `Err(Unsupported)`) had the only
  ones — the suite documented the absence of a feature and left the presence
  of one unprotected. `crates/anim_camera/tests/planner_surface.rs` (+6 tests)
  adds structural positive controls on the implemented surface and a ledger
  of the unimplemented surface that fails the moment one starts succeeding.

## The registers (all regenerated from measurement, never hand-typed)

Measured 2026-11-17 at commit `3d034d8`:

| Register | Measured content |
|---|---|
| `tools/orphan_exports.txt` | **97** orphans / **2549** declared pub items / **1044** consumed cross-crate / **1408** internal-only. ALL FOUR are now compared against the scan by `Test-DeadSurface`, not just the orphan NAMES: the register's header advertised 2526/1036/1393 up to the T3.11 merge, which moved them, and only the orphan set was checked, so three of its four figures were prose that nothing could age. Largest clusters: anim_character 17, anim_actions 13, anim_export 9, anim_combat 8, anim_camera 7 (the last two additionally unlinked at crate level — a symptom, not the disease). Comment-lenient scan **deliberately** (ratchet to review, never an auto-deletion list); the dead-code/weak-assertion scans strip prose, this one does not, and the file records why. |
| `tools/allow_suppressions.txt` | **14** `#[allow(dead_code)]`/`#[allow(unused*)]` sites across **7** files; anim_render owns 12, `passes/mod.rs` (7) the largest cluster (deliberate not-yet-wired surface, WP07+). |
| `tools/weak_assertions.txt` | **71** `assert!(…is_ok())` sites across **12** crates. `is_err()` refusal assertions are NOT ratcheted (**132** lines) — for the deliberately-unimplemented APIs the refusal is the specified behavior (typed-variant tightening is named debt below). |
| `tools/clippy_warning_ceiling.txt` | **47** — the frozen ceiling, unchanged. |

**The clippy-ceiling rule, recorded as the rule**: the first draft of a new
doc comment in this pass added **7** "doc list item without indentation"
warnings (54 total against the 47 ceiling). The comments were rewritten; the
ceiling was **NOT raised**. A formatting lapse in a comment is fixed in the
comment — the ceiling absorbs no new warnings, ever; raising it requires an
ADR naming the accepted warnings.

## Corrected claims (ledger honesty, this pass correcting earlier text)

1. **"No remote exists" (STATUS.md Tier 2 row; HANDOVER.md) — FALSE.**
   True statement: a remote
   (`https://github.com/pranavdhamane000-beep/engine-open-co.git`) **EXISTS**
   and is **NOT used by this session**; nothing here was pushed by it; local
   `refs/remotes/origin/main` still reads `758369b` (2026-11-10) while local
   `main` is **54 ahead / 0 behind**. The deliverable rule ("the pass stops at
   report") is unchanged — the remote simply exists and is unused here.
2. **Anything calling the Rust↔WGSL layout mirrors the GPU's input — FALSE
   since `151cd10`.** True statement: the hand-typed blocks in the five
   MAIN-pass shader files are inert **MIRROR PIN** text;
   `device.rs::wgsl_source::compose()` substitutes the GENERATED layout
   blocks over them at module creation, so the GPU consumes generated text
   and the frozen oracle (`tests/wgsl_layout.rs`) still parses the raw file.
   The mirrors remain on disk only because removing them requires editing the
   frozen oracle's parse helper — named debt below.
3. **Anything claiming Tier 3 changed a golden digest — FALSE.** True
   statement: **zero golden movement** — the G5 golden suite (8/8) and GPU
   smoke (2/2) ran live on the RTX 3050 A (Vulkan) at the final state, and no
   digest or pixel assertion moved at any step of the pass.

## Named debt (left open ON PURPOSE, with reasons)

1. **The four VFX shaders' 112-byte `CameraBlock`** (`particle_billboard`,
   `chain_ribbon`, `shockwave`, `speed_lines`: view_proj@0, extra@64,
   extra2@80, extra3@96) has **no Rust producer**, is not in
   `MAIN_PASS_SEQUENCE`, and its shape is a pending decision tied to the
   deferred VFX GPU-upload work. The T3.9 tests measure it as-is; generating
   it would fabricate a producer for a shape nobody chose.
2. **`is_err()` typed-variant tightening**: 132 refusal assertions verify
   "some Err" rather than WHICH variant. The refusal sites that need
   variant-pinning are exactly the deliberately-unimplemented APIs
   (`Unsupported`); tightening is a mechanical sweep deferred from this
   verification-only tier.
3. **Removing the inert mirror text** from the five MAIN-pass shader files
   requires a **human-approved edit to the frozen oracle's parser**
   (`tests/wgsl_layout.rs` extraction helpers), which this pass did not
   touch. Until then the mirrors are dead text the GPU never reads.
4. **Unlinked crates** `anim_camera`/`anim_combat`: wiring either into the
   product is a feature-integration change with its own pixel/timeline
   consequences (ADR-0022's "wire or document" rule puts it above a repair
   tier).

## Decisions

**D1 — Verification-only scope** (user decision for this tier): checks,
registers and proofs, no feature work. The planner surface test states this
in its own header — the unimplemented methods stay unimplemented and the new
ledger fails if one starts succeeding.

**D2 — Registers ratchet in BOTH directions**: more than recorded fails,
fewer than recorded also fails (lower the number). A ratchet that only grows
is a ceiling; one that also punishes slack keeps cleanup immediate.

**D3 — Prose-stripping is per-scan, documented in the register it changes**:
count-based code scans (allow_suppressions, weak_assertions) strip prose;
the orphan-exports scan keeps counting comment mentions ON PURPOSE, because
making it code-only can only ADD false orphans, and the file says so.

**D4 — WGSL single-sourcing by substitution, not prepend-and-delete**: the
frozen oracle parses raw file text, so the files keep parseable mirrors and
module creation substitutes generated text over them. Editing the oracle to
enable the clean prepend design is reserved to a human (debt #3).

**D5 — A missing GPU adapter is a failure, not a skip**: the adapter gate is
part of the suite itself, so "green" can never again mean "never ran".

## Gate (final, measured 2026-11-17 at commit `3d034d8`, branch main)

* `cargo fmt --all -- --check`: clean.
* `cargo clippy --workspace --all-targets`: **0 errors, 47 warnings** —
  exactly the frozen ceiling (tools/clippy_warning_ceiling.txt).
* `cargo test --workspace --locked`: **1260 passed, 0 failed**
  = 1253 at base `e45029c` (which ALREADY counted the 17 merged
  `crates/anim_render/tests/wgsl_generated_layout.rs` tests) + 6
  `crates/anim_camera/tests/planner_surface.rs` + 1
  `crates/anim_render/tests/wgsl_layout.rs::line_endings_cannot_change_a_layout_verdict`.
* GPU suites, live on RTX 3050 A: `--test golden` **8/8**, `--test smoke`
  **2/2**, zero digest movement.
* `tools/verify_release.ps1 -SelfTest`: every control fired; real-tree
  registers in step.

History: `611a584` (T3.asserts p1) → `c8ef6b1` (T3.11 merge) → `3d034d8`
(T3.11 review-fix) → `446913b` (docs corrections + the register-header
enforcement, current `main`). Off-machine backup:
`D:\spare\backup\anim_engine-20261117-446913b.bundle` (verified, complete
history, `refs/heads/main` + `refs/heads/tier3-wgsl`).

## 6. Session topology, and the handover rule this tier bought with a lost deliverable

Tier 3 ran with up to three concurrent writers (this session + a `tier3-wgsl`
session + a cheap docs session). On 2026-11-17 the user stopped the
arrangement: **one writer, one checkout, branch `main`.** What that produced is
the most instructive measurement of the whole tier, because it is the same
defect class this ADR exists to close — a claim that no artifact backs — aimed
at the process instead of the code.

Two concurrent outputs really are in this repository:
* **T3.11** — `151cd10`, merged `c8ef6b1`, review-fixed `3d034d8` (verified by
  reading `git cat-file`, running the generator's own 17 tests, and finding the
  control its merge had broken);
* **the docs prose** — which arrived in this working tree as uncommitted
  `M`/`??` writes and was committed at `446913b` AFTER three of its claims were
  corrected (a stale register trio, "the frozen oracle untouched", and a test
  decomposition that double-counted 17 tests).

Everything else those sessions reported is **absent here**, and each absence was
measured, not assumed:

| Claim | Measurement in this repo |
| --- | --- |
| commits `8a311cc`, `15511d9`, `5e2b92c`, `b77206c`, `1a489b5`, `2c3263c`, `b5d6135`, `e9d4761` | `git cat-file -t` → `Not a valid object name` for every one |
| "pushed `main` + `tier3-wgsl` to origin", "already visible in your checkout", "Everything up-to-date" | `git ls-remote --heads origin` → **one** ref: `758369b refs/heads/main`. No `tier3-wgsl` exists remotely; `git fetch` answered `couldn't find remote ref`. Nothing from WP21/WP22 has ever been published |
| handover bundle `D:\spare\backup\from_wgsl-8a311cc.bundle` | not on this disk (`find` over `D:` → nothing); the only bundles here are the four this session made |
| the `tier3-wgsl` worktree holds their later work | `git worktree list` → `D:/spare/wt_wgsl` clean at `151cd10`; no `golden_pipeline.rs` / `golden_committed.rs` / `support/golden_helpers.rs` on disk |
| "100-orphan register", "102 orphans", "74 weak assertions", "10/10 oracle controls", "1277/1280/1303 tests" | registers here read **97** orphans / **71** weak assertions, the oracle has **11** controls, and `cargo test --workspace --locked` = **1260 passed / 0 failed** — each re-run in this tree |

The sessions share **path names, not filesystems** — including the agent memory
store, which is why two sessions could edit "the same" `MEMORY.md` and both
statements survive locally. Consequently **T3.goldens is OPEN**, not delivered,
and the user owes no golden-digest approval for the three families another
environment reported pinning (`a64e125c…`, `b4071f44…`, `6b55d943…` are not
artifacts of this repo).

**Rule adopted for every future tier, at process level:** *a handover is fiction
until its artifact is measured in the receiving repository* — `git cat-file -t
<sha>`, `ls` the bundle, `git worktree list`, `git ls-remote`, then a fresh
run of the gate whose numbers are being quoted. A SHA in a message, "I merged",
"working tree clean at <your own newest commit>", and a pasted test summary are
all claims about SOME tree. This is the tier's own lesson — a checker that
cannot fail is worse than none — applied to the people doing the checking, and
it is recorded here precisely because the tier lost a deliverable to it rather
than catching it in advance.

## 7. What the goldens pass found once it looked at the acceptance fixtures

T3.goldens was the last item, and it produced the tier's largest measurement:
**the five "frozen benchmark scenes" contain no scene.** Three findings, all
reproduced by `crates/anim_test_support/tests/scene_content_truth.rs`, none of
them visible to any check that existed before.

1. **Claimed shape vs measured content.** `scenes::bundle()`
   (`crates/anim_test_support/src/scenes.rs:198-230`) receives the
   node/track/event numbers as arguments and writes them into the manifest,
   while the document it returns is `fixed_document(fps)` — empty. Measured
   claims against measured content, all five scenes: 4/4/2, 6/8/3, 3/3/4,
   8/8/6, 10/10/8 against **0/0/0**, with `document.scenes` empty so even the
   scene id the manifest names does not exist. The manifests say this out loud
   ("Content synthesis deferred to WP12+"; "documents the ACCEPTANCE SHAPE per
   §20.13"), so the numbers are legitimate *targets* — the defect is that no
   artifact anywhere separated target from content, which every "on the frozen
   scene" claim silently inherits.
   Closed as a **ratchet, not a fix**: `tools/scene_content_waivers.txt` now
   requires measured == claimed, or a waiver row carrying today's exact
   measurement, so content appearing PARTIALLY trips the gate instead of riding
   an old waiver. Plant-verified in both directions (claim 4→3, and a dropped
   term inside `measure()`, each turned the suite red; both reverted).
2. **The fixtures exceed the type that writes them.** Both `manifest.json` and
   the manifest embedded in `scene.frozen` carry `content_note`, a key
   `SceneManifest` does not model — and with no `deny_unknown_fields` the field
   is dropped on every load and would be **deleted** by the next regeneration.
   The shipped acceptance artifacts are not reproducible from the code that
   claims to emit them. (The inference this test first encoded — that the two
   fixtures disagreed with each other — was wrong, and the run said so; the
   assertion now pins the measured truth: they agree, and both exceed the model.)
   **REPAIRED in §8 below: the key is deleted from all ten fixture files and
   `SceneManifest` now refuses un-modelled fields, so the artifacts are
   byte-reproducible from the builder.**
3. **The §20.7 determinism runner does not simulate.**
   `crates/anim_headless/src/cli.rs:261-330` parses the two ids out of
   `scene.frozen`, discards both, ignores the manifest, and hashes
   `frame * 0x9E3779B97F4A7C15` / `frame * 0xBF58476D1CE4E5B9` as its
   `simulation_hash` and `event_hash`, under a comment asserting the document is
   built "through production APIs". `anim_test_support::determinism::run_one`
   pre-fills every artifact hash with `[0u8; 32]` and then trusts the child's
   report, so the two-process agreement compares an arithmetic sequence with
   itself, and the equivalence variant (cadence/audio-chunk/readback-slots must
   not alter the hashes) is trivially satisfied because no parameter is read.
   **This is the step the release gate runs as "10,000-frame determinism (two
   fresh processes)"**, and ADR-0022's ledger rows quote it as evidence.

Items 2 and 3 are NOT repaired here: both are engine/acceptance work
(synthesizing §20.13 content; wiring real simulation + audio + readback into the
runner), which Decision 1 of this ADR placed outside a verification pass — and
fixing 3 changes every determinism hash, an acceptance-mechanism change
(ADR-0010-adjacent) and therefore the user's call. Recorded as tasks **#12** and
**#13**, with #13 blocking #12: there is nothing to simulate over until the
scenes hold content.

**Three verification-only repairs did land around #12** (slice 4), because they
were defects in their own right and none of them changes a hash:
* `determinism::run_one` **pre-seeded** `report.json` with an all-zeros
  `RunArtifacts` before spawning the child, then read that same path back — so a
  child that exited 0 without writing anything was indistinguishable from one
  that produced a result, and two such runs "agreed exactly", which is the §20.7
  gate. Staging now deletes instead (`stage_artifact_dir`), the pre-seed function
  is gone, and `staging_destroys_any_prior_report_so_a_silent_child_cannot_pass`
  pins it — plant-verified by making staging a no-op, which failed with "a report
  survived staging" and the surviving artifact dumped.
* The comment at `cli.rs` that asserted the runner "construct[s] document through
  production APIs" is replaced with a statement of what the code actually does
  (ids parsed and discarded, manifest validated as JSON only, hashes over an
  arithmetic sequence), plus the instruction that its output may only be quoted
  as "runner reproducibility + peak RSS".
* `characterization_the_determinism_hashes_ignore_scene_content_entirely`
  (anim_headless) pins the blindness measurably: 4 nodes vs 400 nodes produce
  identical `frame_input_hash`/`simulation_hash`/`event_hash`, and changing only
  the **scene id** moves `frame_input_hash` and `pcm_hash` while leaving the
  simulation and event hashes byte-identical — so those two depend on nothing but
  the frame count. Non-vacuity is asserted in the other direction (different ids
  DO move the id-derived hashes, more frames DO move the simulation hash), and
  every message says what to do when it fails: delete the test, write the
  sensitivity test, and get the pinned digest approved under ADR-0010.
Clippy caught two lints in that new code (`empty line after doc comment`,
`== false`), and its suspiciously low warning count was the symptom of the crate
failing to compile under clippy at all — a ratchet reading 7 warnings when the
ceiling is 47 is not a tree getting cleaner.

**Also from this slice** (`crates/anim_render/tests/post_wiring.rs`): the
empty-chain GPU regression control asserted only that `render_scene` returned
`Ok`, over `items: Vec::new()`. It now renders an `extract_frame` frame and
requires the wired no-request path to reproduce the unwired path's pass log and
output bytes exactly, with a malformed-chain refusal as the non-vacuity control
and a drawn-versus-blank pixel difference proving content reached the output.
Two assumptions of mine died on the first runs and both are logged in the test's
own comment: `post_log.is_empty()` for an empty chain is FALSE (the pinned
profile always runs), and authoring a Transfer does not change `post_log` at all.
The plant that motivated the pixel assertion (dead instance upload) is caught by
the existing G5 goldens too — so this was not a hole in the suite; it was a
control that had stopped making a claim. Note also that the first two attempts at
that plant matched nothing (`device.rs` is CRLF) while the test passed: **a plant
not verified to have been applied is not evidence.**

**Next**: user decisions on #12/#13 and on which Tier-3 history is authoritative;
then WP22 proper (spec §44 — Level 3 capability matrix + RTX 3050A telemetry
envelope) and the cross-WP integration backlog; D-10 pen probe still owed before
any "editor done" claim.

## 8. Task #13, done in the direction a verification pass can go

#13 had two halves and they came apart differently.

**The content half.** `bundle()` no longer writes a manifest and returns an
empty document: it takes a `SceneContent` and builds the document from it.
`Bodies { bodies, events }` emits `bodies` characters as real parent chains
(`root → torso → arm_upper → arm_lower`, joint *n* a child of joint *n−1*), one
authored 4-key track per joint on the property that joint animates, and
`events` definitions whose `source` is a root joint that exists in the scene,
with strictly increasing occurrence times. Test A = 1 body / 2 events, Test D =
2 bodies / 6 events — the two scenes whose §20.13 wording ("hierarchical
character", "two+ rigs") is expressible in raw `SceneData` today. Measured:
A now agrees with its manifest at 4/4/2, D at 8/8/6, and both pass the engine's
own `SceneData::validate_event_definitions`. Their waiver rows were DELETED,
which is what the ratchet is for.

B, C and E stay `SceneContent::NotSynthesized`, and their rows stay. Their
acceptance shape is finger/viseme rigging, prop sockets and 2.5D camera layers:
art-system structures that do not exist in raw `SceneData` semantics, and
minting anonymous nodes to make three counters agree would have bought a fake
acceptance scene in place of a known gap — the exact trade every other item in
this tier was about reversing. The distinction is now encoded in the type, not
in prose: `SceneContent` says which is which, `SceneBundle.content` carries it,
and the truth test derives its expectations from that declaration rather than
restating the numbers.

**Counts are not enough, so they are not accepted.** A scene of four unparented
nodes, one key each, with two events pointing off-scene satisfies 4/4/2 exactly.
`shape_violations()` therefore checks parentage, one root per body, a
single-child chain in joint order, one authored track per joint (≥2 keys, ≥2
distinct values, times increasing, `PropertyTrack::validate()` ok) and in-scene
event sources with order to test. It is tested against filler built *in the test
file* — an independently written correct chain must pass, five defects must each
be caught for the recorded reason: flat (roots), one-key tracks, constant
tracks, a detached tail, a joint parented one level too high, an off-scene event
source.

Plant result, and it is the reason the rule exists: making the builder emit the
right counts with `parent: None` on every joint left
`every_scene_either_matches_its_manifest_or_is_waived…` **GREEN** and turned the
shape test RED ("4 character roots for 1 body"). The count rule cannot see a
hierarchy; the shape rule can.

**The fixture half was a deletion, not a synthesis.** `content_note` was removed
from all ten files and `SceneManifest` gained `#[serde(deny_unknown_fields)]`,
so an un-modelled key is now a typed load error instead of a silent drop. The
prose was not lost — the same information now lives twice where something reads
it: `SceneContent` in the builder and `tools/scene_content_waivers.txt` in the
register. `tests/scene_content_truth.rs` then pins **reproducibility byte for
byte**: `manifest.json` equals `manifest_json()` exactly, the fixture loads into
`SceneManifest` and round-trips back to the same bytes, and `scene.frozen`
equals exactly the three-part text `determinism::frozen_scene_path()` writes.
Two plants, each verified to have applied before its result was believed:
`image_tolerance: 2 → 3` in the builder was caught by the byte comparison while
the count rule stayed green (the tolerance is not in the triple), and deleting
the `deny_unknown_fields` attribute was caught only by control (d) — so (a) and
(d) cover different failures and neither is redundant.

**The trap this tier keeps hitting, hit again and pinned.** `core.autocrlf=true`
on this machine means a fresh checkout would hand those LF fixtures back as
CRLF, and a byte-exact comparison would then fail for a reason that has nothing
to do with the artifact's content — the same false red that already broke the
WGSL layout control (§4 above). This time the *artifact* is what is pinned, not
the assertion weakened: a new `.gitattributes` sets `text eol=lf` on
`benchmarks/scenes/**/manifest.json`, `…/scene.frozen` and
`tools/scene_content_waivers.txt`, and the test refuses any `\r` in a fixture
with the instruction to fix the pin rather than normalize the comparison.

**What #13 does NOT close.** The committed `scene.frozen` still contains no
document — assertion (c) proves that in bytes — so the §20.7 runner is still
blind to everything added here (#12 stands, unchanged: `frame * constants`).
Task #13's remaining debt is B/C/E content, which is WP12+/WP13+ art-system work
and stays waived. What changed for #12 is that the scene builder now *has* a
document to put in the fixture, and the fixture is now byte-identical to what
the code generates, so the day someone serializes one into `scene.frozen` the
diff is a real change rather than a mystery — and
`characterization_the_determinism_hashes_ignore_scene_content_entirely`
(anim_headless) is the test that has to die when it does.

**SUPERSEDED THE NEXT DAY, in the way this paragraph asked for.** The document went
into the fixture as a sibling file rather than inside `scene.frozen` (§9), #12 landed
with the user's re-baseline approval, and that characterization test is deleted. The
B/C/E debt described below the line is the part that did NOT close, and it is now #14.

**Two more measurements the content forced, both plant-verified.** Once the
builder produces a document, this crate's own determinism story had to be
re-measured rather than re-quoted:

* `built_documents_are_deterministic_across_calls` — the file header promises
  byte-stable content across fresh processes, and every assertion that existed
  proved it about IDs and the manifest only. Plant: a `SystemTime` value inside
  one event parameter left `bundles_are_deterministic_across_calls`, the
  manifest comparison and `bundle_hash` equality **all green**, and only this
  test failed ("TestA: the built document is not reproducible"). A
  non-deterministic node, key or event identity would have shipped as an
  acceptance scene nobody can reproduce.
* `bundle_hash_covers_ids_and_manifest_and_not_the_document` — §20.6 keys
  artifacts by this hash, and the hash never looked at content. The test states
  the scope, with the ADR-0010 consequence in the failure message: plant
  `bundle_hash` to include the document and it names the change of meaning
  rather than letting every recorded frozen-scene digest quietly become a
  content digest.

`determinism::frozen_scene_path` also left `tools/orphan_exports.txt` — not by
editing the register, but because assertion (c) now CALLS it. That is the
ratchet behaving: the row went stale the moment the orphan gained a consumer,
and the gate said so before anything was believed. Note the intermediate state,
because it is this tier's whole thesis in miniature: the first version of that
assertion named the helper only inside an assertion-message STRING, the raw
census counted the mention, and the row went stale while nothing had actually
gained a caller. The fix was the call, not the wording.

**A gate run is a measurement of a TREE, and this slice made that true twice.**
The second full run reported `test suite (debug) FAILED — 27 passed; 1 failed`,
and the single failure was
`scenes::tests::built_documents_are_deterministic_across_calls` at the moment a
`SystemTime` plant was in `scenes.rs`: the run had started before the plant and
compiled the crate while the plant was applied. Nothing was wrong with the
engine, and nothing would have been wrong with the plant — the defect was that
two things read and wrote the same tree at once, which is exactly the failure
mode §6 recorded for the parallel sessions, reproduced here at a much smaller
cost. Durable rule for this repository: **no source edit while a gate is
running; if a run's numbers disagree with the tree you are holding, re-check the
tree state at the run's start before believing either.** The third run, started
after every plant was reverted and verified reverted (`grep -c SystemTime` = 0,
`to_vec(&bundle.document)` = 0, `parent: if joint == 0 …` present,
`image_tolerance: 2`, `deny_unknown_fields` present), is the one quoted in the
gate log.

**What that clean run measured, including the part that did not pass.** 1279
tests debug and 1279 release, 0 failures; G5 goldens 8/8 and smoke 2/2 live with
zero digest movement; clippy 47 == ceiling; orphan register 95 == the scan
(was 96 — `frozen_scene_path` pruned by gaining the caller described above); the
four WP00 probes written and contract-checked by the run itself; 10,000-frame
determinism identical across two fresh processes, with this ADR's scope limit
printed inside the pass line. **And it ended `GATE FAILED: 2 check(s)`**, both
standing user-decision items rather than anything this slice introduced or could
close: `benchmarks/scenes/long_export/long_export_project.anim.json` does not
exist, and no packaging tree is staged. The `PASSED WITH 2 SKIPPED CHECKS` rows
above it reached the same state by passing `-SkipLongExport
-AllowUnstagedBinaries`, so both forms are recorded here: the flags change what
was measured, and a "passed" produced by switching a check off is a different
claim from a "passed" produced by running it.

## 9. Task #12: the determinism gate started measuring the engine, and found four more defects

The user approved the re-baseline on 2026-11-18 ("approve the re-baseline"), which
released #12 from its block on #13. This section records what the runner does now,
what it could never see before, and the four defects that only became visible once
something real was being compared. Two of the four were in the VERIFIER of
determinism rather than in determinism, and neither was reachable by any test that
existed: they were found by making the harness actually run.

### What was replaced

`run_determinism` in `crates/anim_headless/src/cli.rs` parsed the two ids out of
`scene.frozen`, discarded both, parsed the manifest only to prove it was JSON, and
wrote four BLAKE3 digests of `frame * 0x9E3779B97F4A7C15` / `frame *
0xBF58476D1CE4E5B9`. `--audio-chunk` and `--readback-slots` were bound to
`_`-prefixed parameters and never read. The release gate ran that twice over
10,000 frames and printed "both runs identical". The measurement now lives in
`crates/anim_headless/src/determinism.rs` and calls only production code:

| artifact | what it digests now |
|---|---|
| `frame_input_hash` | `anim_project::document_hash` + the scene id + each frame's exact rational start from `FrameRate::time_of` |
| `simulation_hash` | `SimState::canonical_hash()` folded over every tick of `anim_sim::step_once`, with `--cadence` frames converted to ticks for `SimulationContext::build` |
| `event_hash` | the compiled `TickSchedule` occurrence sequence, then `anim_scene::events_hash` over `events_for_frame` for every frame |
| `pcm_hash` | `anim_audio::compile_plan` + `mix_range` per `--audio-chunk` window across `OfflineAudioSpec::sample_range()` |

Cadence had to be converted because `CheckpointCache` counts TICKS
(`tick.0 % cadence_ticks == 0`) while the CLI flag is frames; at the default
`ticks_per_frame = 1` the two coincide, so passing frames straight through would
have been silently right today and wrong the moment a document authors another
tick rate.

### The frozen scene became two artifacts

`scene.frozen` stays the §20.13 metadata bundle (project id / scene id / manifest)
and was deliberately NOT given a fourth section. Measured, exactly one code path
parses it by line — the runner's own loader — and everything else only requires its
existence (`tools/verify_release.ps1:316`), passes its path to the CLI (`:2081`),
byte-compares it (`tests/scene_content_truth.rs`) or writes it
(`determinism::frozen_scene_path`, the §20.7 test fixtures). Putting the document in
a sibling file therefore changed the format for nobody; folding it into
`scene.frozen` would have redefined the shape every one of those consumers agrees
on, for a reason the metadata bundle does not need. So
`determinism::frozen_scene_path` now writes `project.anim.json` beside it — the
document in `canonical_json` bytes — and remains the single generator of both.
`tests/scene_content_truth.rs` asserts the committed bytes of both files equal what
the builder emits, that the document loads through the production loader (which
validates and gates on `PROJECT_SCHEMA_VERSION`), and that the LOADED scene's
`counts()` agree with the manifest. Regeneration is an `#[ignore]`d test a human
runs on purpose; it is not wired into the gate, because a step that rewrites its own
input can always make itself pass.

With a document to load, the runner can refuse what it cannot evaluate, and now
does: header ids that disagree with the document, a manifest triple that disagrees
with `counts()`, a missing `project.anim.json`, and tests B/C/E — whose documents
contain no scene because their content is still waived (#14).

### Defect 1 — authored times were frame counts in a seconds field

The first thing real stepping revealed was that two different scenes produced
**identical** `simulation_hash` values. Not a hashing bug: `encode_state` covers
the event cursor, and the cursor never moved in either run, because every authored
key and occurrence sat far past the end of the timeline. `authored_track` and
`event_definitions` built times as `Rational::new(frame_index, 1)` — frame numbers
in a field that means SECONDS — so the 96-frame test scene at 24 fps carried keys
at 24 s, 48 s, 72 s and 96 s and events at 32 s and 64 s, in a 4-second scene.

This matters more than the fix. Every check §8 added passed on that content: the
counts agreed (4/4/2), the chain was properly parented, each track held four
strictly increasing keys with distinct finite values, each event had two increasing
times and an in-scene source, and the document validated. A count check and a
shape check cannot see a unit error. So `shape_violations` gained rule (f), a
reachability bound derived from the manifest's own `duration_frames`/fps rather
than a hard-coded window, and `frame_time` now converts frames to seconds.

Plant, verified against the restored builder: reintroducing `Rational::new(frame, 1)`
turns the shape test and the fixture byte-pin RED —
`root_0.position.x: key 1 is at 24/1 s, outside the scene's 0..4/1 s window` —
while the manifest-vs-content count rule stays GREEN. That contrast is the whole
argument for rule (f) in one line.

### Defect 2 — the §20.7 algorithm had never run against the binary it drives

`anim_test_support::determinism::read_artifacts` deserialized `report.json` into
`RunArtifacts` (`{report, config, environment}`), while the runner writes the flat
§20.8 shape. The two were never compatible; nobody met the error because
`run_determinism` had exactly one caller in the workspace — its own zero-frames
guard test. The spec's gate algorithm was dead code wearing an integration-test
name.

Fixed by having the reader parse the producer's actual format (config comes from
the caller, which constructed the child's argv), and pinned in both directions by
`the_reader_accepts_what_the_runner_actually_writes_and_rejects_its_own_shape`: the
flat report loads, and a nested `RunArtifacts` blob is now a typed refusal instead
of a silent success.
`the_spec_207_algorithm_runs_against_the_real_binary` then runs the real algorithm
— two fresh processes plus the equivalence variant — against
`CARGO_BIN_EXE_anim_headless`, asserts the §20.11 artifacts were retained, and
checks that a missing runner propagates as `TestError::Process` rather than as a
clean comparison of nothing.

### Defect 3 — `compare_runs` required exact peak-RSS agreement, which no two processes can give

That first end-to-end run failed immediately, on
`determinism mismatch in peak_rss_bytes: a=8007680 b=8032256`. Peak RSS is a
property of a process; §20.7 asks the artifact HASHES to agree and only asks for
RSS to be reported. Comparing it exactly made the spec's own algorithm
unsatisfiable in principle, on every machine, forever. It is now bounded at the
same 1.5x ratio `anim_headless/tests/determinism.rs` already applied, and
`rss_tolerance_is_bounded_and_not_a_blanket_pass` proves the bound is a bound: a
0.3% gap passes, 10x fails, and a zero on one side is not divided away.

### Defect 4 — the same function compared `Environment` including its wall clock

`compare_runs` serialized the whole `Environment` struct, and
`Environment::capture` fills `recorded_at` with `SystemTime` milliseconds — while
this crate's own `Environment::hash()` documents the opposite requirement: "two
records of the same machine state must collide, or every run would mint a new
baseline (§20.7)". So the environment check compared two timestamps that can never
match, in exactly the place the spec says they must. It now compares `hash()`, and
`environment_comparison_ignores_the_clock_and_not_the_machine` pins both
directions: different milliseconds still agree; a different toolchain does not.

### Residuals this section does NOT close

* **`--readback-slots` is echoed, not consumed.** The only ring in the workspace is
  `anim_export::ReadbackRing::new(&wgpu::Device, …)`, and there is no production
  adapter helper with a typed no-adapter refusal — `budget_report.rs` calls
  `.expect("no adapter")`. Giving the slot count a fake CPU consumer would be
  precisely the pattern this tier exists to remove, so the report says
  `readback_exercised: false` and the gate's self-test refuses the moment anyone
  sets it true without new evidence. The §20.7 slot-equivalence claim remains
  unverified and must not be quoted.
* **`pcm_hash` is exact-length silence.** `compile_plan` skips cues with
  `asset: None`, and acceptance events carry no asset, so the plan has zero clips.
  The mixer, the exact sample-range arithmetic and the chunk loop are genuinely
  exercised; the samples are zeros. What this section FIRST said here — that
  adding a cue with a resolvable asset would put real samples into the hash "with
  no code change" — was disproved by writing the audio tests, and the correction
  is the next bullet. `pcm_hash` may be quoted as a deterministic digest of the
  plan's shape and length, not as evidence about audio content.
* **`mix_range` cannot mix a non-empty plan at all** (task #22, found
  2026-11-18). The loop at `mix.rs:93-116` walks the interleaved buffer that
  `PcmAssetSource::get_pcm` returns — two i16 per frame — but treats its index as
  a frame number (`out_idx = offset_in_output + i * 2`, then writes `out_idx` and
  `out_idx + 1`), so the first clip that intersects the range overruns the
  accumulator. Measured on a 1024-frame window:
  `index out of bounds: the len is 2048 but the index is 2048` at `mix.rs:114`.
  The same two lines also up-mono each sample into both channels, so the values
  would be wrong for stereo even if the bound held. Nothing reached this for two
  work packages because a clip only plans when its cue carries a resolvable asset,
  no acceptance event authors one, and `anim_audio/tests/offline.rs` — the file
  whose names promised chunk invariance and PCM identity — asserted nothing.
  Fixing it changes planned PCM and therefore any digest that could ever have
  covered audio, so it needs the user's decision (ADR-0010 territory) rather than
  a quiet repair. It is pinned meanwhile by
  `mix_range_cannot_mix_a_non_empty_plan_yet`, and the four real property tests are
  kept as `#[ignore]`d bodies naming that task, so the mixer's fix is what makes
  them run instead of a rewrite of the test file.
* **`write_wav`'s chunk loop ignores `range.start`** (`wav.rs:51-60`, mixing each
  chunk at `SampleOffset(written_frames)` rather than `range.start + written_frames`),
  so any export range that does not begin at sample 0 is mis-sliced — beneath a
  comment claiming the loop "proves chunk-size invariance", a claim repeated in the
  module header at `wav.rs:4`. Nothing in production calls it
  (`anim_export::render_audio` is a stub), so it is latent; the determinism runner
  avoids it by calling `mix_range` with absolute offsets. Recorded as its own
  defect (#21), not fixed here. Note that task #21 is currently unreachable in
  practice for a second reason: `mix_range` panics on non-empty plans first (#22).
* **Tests B/C/E content** (#14). The audio crate's five empty tests are NO LONGER
  among the residuals: they are written, three of them run, four are `#[ignore]`d
  against task #22, and the work of writing them is what found #22.

### Evidence

The characterization test that pinned the blindness
(`characterization_the_determinism_hashes_ignore_scene_content_entirely`) is
deleted, as its own text instructed, and replaced by
`different_scenes_produce_different_hashes` plus four refusal tests. The
re-baselined digests are pinned in `the_pinned_digest_is_the_current_engine_output`
with the user's approval recorded above them; flipping one hex digit turns it red,
and an explicit guard rejects the all-zeros placeholder by name so a placeholder
can never silently become the baseline. Profile-independence was measured rather
than assumed: the debug and release binaries produce byte-identical `frame_input`,
`simulation`, `event`, `pcm` and `document` digests for the same fixture and the
same tunables.




