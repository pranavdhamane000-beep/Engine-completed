# HANDOVER — 2D/2.5D Animation Engine (spec v3.2)

**Project root**: `Fight animation/animation_engine/`
**Branch**: main (all work committed; `Cargo.lock` frozen at 1.99.1)
**Last verified**: 2026-11-15 — **full workspace gate GREEN** (fmt=0 / clippy=0 errors / test=0, 1109 tests; wp00_gpu pre-gate = DiscreteGpu; G5 goldens 8/8 + smoke 2/2 live). WP21-R Tier 1 repair pass COMPLETE (ADR-0021); Tier 2 (engine semantics) awaits user approval. Build cache now at `D:\spare\anim_engine_target` (C: filled; nothing purged).

---

## Quick Start (on new machine)

```powershell
# Prereqs
# - Rust 1.99.1 (stable-MSVC) + VS Build Tools 2022
# - FFmpeg at D:\ffmpeg\bin\ffmpeg.exe (or update default.toml)
# - RTX 3050 (or any Vulkan 1.3 GPU) for GPU suites

git clone <repo>
cd "Fight animation/animation_engine"

# Build cache outside OneDrive (already in .cargo/config.toml)
$env:CARGO_TARGET_DIR = 'D:\spare\anim_engine_target'   # migrated 2026-11-15 (C: filled; mirror of the old C: cache, nothing purged)

# Full gate (takes 3–5 min)
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" fmt --all --check'
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" clippy --workspace --all-targets'
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" test --workspace --locked'
```

**Pre-gate checklist** (must pass before GPU suites):
```powershell
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" run --bin wp00_gpu'
# → expects "DiscreteGpu/NVIDIA" in output
```

---

## Where We Are (spec sections)

| Spec | WP | Status | Crates |
|---|---|---|---|
| §10–§12 | WP01–WP03 | ✅ Core time, assets, commands/undo/atomic save | `anim_core`, `anim_assets`, `anim_project`, `anim_commands` |
| §13–§14 | WP04–WP05 | ✅ Scene eval, deterministic sim, checkpoints, seek | `anim_scene`, `anim_sim` |
| §15–§16 | WP06–WP07 | ✅ Forward render graph (G5 goldens), DXGI memory (G6) | `anim_render` |
| §17–§18 | WP08–WP09 | ✅ Deterministic offline audio, headless export (FFmpeg) | `anim_audio`, `anim_export`, `anim_headless` |
| §19–§20 | WP10–WP11 | ✅ Editor + Windows Ink, integration tests/benchmarks | `anim_editor`, `anim_app`, `anim_test_support` |
| §27–§41 | WP12–WP19 | ✅ **Part B** — Character, combat, camera, hands, face | `anim_character`, `anim_combat`, `anim_camera`, `anim_vfx` |
| **§29** | **WP14** | ✅ **Secondary Motion & Cinematic VFX** (particles, stylized, post, registry) | `anim_vfx`, `anim_render` passes |
| **§42** | **WP20** | ✅ **Character Action Mechanics Library** (20 mechanics, bake pipeline, commands, sim stage) | `anim_actions` |
| **§43** | **WP21** | ✅ **Timing, Spacing & Dope-Sheet Tools** (dope sheet, X-sheet, spacing, curves, exposure, onion, ghosts, markers, arcs, silhouette, review, clipboard, export isolation) | `anim_editor/src/timing/`, `anim_project::schema::{timing,annotations}`, `anim_commands::commands::timing`, `anim_export::timing_isolation` |

**Total**: 19 crates, 1109 tests, 0 failures.

---

## Remaining Work (in order)

