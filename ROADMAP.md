# Execution Roadmap — Animation Engine (5 Phases)

_Normative source: `../spec_extract.txt` (DES v3.2). This file = OUR slice order + session estimates + per-phase checkpoints. The spec remains authoritative when the two differ._

**Update protocol:** after each session → update STATUS.md; after each decision → append DECISIONS.md; a phase is "Done" only when its exit gate row in STATUS.md records a PASS.

---

## Dependency map (from spec §6.1)
```
WP00 → WP01 → WP02 → WP03 → WP04 → WP05 → WP06 → WP07 → WP08 → WP09 → WP10 → WP11
                                                (WP08 may parallel WP06/07 after WP04)
WP12 → WP13 → WP15 → WP14 → WP18 ∥ WP19 → WP20 → WP21 → WP22          (Part B + Level 3)
```

## Phase table

### Phase 0 — Bootstrap (foundation hygiene)
| # | Task | Sessions | Proof of completion |
|---|---|---|---|
| 0.1 | Install rustup + MSVC toolchain; verify `cargo --version`; create `CARGO_TARGET_DIR` redirect | 1 | `cargo test` green on a hello-crate |
| 0.2 | `git init`, first commit of these md files + spec extract | 1 | commit hash recorded in STATUS.md |

### Phase 1 — Ground & Core Data (WP00–WP02)
| # | WP | Deliverable | Exit proof |
|---|---|---|---|
| 1.1 | WP00 | 13-crate workspace per spec §4.1; rust-toolchain pinned; locked deps; risk prototypes | workspace builds; ADR-0001 written |
| 1.2 | WP01 | Rational time (`FramePos`), typed IDs, canonical hashing, atomic file replace | property tests: time round-trips, hash invariance |
| 1.3 | WP02 | Immutable asset store, importer-versioned derived caches, manifest commands | save/reopen + asset-corruption fault tests green |

**User checkpoint after Phase 1** — demo: create project → import asset → save → hash → reopen → hash identical.

### Phase 2 — Commands & Deterministic Motion (WP03–WP05)
| # | WP | Deliverable | Exit proof |
|---|---|---|---|
| 2.1 | WP03 | Command envelopes, registry, transactions, undo/redo, crash-safe saves | interrupted-write fault tests |
| 2.2 | WP04 | Immutable SceneSnapshot, canonical event ordering, cameras | snapshot-immutability tests |
| 2.3 | WP05 | Fixed-step clock, seeded random streams, seeking, checkpoints | **10,000-frame × 2 fresh processes → identical state hash** |

**User checkpoint after Phase 2** — demo: scrub/seek a simulated scene, restore from checkpoint, prove replay equality.

### Phase 3 — Output Pipeline (WP06–WP09)
| # | WP | Deliverable | Exit proof |
|---|---|---|---|
| 3.1 | WP06 | Linear-HDR forward render graph, alpha, motion vectors | golden color-patch + alpha devices |
| 3.2 | WP07 | DXGI-budget GPU memory manager, eviction policy | memory-pressure fault tests |
| 3.3 | WP08 | Deterministic offline 48 kHz audio mix + preview clock | PCM golden tests (pre-codec) |
| 3.4 | WP09 | Headless export: resolved jobs, FFmpeg, verified publication | small codec-matrix exports verified by decode metadata |

🏆 **Milestone demo for user:** render the Arena Ep1 choreography data through the new engine's render graph → compare against Python MVP output.

### Phase 4 — Editor & Hardening (WP10–WP11)
| # | WP | Deliverable | Exit proof |
|---|---|---|---|
| 4.1 | WP10 | egui editor shell: panels, transport, pen strokes, preview quality | editor never mutates scene storage directly (boundary test) |
| 4.2 | WP11 | Integration tests, benchmarks (benchmark scene + results recorded), delivery scripts (verify_release.ps1) | long-export run with bounded memory; benchmark numbers in docs/benchmarks/ |

**Exit gate:** spec §25 "Final Definition of Done" for Part A. **Phase 4 = the foundation is finished.**

### Phase 5 — Character, Combat, Camera (WP12–WP22, spec Part B + Level 3)

