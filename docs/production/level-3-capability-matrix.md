# Level 3 scenario readiness

The five §44 production scenes pass the engineering verifier at Task 28 checkpoint `7bc2aca`, but all five review records remain `pending_human_review`; production approval is not complete. The A–E fixtures exercise individual engine paths. Runtime baseline `964068a` provides committed character-pack, multi-rig, atlas-paging and morph/FFD capabilities, with native in-memory authoring controls and per-rig face target/part selection layered above it. Active-rig combat mapping is verified and committed locally. The full release gate remains pending.

| Required scenario | Current evidence | Remaining production evidence |
| --- | --- | --- |
| Walk, run, jump and landing | Clip fixture with 15 articulated bones / 26 art bindings, TwoBone IK, ten heel/toe contact spans, valid phase-linked bakes and 384 airborne targets. The 480-tick trace measures max stance residual `0.000108 px`, min flight clearance `2.281350 px`, and landing recovery at frames 96/104/118. The production export verifies 120 frames at 24 fps, six exact decoded review frames, byte-exact frame-86 mapping and binding-to-pixel causality; lock, target, binding and pelvis-limit plants fail independently. The Task 28 production verifier also passed repeat, subrange and resource checks. | Representative extra-angle/deformation art, independent approved frames and human review. The current review record has `representative_art: false`; the synthetic switched-frame parity test does not supply real angle art. |
| Weapon attack with grip, trail and impact | Test C verifies a parented prop, ordered events, and trail replay. Tasks 12–13 exercise authored grips, trajectories, and contact cues, including decoded audio and impact pixels. Task 14's GPU export proves a curved trail, foreground occlusion, disabled absence, grip-offset motion and mid-window parity. The Task 28 production verifier passed the integrated scene. | Approved reference frames and human visual review; `representative_art: true` is not an approval. |
| Two-character attack and block exchange | Test D verifies two parent hierarchies and replay order. Task 12 verifies independent participant IDs and reaction recovery across seeking. The Task 28 production scene and verifier cover two drawable rigs with synchronized contact, block and recovery. Multi-rig combat mapping provides complete active-rig socket and bone catalogs for grip attachment, reactions and contact capsules while preserving global action/contact identity. | Approved real-angle reference frames, human review and a rerun of the five-scene production verifier on the final committed tree. |
| Dodge and roll with expression change | Test B exercises hand and face controls and the strict close-up cel. The action library defines dodge mechanics. The Task 28 production scene and verifier cover a full root turn and cross-faded expression override. Per-rig face binding now follows an angle switch on one face stream. | Approved full-body reference frames and human review; different close-up artwork per rig still needs rig-qualified cel identity. |
| Cinematic reaction | Test E exercises layered camera movement, a spring, sparks, face acting, and dialogue. Tasks 20–25 verify camera movement, obstruction handling, focus, shutter, shared playback, two-shot compositing and editable plans. Tasks 26–27 implement live preview and surface presentation. The Task 28 production verifier passed the three-layer reaction scene. | Manual live-viewport inspection, approved reference exports and human review; different close-up artwork per rig still needs rig-qualified cel identity. |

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

## Committed production upgrades after Task 28

- `eea4828`: deterministic single/all-rig character-pack import, asset-first persistence CLI and general per-part cel tables.
- `466af6f`: one-actor multi-rig selection, inactive-art culling, active-only simulation, contact reacquisition, topology invalidation and inherited `physical_depth`.
- `5b8ce90`: one-frame velocity/history invalidation on general cel, face-cel and asset changes.
- `0d622fa`: deterministic multi-atlas pages, per-draw bind-group switching, accounted GPU pages and cross-page render/export proofs.
- `964068a`: persistent morph/FFD deformation before weighted skinning, unchanged UVs/ABI/WGSL, triangle-flip refusal and undoable authoring.
- Current per-rig face slice: optional `CharacterBinding.face` target/parts, one active pair for framing/deform/cel/cull, one continuous face/blink stream, atomic authoring commands, and playback/export pixel proofs.
- Multi-rig combat mapping provides complete rig catalogs, atomic undo, active-rig grips, reactions and contact capsules, continuous combat identity, and checkpoint and export parity. The combined affected suites passed 932 tests with 1 ignored.
- Rig-specific close-up cel lookup selects angle-specific image assets from the active face binding, with one shared face timeline and override library.

`tools/verify_level3_production.ps1` passed all five §44 scenarios at 1080p ProRes on the RTX 3050 A
(two fresh-process exports + interior subrange parity + peak VRAM ~245 MiB within ~3,308 MiB budget)
and all four negative controls (`rig_disabled`, `combat_cues_suppressed`, `weights_or_assets_changed`, `camera_frozen`).
That result belongs to `7bc2aca`, predates `eea4828..964068a`, and must be rerun on the final committed tree.
Every `review.json` still has `status: pending_human_review`, `approved_by: null` and `approved_utc: null`.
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