### WP21-R — Correctness repair pass, Tier 1 — ✅ COMPLETE (2026-11-15)
Eleven confirmed WP21 defects repaired, each with failing-test-first evidence
against baseline `e79b402` and a post-green negative control (fix disabled →
test must go red again). Commits: 37099c6 (MoveKeys carry-pairing), 3bb0f1a
(PlaceKey undo byte-exactness), a49477e (bounded view windows,
`MAX_WINDOW_FRAMES = 250_000`, X-sheet self-validation), cddf9cc (exposure
key/group parity), 88e4d23 (onion depth capped at persistence), 91e8765
(clipboard intake canonicalization), 515e2f6 (report digest length framing +
`Diagnostic.at`), de7ef95 (spacing overflow honesty), 223c28f (ghost
MissingScene, camera-name single sourcing, dead error variants removed,
stale comments). Details + named debt (`to_cadence from=Ones`) in
**ADR-0021**. **Tier 2 (engine semantics: sim tick formula, pose
rotation/matrix, `todo!()` exports, [R] verification list) AWAITS USER
APPROVAL; Tier 3 closes the blind spots.**

### WP21 — spec §43: Dope Sheet / X-Sheet Tools — ✅ COMPLETE (2026-11-14)
Delivered: 19 modules + mod.rs in `crates/anim_editor/src/timing/` (`model`, `cache`,
`dope_sheet`, `x_sheet`, `spacing`, `derivatives`, `curves`, `exposure`, `onion`,
`ghosts`, `markers`, `arcs`, `silhouette`, `review`, `annotations` (project-side),
`clipboard`, `selection`, `painter`, `analysis`, `error`), plus
`anim_project::schema::{timing,annotations}`, `anim_commands::commands::timing`
(19 variants, exact inverses), `anim_export::timing_isolation.rs` and
`assets/timing/checklists/level3_action.json`. 97 new tests. **ADR-0020** records
every decision, the spec-sketch deviations table and the scope limits.
Not delivered on purpose (see ADR-0020): face-row editing (D14), per-cel silhouette
extents (D17), engine-side screen projection for arcs (D16).

### WP22 — spec §44: Level 3 Production Capability & Hardware Envelope (gated on RTX 3050A)
- **Goal**: define the minimum engine/artwork/scene conditions to claim Level 3 on the target machine; per-frame GPU/CPU breakdown, memory-pressure timeline, 16 GB RAM + 4 GB adapter envelope. No artistic automation.
- **Prereq**: WP18/19/20/21 integrated (data + command levels are done); `DXGI_QUERY_VIDEO_MEMORY_INFO` telemetry already delivered by WP07 `budget_report`; RTX 3050A present for the envelope run.
- **Key files (spec §44 list)**:
  - `docs/production/{level-3-capability-matrix,character-asset-checklist,hardware-envelope}.md`
  - `config/production_envelopes.json`
  - `crates/anim_test_support/src/{level3,scene_budget,performance_telemetry}.rs`
  - `benchmarks/scenes/level3_*` (walk_jump_landing, basic_weapon_attack, two_character_exchange, dodge_roll_expression, cinematic_reaction)
  - `tests/production/level3_capability.rs` + extend `tools/verify_release.ps1`
- **Also owed**: the D-10 pen probe (deferred since Phase 0) before any "editor done" claim.

### Cross-WP Integration (deferred since WP12; one combined effort)
| Layer | What's Missing | Owner Crate |
|---|---|---|
| **Face draw** | `anim_scene` face state/cel overrides → `anim_sim` face solve + cel-select → `anim_render` face draw + WGSL | `anim_scene`/`anim_sim`/`anim_render` |
| **VFX arena GPU upload** | `anim_render` `bake_vfx_plan` → upload vertex/index buffers, create pipelines, draw in `MAIN_PASS_SEQUENCE` | `anim_render` |
| **Mechanic preview in render** | `anim_actions` `BakeResult` root-motion + IK → `anim_render` debug overlay | `anim_render`/`anim_editor` |
| **Face/hand timing edit** | WP21 shows face rows in the dope sheet, but edits stay with WP19 commands (ADR-0020 D14); a unified key-edit route is needed | `anim_commands`/`anim_editor` |
| **Per-cel silhouette extents** | WP21 silhouette measures unit-quad AABB coverage with `unit_quads: true` disclosed (ADR-0020 D17); exact per-cel coverage needs artwork extents from the render integration | `anim_render`/`anim_editor` |

**Order**: Face draw first (unlocks WP19 face in export), then VFX upload, then mechanic preview; the last two rows land with whichever pass touches their data.

