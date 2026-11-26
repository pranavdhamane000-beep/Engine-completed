# Level 3 scenario readiness

The five §44 production scenarios are pending. The current A–E fixtures exercise
individual engine paths. The 1080p fixture results provide export, determinism,
and hardware evidence for those paths.

| Required scenario | Current evidence | Remaining production evidence |
| --- | --- | --- |
| Walk, run, jump and landing | Clip fixture with 15 articulated bones / 26 art bindings, TwoBone IK, ten heel/toe contact spans, valid phase-linked bakes and 384 airborne targets. The 480-tick trace measures max stance residual `0.000108 px`, min flight clearance `2.281350 px`, and landing recovery at frames 96/104/118. The production export verifies 120 frames at 24 fps, six exact decoded review frames, byte-exact frame-86 mapping and binding-to-pixel causality; lock, target, binding and pelvis-limit plants fail independently. | Task 28 independent approved frames, full production export/repeat/resource evidence and human review. |
| Weapon attack with grip, trail and impact | Test C verifies a parented prop, ordered events, and trail replay. Tasks 12–13 exercise authored grips, trajectories, and contact cues, including decoded audio and impact pixels. Task 14's GPU export proves a curved trail, foreground occlusion, disabled absence, grip-offset motion and mid-window parity. | A production export through all paths together, approved reference frames and human review. |
| Two-character attack and block exchange | Test D verifies two parent hierarchies and replay order. Task 12 verifies independent participant IDs and reaction recovery across seeking. | Two drawable rigs with synchronized contact, blocking, and a reaction driven by the combat path. |
| Dodge and roll with expression change | Test B exercises hand and face controls and the strict close-up cel. The action library defines dodge mechanics. | A full-body dodge and roll clip with an authored expression change in the same scene. |
| Cinematic reaction | Test E exercises layered camera movement, a spring, sparks, face acting, and dialogue. Tasks 20–23 verify camera movement, obstruction handling, focus, and shutter. Task 24 verifies shared offscreen playback and two-shot compositing. Task 25 verifies editable camera plans. | Live editor preview and viewport verification in Tasks 26–27. A production reaction scene with the required rig and action capabilities, reference exports, and human review in Task 28. |

The full-body solver seeds the authored pose and applies IK chains and contact locks.
The simulation compiles combat action timing and applies authored reactions, attachment
poses, secondary grip IK, and bounded separation. Prop transforms and rate-aware trails
reach the shared ordered draw path, and checkpoint replay preserves the combat pose and
bounded trail history. Task 15 supplies the versioned weighted-mesh schema, binding-command
integration and CPU skinning reference. Task 16 verified weighted-mesh rasterization
with decoded checker and trimmed-cloak exports on the RTX 3050 A. Task 17 verified
mesh buffer reuse and pose recovery after a refused allocation, seek and resize.
Tasks 18–19 added exact face fade weights and linear-light compositing for full
and masked overrides, verified in renderer and export tests on the RTX 3050 A.
Task 23's four pixel tests and eight render goldens are included in the 323
passing renderer and VFX tests. These tests establish renderer capability.
The current tree is tested through Task 28 (`engineering_valid_pending_human_review`).
`tools/verify_level3_production.ps1` passed all five §44 scenarios at 1080p ProRes on the RTX 3050 A
(two fresh-process exports + interior subrange parity + peak VRAM ~245 MiB within ~3,308 MiB budget)
and all four negative controls (`rig_disabled`, `combat_cues_suppressed`, `weights_or_assets_changed`, `camera_frozen`),
with `review.json` explicitly marking human visual review pending on all five scenes.
[Camera-post tests](../../crates/anim_render/tests/camera_post.rs) ·
[Task 23 verification](../../IMPLEMENTATION_BLUEPRINT.md)

[Full-body solver](../../crates/anim_character/src/ik/mod.rs) ·
[Combat replay tests](../../crates/anim_sim/tests/combat_replay.rs) ·
[CPU skinning reference](../../crates/anim_render/tests/skin_reference.rs)

## Fixture evidence

Run the suite after building the release headless executable. The runner checks
all five fixtures in fresh determinism processes. It exports B, C, and E twice
at 1080p and compares each complete movie. It also compares a separately rendered
range with the matching decoded frames of the full export. Test E includes an
exact PCM comparison across an overlapping dialogue cue. Test B runs strict
face-cel export.

```powershell
cargo build --locked --release -p anim_headless --bin anim_headless
pwsh -NoProfile -File tools/benchmark_level3_fixtures.ps1 -Runner D:/spare/anim_engine_target/release/anim_headless.exe -OutputDirectory D:/spare/level3_fixture_run
```

The suite records the expected production scene directories separately from the
fixture outcomes. For acceptance, each production scene still needs the
capability, seek and replay, measured resource envelope, exact export counts,
approved reference, and human review checks defined in §44.
[Production requirements](../spec/des_v3.2_extract.txt)