**Current status (2026-11-30; runtime baseline `964068a`).** WP23 blueprint Tasks 01–28 are committed in checkpoint `7bc2aca`. Tasks 26–27 connect the live editor document/transport to offscreen playback and a real surface viewport. The desktop app now also has a native Character authoring window for rig selection and morph/FFD drafts, and per-rig face bindings select the active target, parts and close-up cel assets on one face stream. Active-rig combat mapping is committed locally and resolves grip hands, reaction bones and contact capsules without resetting global combat identity. Task 28's five-scene engineering verifier passed at `7bc2aca`; all five human reviews and the strict current-tree release gate remain pending.

Subsequent committed production upgrades are `eea4828` character-pack import/persistence/general cels, `466af6f` multi-rig switching and physical depth, `5b8ce90` cel/face velocity-history invalidation, `0d622fa` deterministic atlas paging, `7644688` native authoring controls, and `5f0d344` per-rig face binding. The desktop app includes native in-memory rig/deformation authoring controls, and active-rig face target/part selection is verified in playback and exported pixels. The combat slice passed 932 affected tests with 1 ignored, plus workspace Clippy and the workspace all-targets check.

**Next production work:** use the engine and the [Itachi pack](artifacts/itachi-character-pack/README-v2.txt) to make animations. The pack has measured rig-switch parity and a passing width check on one knee. Per D-26, formal art and viewport review, five-scene approval, the production verifier and the full unskipped release gate are deferred until release sign-off is requested. Per-shot atlas paging and Bezier easing remain optional. See the [implementation blueprint](IMPLEMENTATION_BLUEPRINT.md) and the [production capability matrix](docs/production/level-3-capability-matrix.md). The earlier A–E fixture measurements are in `D:/spare/level3_fixture_verified/REPORT.md`.

| Slice | WPs | Milestone/gate |
|---|---|---|
| 5a | WP12 (rig IK/FK) → WP13 (weapons/combat) | **M1+M2** — hardest chain; Test A pose/IK proof, Test C/D contact proof (G10–G11) |
| 5b | WP15 (authored camera) → WP14 (secondary motion/VFX) | **M3+M4** — Test E (G12–G13) |
| 5c | WP16 (action-aware auto-camera) → WP17 (advanced camera) | **M5+M6** — planner + no-drift/collision/trauma proofs (G14–G15) |
| 5d | WP18 (hands/grips) ∥ WP19 (face/acting) | G16–G17 |
| 5e | WP20 (action library) → WP21 (dope sheet/X-sheet tools) | G18–G19 — ✅ **WP20 + WP21 COMPLETE (2026-11-13 / 2026-11-14)**: anim_actions 20 mechanics + bake pipeline; anim_editor/src/timing/ 21 modules (dope sheet, X-sheet, spacing, derivatives, curves, exposure, onion, ghosts, markers, arcs, silhouette, review, clipboard, selection, analysis, painter), 19 timing commands with exact inverses, export overlay isolation verified against the draw list (ADR-0019, ADR-0020) |
| 5f | WP22 (Level 3 hardware envelope) | A–E fixture hardware and repeatability baseline recorded 2026-11-21. The [production capability matrix](docs/production/level-3-capability-matrix.md) tracks the remaining scenario evidence. |

**Final acceptance:** one Level-3 action scene with readable anticipation → contact → follow-through → recovery (spec §39.5).

---

## Estimated cadence (honest)
- Phases 0–1: toolchain + scaffolding = quick wins, ~3–6 sessions
- Phases 2–3: the deterministic-engineering core = the majority of Part A effort
- Phase 4: hardening, mostly test-writing
- Phase 5: longest (M1/M2 rig+combat is the known crunch); each slice independently checkpointed
- Cadence is session-based, not calendar-promised; STATUS.md logs actuals

## Build hygiene (Phase 0 setup, per D-04)
- The machine-local [Cargo configuration](.cargo/config.toml) keeps build artifacts in `D:\spare\anim_engine_target` and Cargo temporary files in `D:\spare\anim_engine_temp`, outside OneDrive.
- OneDrive keeps: source code, docs, schemas, tests, golden fixtures (small files only)
- Verify `.gitignore` excludes nothing needed; commit small golden files only

## Work rules (carried from spec §6.2–6.3, enforced every phase)
- No floating dependency versions; WP00 locks everything
- No temporary debug behavior across architecture boundaries
- Every contract change = ADR + versioned schema + migration tests
- Gate results (pass/fail + evidence) recorded in STATUS.md, never assumed