---

## Architecture Rules (non-negotiable)

1. **Dependency direction**: `anim_core` → `anim_assets` → `anim_project` → `anim_scene` → `anim_sim` → `anim_render` → `anim_export`/`anim_editor`/`anim_app`. **Never backward**.
2. **Crate cycles forbidden**: `anim_commands` cannot depend on `anim_character`/`anim_actions`/`anim_sim`/`anim_render`. Command payloads use types from `anim_project::schema::*`.
3. **Authored data in `anim_project`**, algorithms in domain crates (`anim_actions`, `anim_vfx`, `anim_character`), scene views in `anim_scene::components`.
4. **WP03 command contract**: every mutation returns **exact inverse**; error = document unchanged; all JSON-dispatchable via `anim_commands::registry`.
5. **Determinism**: no wall-clock, no platform RNG, no cache-dependent behavior. Philox4x32-10 only via `anim_core::philox`. `FramePos` = exact rational.
6. **Float round-trip**: `serde_json` f64 is 1-ULP lossy — tests assert exact times/properties + ULP on values.
7. **GPU pre-gate**: `wp00_gpu` probe MUST show DiscreteGpu/NVIDIA before running goldens/smoke.
8. **Timing tools measure, they do not judge** (WP21/D-13): no automatic key insertion without an explicit command + provenance flag; derived suggestions carry `PhaseSource::Inferred` and cannot satisfy a required review leg unless the caller opts in.
9. **Overlay data is media-inert** (WP21): `SceneData.timing` / `.annotations` are read by the editor ONLY. `anim_export::timing_isolation` proves snapshot + event + draw-list digests are unchanged by overlays; anything new under `timing/` must keep that test green.
10. **Section containers need hand-written `Default`**: a derived `Default` on a versioned schema section sets `version: 0` and fails validation. Always `Default for X { fn default() -> Self { Self::new() } }` (WP19 lesson, recurred and re-fixed in WP21).
11. **Frame math is exact rationals**: 24 fps ⇒ `time_of(frame n) = n/24 s` and `frame_containing(t) = floor(t × fps)`. Subframe key at frame 25 + 1/24 ⇒ t = 601/576 s. Never reason in decimal seconds in tests.

---

## Key Files to Know

| Area | Files |
|---|---|
| **Core types** | `anim_core/src/{id.rs, rational.rs, time.rs, philox.rs, sim_config.rs}` |
| **Project schema** | `anim_project/src/schema/{actions.rs, vfx.rs, secondary.rs, face_*.rs}` |
| **Commands** | `anim_commands/src/{command.rs, models.rs, registry.rs, commands/*.rs}` |
| **Action mechanics** | `anim_actions/src/{lib.rs, baker.rs, merge.rs, mechanics/*.rs, types.rs}` |
| **Timing/dope sheet** | `anim_editor/src/timing/{model.rs, dope_sheet.rs, x_sheet.rs, cache.rs, exposure.rs, review.rs}` |
| **Timing commands** | `anim_commands/src/commands/timing.rs` (+ `models.rs` payload mirrors, `registry.rs` dispatch arms) |
| **Overlay isolation** | `anim_export/src/timing_isolation.rs` |
| **Level 3 checklist** | `assets/timing/checklists/level3_action.json` (pinned to `ReviewRules::default()` by test) |
| **Sim stages** | `anim_sim/src/stages/{mod.rs, action_phase.rs}` |
| **Render passes** | `anim_render/src/passes/{particles.rs, secondary.rs, stylized.rs, post_chain.rs, gpu_arena.rs}` |
| **Editor** | `anim_editor/src/{session.rs, panels/, overlays/}` |
| **Tests** | `anim_actions/tests/*.rs`, `anim_vfx/tests/determinism.rs`, `anim_render/tests/*.rs` |

---

## Common Commands

```powershell
# Single crate test
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" test -p anim_actions'

# With backtrace
$env:RUST_BACKTRACE=1; cargo test -p anim_actions --test reapply_merge

# Format check
cargo fmt --all --check

# Clippy (deny warnings in anim_vfx/anim_render)
cargo clippy -p anim_vfx --all-targets
cargo clippy -p anim_render --all-targets

# GPU smoke (needs RTX 3050)
cargo test -p anim_render --test smoke

# Determinism cross-process (spec G4)
cargo test -p anim_sim --test cross_process
```

---

## Gotchas (learned the hard way)

| Issue | Fix |
|---|---|
| PowerShell `.Replace()` with backticks corrupts files | Use `edit` tool or write whole file |
| `serde_json` f64 round-trip is 1-ULP lossy | Tests: exact times/properties + `(a-b).abs() < 1e-12` |
| `anim_vfx`/`anim_render` have `#![deny(clippy::all)]` | `field_reassign_with_default` → struct update syntax; `neg_cmp_op_on_partial_ord` → direct compare; `manual_range_contains` → `RangeInclusive::contains` |
| STATUS.md is mixed LF/CRLF — line-index edits fail | Walk raw LF offsets or use the `edit` tool |
| `FramePos::from_f64` used to truncate subframe | Now preserves fraction — use `FramePos::new(frame, Rational)` |
| `uuid` has no `as_u128()` — use `id.0.as_u128()` | |
| `Rational` takes `self` by value | Clone at call sites: `r.checked_add(other)` |
| `Cargo.lock` must stay frozen | `cargo update` only with user approval |
| Derived `Default` on a versioned schema section sets `version: 0` → migration test fails | Hand-write `Default` calling `new()` (WP19 + WP21 recurrence) |
| A `Vec<T>` "canonically ordered" by derived `Ord` may be id-ordered, not time-ordered | Make field declaration order the canonical order (`KeySlot` is time-major), or sort explicitly by the real key |
| Multi-item moves that rewrite times must NEVER re-find items by (rewritten) time | Pair carried payloads to requests BY INDEX (ADR-0021 R1); a contiguous chain (1→2, 2→3) silently aliases with `find(|k| k.time == from)` |
| `Rational::new` reduces by GCD — adjacent huge-time fixtures collapse (i64::MAX/1 and MAX+1/1 both become 1/1) | Construct overflow fixtures with a prime denominator and a ≥2^120 numerator difference, then VERIFY the red before trusting the green (ADR-0021 R8) |
| A digest over an identity+order subset silently passes when nothing differs | Add a negative control that a REAL change must be caught, and a fixture self-check that the inputs vary — `timing_isolation.rs` tests do both |
| STATUS.md rows are single very long lines with mixed LF/CRLF | Anchor edits on a unique substring; verify with `grep -oE "^\| WP.. — .* ✅ PASS \| date \|"` that no row header was consumed |
| Disk fills during large gate runs (100% C:, `rustc-LLVM ERROR: IO failure`) | Delete rebuildable `debug/incremental` with user approval (D-12); do NOT purge `debug/deps` without asking |

---

## Reference Documents

| Doc | Path |
|---|---|
| **Source of truth** | `STATUS.md` (gate log, session journal, next actions) |
| **WP20 decisions** | `docs/adr/0019_wp20_character_action_mechanics_library.md` |
| **WP21-R repair decisions** | `docs/adr/0021_wp21_correctness_repair_pass.md` |
| **WP14 decisions** | `docs/adr/0018_wp14_secondary_motion_cinematic_vfx.md` |
| **WP19 face integration** | `docs/adr/0017_wp19_face_integration_layer.md` |
| **Spec extract** | `docs/spec/des_v3.2_extract.txt` |

---

## Handoff Checklist

- [ ] Clone repo on friend's machine
- [ ] Install Rust 1.99.1 + VS Build Tools
- [ ] Verify FFmpeg path in `default.toml`
- [ ] Run `wp00_gpu` probe → confirm RTX 3050 detected
- [ ] Run full gate: `fmt` / `clippy` / `test --workspace --locked` → all green
- [ ] Open `STATUS.md` → read "Next actions" section
- [ ] Start with **WP22** (spec §44 — Level 3 capability matrix + hardware envelope)

---

**Contact**: All decisions are in ADRs + STATUS.md — no chat context needed. The code is the spec.