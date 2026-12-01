# HANDOVER — 2D/2.5D Animation Engine (spec v3.2)

**Project root**: `Fight animation/animation_engine/`
**Branch** main. The committed character-pack pipeline includes multi-rig switching, atlas paging, FFD and morph deformation, native authoring, per-rig face binding and multi-rig combat mapping.

**Current production capability (2026-11-29).** Committed upgrades are `eea4828` pack import/persistence/cels, `466af6f` multi-rig switching and physical depth, `5b8ce90` cel/face velocity history, `0d622fa` deterministic atlas paging, `7644688` native authoring controls, and `5f0d344` per-rig face binding. The desktop app has a native in-memory Character authoring window, and each character rig can carry its own face target/parts while one face/blink stream continues across switches. Active-rig combat mapping resolves grip sockets and bones while preserving global combat timing. The combined affected suites passed 932 tests with 1 ignored, including switched-rig export parity. Workspace Clippy completed with 27 warnings. The workspace all-targets and formatting checks passed.

**2026-11-30.** Rig-specific close-up cel lookup is verified and committed locally. The active face binding resolves shared cel names to its own image IDs in desktop playback and headless export. 59 focused tests passed, including exact switched export parity against an independent standalone reference.

**Historical WP23 phase detail (through 2026-11-26).** The list below is retained as the original task evidence. Its “working tree” and “uncommitted” labels describe that earlier snapshot, not current HEAD. Tasks 05–28 added:
- Task 05: Pure full-body IK solve (`solve_full_body`, 4 solver kinds)
- Task 06: Ground contact + stabilization (`GroundPlane`, `GroundContact`, bounded pelvis)
- Task 07: Sim tick solve + checkpoint (`anim_sim` character stage, 55 tests)
- Task 08: Rigid bone attachment to artwork (`CharacterFrame.world_affines`, decoded-pixel test)
- Task 09: Locomotion project → contact acceptance scene (CharacterBinding in clip builder, manifest.json)
- Task 10: Versioned combat schema, commands and domain load adapter
- Task 11: Exact action timeline, once-only triggers and weapon transitions
- Task 12: Combat simulation, reactions, attachments and checkpoint replay
- Task 13: Subframe contact audio and posed impact effects
- Task 14: Rate-aware prop trail through sorted GPU ribbon buffers; checkpoint-policy hash repair later committed in `7bc2aca`
- Task 15: Weighted mesh schema/commands and CPU skinning reference; weight/depth/history repairs later committed in `7bc2aca`
- Task 16: Indexed weighted-mesh export with stable atlas UVs and painter order
- Task 17: Scoped submitted mesh history, bounded GPU buffer growth and stable output after failures, seeks and resizes
- Task 18: Exact face fade weights and endpoint drawing with strict selection preserved
- Task 19: Full and masked face fades composite premultiplied HDR color before tone mapping
- Task 20: Shared exact authored-camera sampler, versioned movement/shot DTOs and reversible `SetShotBoard` commands
- Task 21: Fixed-tick camera evaluation with solved subject geometry, authored lens and motion inputs, and replayable history
- Task 22: Swept planar camera clearance against declared scene colliders, ordered sight-line candidates, and explicit fallback diagnostics
- Task 23: Typed camera focus and shutter reach linear HDR through sorted positive-depth and velocity attachments
- Task 24: Canonical playback for desktop and export, per-shot replay, and linear HDR transition compositing with independent camera optics
- Task 25: Action-aware camera proposals with protected edits, exact cut ordering and revision-checked undoable publication
- Task 26: Live editor document and transport driving the offscreen preview with revision-safe caching, `--scene` selection, Space play/pause toggle and Ctrl+Z/Y undo/redo
- Task 27: Live `wgpu::Surface` viewport presentation via `present.wgsl`, letterboxing, resize/zero-size suspension, surface loss recovery, paused-no-spin redraws and offscreen-vs-export parity
- Task 28: Generated all 4 remaining §44 production scenes + `review.json` records, added `tools/verify_level3_production.ps1` with 4 negative controls, wired into `tools/verify_release.ps1`, and passed `verify_level3_production.ps1` + `verify_release.ps1 -SelfTest` (`engineering_valid_pending_human_review`)

**Historical WP23 Blueprint progress (Tasks 01–28, status at 2026-11-26):**

| Task | Status | Commit | Notes |
|------|--------|--------|-------|
| 01. Record baseline | ✅ | `6330603` + `D:\spare\e3_baseline_ref\BASELINE.md` | 120-frame ProRes export, apex clipping (head y=0 at frame 86) |
| 02. Break dependency cycle | ✅ | `62f51eb` | `FaceStreamState` → `anim_project`; `anim_character`/`anim_combat` no longer depend on `anim_sim` |
| 03. Character binding schema | ✅ | `9e45bce` | `CharacterBinding` in `anim_project`; 13 tests pass, including weighted-skin validation |
| 04. Character commands | ✅ | `1138bdd` | 9 commands; 10/10 tests pass; exact inverses |
| 05. Pure full-body solve | ✅ | `940b448` | `solve_full_body`; `ik_truth` 18 + `ik_stubs` 2; all 4 solver kinds |
| 06. Ground contact + stabilization | ✅ | `d8dcb85` | `GroundPlane`, `GroundContact`, cumulative bounded pelvis and inferred two-bone re-solve; 12 tests |
| 07. Sim tick solve + checkpoint | ✅ | `252c73f` | `anim_sim` character stage; 55 tests; determinism pin unchanged |
| 08. Rigid bone attachment | ✅ | `77db7ec` | `CharacterFrame.world_affines`, decoded-pixel test `rig_pixel.rs`, plant proof |
| 09. Locomotion → contact scene | ✅ acceptance complete | `3c16ed3` | 15 articulated bones / 26 art bindings, ten heel/toe contact spans, 384 airborne targets, valid phase-linked bakes, 480-tick trace, production-pixel controls and four mutation plants; manifest.json |
| 10. Combat schema | ✅ completed | `de65d5b` | Complete combat operands and validation; candidate-validated commands, eleven registry routes and production load adapter; schema 10/10, commands 5/5, adapter 2/2; not full-gate certified |
| 11. Compile action timing | ✅ | `de65d5b` | `CompiledTimeline::compile` (v4) with exact rational frame units, rich once-only triggers, canonical occurrence ids and compiler-enforced weapon transitions; `anim_combat` 67 passed / 0 failed |
| 12. Combat simulation | ✅ | `de65d5b` | Authored reactions, prop attachments and trajectories, off-hand IK, bounded correction, checkpoint replay, prop draw extraction. Fourteen replay tests and one render extraction test pass. |
| 13. Contact audio and effects | ✅ | `de65d5b` | Exact subframe PCM, ceiling-tick sprite at the posed contact point, missing-asset refusal, and matching full/partial exports. `combat_cue` 2/2 and `export_pipeline` 30 passed / 1 ignored. |
| 14. Prop trail in sorted scene | ✅ completed; repair uncommitted | `de65d5b` initial path + working tree | Real ordered-pass ribbon buffers, painter-layer occlusion, grip-shift and warm-up parity; checkpoint hash covers `clear_on_detach` and `break_distance`, algorithm version 2; `combat_replay` 14/14 and GPU trail export 1/1; not full-gate certified. |
| 15. Mesh binding + CPU skinning reference | ✅ completed; repairs uncommitted | `de65d5b` initial path + working tree | Weight-sum tolerance, FK/seed depth, mesh/rigid perspective depth and full-geometry topology history repaired; `skin_reference` 11/11, `ik_truth` 18/18, `character_replay` 7/7; not full-gate certified. |
| 16. Weighted mesh rasterization | ✅ complete in working tree | working tree | Shared frame extraction, real GPU budget at export, two decoded-pixel tests on the RTX 3050 A, including the trimmed cloak. |
| 17. GPU mesh memory and history | ✅ complete in working tree | working tree | RTX 3050 A Vulkan: 120 frames on one 320-byte buffer pair, tested budget refusal and recovery, seek/resize pixel parity, and same-capacity index updates. |
| 18. Exact face fade sampling | ✅ complete in working tree | working tree | Shared rational publication, inclusive ranges, strict and asset checks at zero weight, and decoded endpoint parity on the RTX 3050 A. |
| 19. Face fade compositing | ✅ complete in working tree | working tree | RTX 3050 A: linear RGB and alpha, masked foreground and weighted eye, budgeted HDR targets, exact midpoint ownership, and matching full/range exports. |
| 20. Shared camera sampler + advanced inputs | ✅ complete in working tree | working tree | Exact E3 parity, typed versioned movement/shot data, full-UUID collision guards, save/reopen, revision and exact undo; workspace 1566 passed / 0 failed / 3 ignored. |
| 21. Evaluate movement at fixed ticks | ✅ complete in working tree | working tree | `anim_camera` 241/241. Covered world geometry, lens and protected channels, canonical impacts, shot timing, replay and cut history. |
| 22. Camera collision and occlusion | ✅ complete in working tree | working tree | 27 movement and 183 camera unit tests pass. Both required negative controls fail their numeric assertions when planted. |
| 23. Camera lens and post pixels | ✅ complete in working tree | working tree | 323 renderer and VFX tests, including four RTX 3050 A pixel tests and eight render goldens. Both required shader negative controls failed their pixel assertions. |
| 24. Share frame assembly, camera replay and two-shot compositing | ✅ complete in working tree | working tree | Desktop and export use the same playback recipe. Tests cover per-shot camera history, solved motion inputs, shared face blink, linear HDR per-view optics, decoded range parity and desktop readback parity. |
| 25. Action-aware planning and protected edits | ✅ complete in working tree | working tree | Frozen playback samples, exact cut arbitration, perspective and orthographic framing, saved protected edits, atomic publication, and incremental/full parity. |
| 26. Live preview session | ✅ complete in working tree | working tree | `EditorSession` exposes `document()`, `revision()`, `playback_generation()`. `Preview` caches by revision/generation/manifest digest/scene/frame/size/quality, reloads on edits/undo/redo, and supports `--project PATH [--scene SCENE_ID]`. `anim_app` 12/12, `frame_parity` 11/11, `anim_editor` all suites pass. |
| 27. Viewport presentation | ✅ complete in working tree (manual window visual check pending) | working tree | `wgpu::Surface<'static>` on `Arc<Window>`, `present.wgsl` blit with sRGB-safe transfer and aspect letterboxing, resize/zero-size suspension, `Lost`/`Outdated`/`Timeout`/`OutOfMemory` handling, paused-no-spin `WindowRouter`, scene cycling (`PageUp`/`PageDown`), `Home` seek; `anim_app` 15/15 pass. |
| 28. Release and production acceptance | ✅ engineering complete in working tree (human review & full unskipped release gate run pending) | working tree | Added `level3_{basic_weapon_attack,two_character_exchange,dodge_roll_expression,cinematic_reaction}`, `review.json` on all 5 scenes, `tools/verify_level3_production.ps1` (5/5 1080p ProRes repeat+subrange parity on RTX 3050 A, peak VRAM ~245 MiB / budget ~3,308 MiB, 4/4 negative controls), wired into `tools/verify_release.ps1`; `verify_release.ps1 -SelfTest` passed. |

**Task 12 validation:** `cargo test --locked -p anim_sim --test combat_replay` measured 13 passed / 0 failed after authored frame-unit durations were converted to seconds with `frames_to_seconds`. Both deliberately disconnected paths (attachment output, reaction bone offset) failed their own numeric assertions before being restored. The full workspace suite measured 1530 passed / 0 failed / 3 ignored across 125 suites. No release gate has run against this tree.

**Task 13 validation:** `cargo test --locked -p anim_headless --test export_pipeline combat_cue` measured 2 passed / 0 failed, and the full `export_pipeline` suite measured 30 passed / 0 failed / 1 ignored after the fixture migrated from second-valued durations (1/4, 1/12) to frame units (6, 2). Both headless contact export tests passed after restoring the two deliberately disconnected routes. No release gate has run against this tree.

**Task 14 validation:** `anim_combat` 42/42, `combat_replay` 14/14, checkpoint-version 6/6, and the GPU `combat_trail` export test 1/1 passed. The new checkpoint-policy test failed before the encoder change and passes after `clear_on_detach` and `break_distance` were added to the canonical hash; `SIM_ALGORITHM_VERSION` is now 2. The repair and documentation are uncommitted; no release gate has run.

**Task 15 validation:** `ik_truth` 18/18, `character_replay` 7/7, `skin_reference` 11/11, rigid-attachment unit tests 11/11, schema 13/13 and commands 10/10 passed. The full workspace measured 1538 passed / 0 failed / 3 ignored across 125 suites; format is clean and normal workspace Clippy passed with existing warnings. Failing-first tests proved the weight-sum, FK-depth, seed-depth, camera-sign depth and topology-history defects. Repairs and documentation are uncommitted; no release gate has run.

**Task 16 validation:** Both weighted-mesh export tests passed on the NVIDIA RTX 3050 A. The full export suite passed 32 tests with 1 ignored, and the skin reference and rigid-rig export tests passed 11/11 and 1/1. The saved cloak weight edit changed 287 decoded pixels. The full release gate remains pending.

**Task 17 validation:** `anim_render` passed 235 tests, including all eight existing GPU goldens. `character_clip` passed six tests with the fixture generator ignored. Both Task 16 weighted-mesh export tests passed again on the RTX 3050 A. Two translucent meshes held one 320-byte GPU buffer pair for 120 frames. Budget refusal preserved the last submitted image and pose, while seek, resize and renderer recreation matched fresh pixel readbacks.

**Task 18 validation:** `anim_project` and `anim_scene` passed 168 tests. The renderer mask test verifies that zero weight keeps all base parts. The headless export suite passed 35 tests with one fixture generator ignored, including the three new face fade cases. The RTX 3050 A endpoint readbacks match between full and range exports. Intermediate weights still require Task 19 compositing.

**Task 19 validation:** The renderer suite passed 238 tests, including all eight existing GPU goldens. The export suite passed 35 tests with one fixture generator ignored. On the RTX 3050 A, the raw HDR tests verified the full and masked midpoint, alpha, weighted-eye geometry, depth and motion ownership, and allocation refusal and resize. Decoded full and range fade exports matched each other, and the measured interior pixels matched the independent RGB reference exactly.

**Task 20 validation:** `camera_commands` passed 2/2, authored sampler/conversion 7/7, camera schema 5/5, full `anim_camera` 231/231, full `anim_project` 127/127, and `export_pipeline` 35 passed / 1 ignored. The repeated full workspace run measured 1566 passed / 0 failed / 3 ignored across 126 suites. Format and diff checks are clean; focused Clippy passed with only pre-existing warnings. Save/reopen, revision, invalid-input atomicity and exact board undo/redo are covered. Implementation and evidence are uncommitted; no release gate has run.

**Key findings:**
- Baseline Task 01 recorded apex clipping at frame 86; the current Task 09 1080p decoded review-frame test confirms artwork stays below the top edge, with full human visual review still pending
- `FaceStreamState` relocation verified byte-identical checkpoint payloads (`eeee333cf10d...`)
- Character binding schema validates tree structure, positive lengths, solver params, foot-only contacts, cross-character pivot uniqueness
- Character commands: 9/9 tests pass (nil-binding-insertion and wrong-inverse bugs fixed)
- Full-body solve: scratch solve → blend → terminal orientation → owner-root composition → socket resolve
- Ground contact: cumulative bounded pelvis translation replaces ancestor-stretching; inferred two-bone chains are re-solved; `Condition` release refused
- Rigid attachment: `solvedPivot × inverse(authoredPivot) × authoredArt` full affine; identity oracle; non-invertible pivot refused
- Clip builder: 15 articulated bones / 26 art bindings, child-directed segment lengths, TwoBone IK, ten heel/toe contact spans measured from opaque sole pixels, 384 airborne target keys, valid phase-linked bakes and bounded reach-aware pelvis correction
- Seed from authored pose: `CharacterState.seed_from_worlds` implements `local = inverse(rest) × inverse(parentWorld) × pivotWorld`; plant proves load-bearing
- Combat schema: 11 commands (SetCombatData, SetCombatSequence, RemoveCombatSequence, UpsertWeapon, RemoveWeapon, UpsertGrip, RemoveGrip, UpsertWeaponTrack, RemoveWeaponTrack, UpsertCorrectionProposal, RemoveCorrectionProposal) with exact inverses; full validation against scene
- Action timing: `CompiledTimeline::compile` (v4) uses exact rational frame units, once-only Entry/Release/Reaction/Contact triggers with derived occurrence ids, canonical ordering and compiler-enforced weapon transitions; `step_weapon_state_recorded` enforces transitions with the bound entity as source.
- Prop trail: rate-aware bounded tip history feeds beveled ribbon geometry through real ordered-pass GPU buffers; the export test proves painter-layer occlusion, disabled absence, grip-offset motion and warm-up parity. Checkpoint hashing now includes both discontinuity policy fields.
- Skin reference: the oracle enforces weight-sum tolerance; FK/seeding preserve depth; mesh and rigid art share perspective depth deltas; topology history covers all geometry-defining data.
- Task 20: `anim_camera::authored` owns the exact base sampler; typed movement/shot data excludes runtime stream keys, validates disabled-layer finiteness and uses a scene-wide full-UUID collision registry.

**Task 21 validation:** `cargo test --offline --locked -p anim_camera` passed 241 tests, including 30 camera truth and 17 movement tests. The blueprint audit tests each of the 14 supported layers against a disabled control and verifies different rack targets, exact lens endpoints, authored roll velocity, and same-camera cut resets. The evaluated controller accepts solved art corners, weighted mesh vertices, subject velocities and canonical impacts at the camera boundary. Export and preview adoption is Task 24. No release gate has run.

**Task 22 validation:** The camera movement suite passed 27 tests and the camera library suite passed 183 tests. Tests cover the declared scene lookup, circle/capsule/plane sweeps, exact unpadded and world-space padded ellipsoid queries, reordered ID ties, overlap, cut history, collinear and zero-length sight lines, ordered non-unit offsets, missing versus empty sources, and blocked fallbacks. Removing the declared collider lookup changed the tested correction from x=-1.25 to x=5. Substituting (+1,+1) for the authored offsets failed the expected (.25,-1.5) position assertion. Both plants were restored. The new path is available at the evaluated camera boundary. Preview and export adopt this boundary in Task 24.

**Task 23 validation:** All four camera post tests passed on the RTX 3050 A (Vulkan). The normal renderer draws sorted depth and velocity attachments only for active optics. Raw depth reads 3 and 9 at the two cards and zero behind the eye; rack focus changes the corresponding inner-texel contrast. Shutter pixel and velocity tests cover rigid and weighted art, camera motion, zero and 180 degrees, cut and seek resets, preserved alpha, and full-preview/export parity. A one-frame post span is resolved by exact FramePos when ticks per frame is four. Numeric parameters on generic post requests still refuse, and the pinned profile applies with no typed optics. The renderer consumes the movement optics contract. Task 24 owns fixed-tick camera session assembly in desktop preview and headless export.

The restored shaders passed `cargo test --offline --locked -j 2 -p anim_render -p anim_vfx --no-fail-fast --quiet` (323 passed, zero failed or ignored). Both shader controls had failed their intended pixel assertions. `cargo check --offline --locked -p anim_headless -p anim_editor --all-targets --quiet` passed. The full release gate remains pending.

**Task 24 validation:** Playback passed 8 tests, export passed 20, and the headless
export pipeline passed 36 with one fixture generator ignored. The desktop app
passed 8 tests, including offscreen pixel parity with the export recipe after
a seek. All 5 camera optics tests passed on GPU, including independent focus
before HDR compositing, nested face fades, and exact wipe endpoints. The new
headless test decodes a two-shot export and matches frames 3–4 against a
separate range export byte for byte. The replay tests distinguish same-camera
views by their previous matrices and detect missing preroll. They also cover
inactive trauma, match-cut tolerance at a subframe, and two face LODs using
one blink stream. The workspace all-targets check, formatting check and Git
whitespace check passed. The full release gate remains pending.

**Task 25 validation:** All five affected crate suites passed (camera, playback,
commands, project, and simulation). The six choreography tests cover exact cut
spacing and tie order, compulsory cuts, subject precedence, framing at two
aspects, protected cuts, screen direction and incremental parity. Three
planner surface tests cover dry-run purity, one-step undo/redo, save/reopen,
repeat no-op and transaction refusal. Playback checks a saved protected
position in the running camera, and simulation checks timing-linked starts
and contacts without cues. Headless export passed all 36 active tests (one
fixture generator ignored). Workspace compilation across all targets,
formatting, and the Git whitespace check passed.

**Next action:** make animations using the current engine and the [Itachi pack](artifacts/itachi-character-pack/README-v2.txt). The measured rig-switch comparison and one knee-width check have passed. Per D-26, defer formal art, live-viewport and five-scene reviews, the production verifier, and the full unskipped release gate until release sign-off is requested.

**Release certification:** no current-tree certification is claimed. The E3 certification at `81415aa` remains historical. The latest affected suites and workspace compilation pass, but the full unskipped gate and human visual review remain open.

**Evidence locations:**
- Baseline: `D:\spare\e3_baseline_ref\BASELINE.md` (frame measurements, hashes, commands)
- Task 02 checkpoint probe: identical payload SHA `eeee333cf10d...` across move
- Task 03: `crates/anim_project/tests/character_schema.rs` 13 tests pass
- Task 04: `crates/anim_commands/tests/character_commands.rs` 10/10 tests pass
- Task 05: `crates/anim_character/tests/ik_truth.rs` 18 tests; `ik_stubs.rs` 2 tests
- Task 06: `crates/anim_character/tests/ground_contact.rs` 12 tests
- Task 07: `crates/anim_sim/tests/character_replay.rs` 7 tests; determinism pin `56b867728e31809b...`
- Task 08: `crates/anim_headless/tests/rig_pixel.rs` decoded-pixel test + plant
- Task 09: `crates/anim_test_support/tests/character_acceptance.rs` 9/9 pass; `character_clip.rs` 5 pass / 1 ignored; 480-tick trace max stance residual `0.000108 px`, min flight clearance `2.281350 px`; production export proves 120 frames at 24 fps, exact frame-86 mapping and binding-to-pixel causality; full workspace tests measured 1518 passed / 0 failed / 3 ignored at acceptance; forced Clippy 16 warning lines vs ceiling 44; dead surface 2826 / 1332 / 1402 / 92 at acceptance; SelfTest passes; `benchmarks/scenes/level3_walk_jump_landing/manifest.json`. Current committed-tree measurements (`de65d5b`): workspace 1530 passed / 0 failed / 3 ignored across 125 suites; Clippy 16; dead surface 2828 / 1332 / 1405 / 91.
- Tasks 10–13: combat schema/timeline/simulation/contact-cue suites recorded in STATUS; `combat_replay` 14/14 and `export_pipeline` 30 passed / 1 ignored
- Task 14: `crates/anim_headless/tests/export_pipeline.rs::combat_trail_renders_curve_in_painter_order_and_replays`; checkpoint-policy regression in `combat_replay.rs`
- Task 15: `crates/anim_render/tests/skin_reference.rs` 11/11; `ik_truth.rs` 18/18; `character_replay.rs` 7/7; rigid-depth unit test in `draw_bones.rs`
- Multi-rig combat mapping: `crates/anim_project/tests/combat_rig_bindings.rs`, `crates/anim_commands/tests/combat_commands.rs`, `crates/anim_sim/tests/combat_rig_variants.rs` and `crates/anim_headless/tests/combat_rig_pixel.rs`

**Known issues from Tasks 01–09 (all resolved):**
1. ✅ `SetCharacterBinding` apply path lost `rig_id` — fixed: `None` now removes instead of inserting a nil binding
2. ✅ Socket add/remove inverse variants were wrong — fixed: add→remove, remove→add with restored spec
3. ✅ Workspace GPU golden tests fail on IntegratedGpu — environment issue (RTX 3050 not powered), not a code bug
4. ✅ `compile_character` built skeleton from rest only, not authored pose — fixed: `seed_from_worlds` in `CharacterState`
5. ✅ Empty target lists refused by validator — fixed: don't insert empty `targets` map; contact locks drive at runtime

**Commands to run:**
```powershell
$env:CARGO_TARGET_DIR='D:\spare\anim_engine_target'
$env:TEMP='D:\spare\gate_tmp'; $env:TMP=$env:TEMP; $env:TMPDIR=$env:TEMP
cargo test --locked --workspace  # all green
cargo test --locked -p anim_commands --test character_commands  # 9/9 pass
cargo test --locked -p anim_test_support --test character_clip  # 5/5 pass
```

**Prior phase — 2026-11-21**. E2 and E3 are complete and certified: E3 passed the full unskipped
release gate on `81415aa` (28m54s, 1394 tests per suite, zero SKIPPED, ninth consecutive in-run
staging) — STATUS item 49 and the Gate log table carry the numbers. The post-commit audit recorded
four open items it did NOT fix, because a code edit after the run would invalidate the certification:
the stale `SceneContent::NotSynthesized` wording in `anim_headless/src/determinism.rs:221` (plus the
dead alternative arm in its test), B/C/E manifest triples now derived from the measurement with the
§20.13 targets retargeted to fit, no structural check for B/C/E in `scene_content_truth.rs`, and
`--gpu-telemetry` having no gate coverage. WP23 camera and face work is recorded in [ADR-0035](docs/adr/0035_authored_camera_export.md) and STATUS items 38–49. Task #14 added original fixture art and populated
Test B, C, and E projects under `benchmarks/scenes`. B uses a keyed finger hierarchy,
face channels, a viseme cue, and an exact-frame close-up cel. C uses a parented
grip socket and a particle trail emitted at the evaluated prop tip. E uses
perspective layers, a spring-driven chime, sparks, and a synthetic dialogue cue.
Headless export now mixes cues across the requested range and preserves earlier
cues that overlap a mid-shot start.

Regenerate the benchmark inputs from the repository root with
`cargo test --locked -p anim_test_support --test scene_content_truth regenerate_frozen_fixtures -- --ignored`.
The normal test compares the regenerated project, manifest, and asset objects
with the checked-in fixture. The manifests count actual properties, including
static offsets and scale, so the node/track/event totals are B 6/13/3,
C 4/6/4, and E 10/30/8.

Task #30 is **partially complete**. Today’s fixture and hardware validation is recorded below. Full §44 production acceptance remains open because dedicated production scenes, representative assets, approved frame/PCM references, and human review are not complete. See [ADR-0035](docs/adr/0035_authored_camera_export.md) for E3.
The first hardware baseline is recorded in
`D:/spare/level3_test_e_baseline/BASELINE.md`. The repeat runner
`tools/benchmark_test_e.ps1` produced byte-identical 1080p Test E movies on the
RTX 3050 A. Peak exporter RAM was 318 MiB and sampled DXGI local usage was
245 MiB against a minimum sampled budget of 3308 MiB. The production scenes and their acceptance checks remain pending.

The [Level 3 readiness matrix](docs/production/level-3-capability-matrix.md)
tracks the five pending production scenes. The target-hardware fixture suite
in `tools/benchmark_level3_fixtures.ps1` passed replay checks for A–E and
1080p repeat and mid-scene export checks for B, C, and E. Test E also matched
dialogue PCM sample for sample. The full exports peaked at 318 MiB exporter
RAM and 245 MiB sampled GPU memory. Results and the source checkpoint are in
`D:/spare/level3_fixture_verified/REPORT.md`. Full-body pose/contact integration,
the Task 15 mesh reference, Task 16 rasterization and Task 17 mesh history and
memory validation are complete in the working tree.

Combat runtime integration is committed (`de65d5b`) and covered by the measured
suites above; no release gate has run against this tree. Task 15's weighted-mesh
schema, command integration and CPU reference are complete in the working tree,
along with Task 16 rasterization and Tasks 18–19 face cross-fades. Editor camera
preview and advanced camera movement remain open.

**E2 handover — 2026-11-21**: the WP23 face line is CLOSED through ADR-0032 and packaging is
proven in-run. STATUS items 38→48 in order: E1a (cel resolution → export → pixels), E1b-1
(#37 `SetFaceParts` + the non-degenerate cull pixel test), E1b (#39 `Test-PackageProvenance` +
in-run staging — the strict gate now stages and certifies its OWN package, five consecutive
zero-waiver certifications since `0549937`), E1c (#29-a: the solver runs in production behind
`export --strict`, ADR-0030), E1d (#29-R4: deformed parts render through the versioned zone
table and `draw_bones.rs`, ADR-0031), E2a (#29-R2: the blink stream is checkpoint data through
a gated append — every pinned digest measured UNCHANGED, ADR-0032), E2b (spec line 724 wired:
`prepare_export` now load-bearing, face stream warmed across skipped frames, ADR-0033), E2c
(blink epoch authoring command, ADR-0034). Face-line tail, each named in its ADR: camera-fed LOD inputs, cross-fade + `face.wgsl`, body skinning. Next queue: camera-first integration (unblocks LOD),
#32 waits on his re-baseline call; #31 publication — bundle
`D:\spare\backup\engine_088de80.bundle` is 12 commits stale as of `ec1f907`, re-bundle before
trusting it as recovery.
**Prior phase — 2026-11-19**: WP23 Task 1, the export spine, is ACCEPTED and CERTIFIED.
A second session built it from `HANDOVER_ASTRA.md`; it was reviewed with plants (verdict:
architecture accepted, state rejected — clippy red, an editor test red, three checks that
could not fail), then hardened in `7dd1178`/`22cda40` and certified by
`tools/verify_release.ps1 -AllowUnstagedBinaries` returning `GATE PASSED WITH 1 SKIPPED
CHECK(S)` with `long export completed (53504 bytes, 600 frames, adapter DiscreteGpu: …)`.
**`-SkipLongExport` is no longer part of a certified run** — for the first time the gate
actually exports a real scene. ADR-0024 holds the decisions, the contract changes and the
remaining residuals; `HANDOVER_ASTRA.md` §4 is marked superseded. Historical next step at that time: Slice E1 (face→render,
`anim_camera`/`anim_combat` into the product, VFX arena truth — the artwork substrate they all need
landed first, as Slice E0), Slice F (§44 Level 3),
Slice G (packaging). **Done since then:** Slice C closed #22 + #21 (ADR-0025 — the mixer
normalises, preserves stereo, fades in both directions and decides exhaustion against the
asset's real length; `write_wav` honours `range.start`; the export's audio-cue refusal was
deleted and replaced by a test that reads non-silent, stereo, unsaturated PCM back out of
a published container). Slice D closed #20 (ADR-0026 — `ExportSettings.readback_slots` is
the ring's live capacity, echoed in `ExportReport`, byte-invariant across 1/3/8 and refused
at 0; the runner's slot clause is now explicitly scoped, and its stale `readback_note`
rationale was corrected). **Slice E0 landed and is certified (ADR-0027, gate row at `243c994`):
the renderer now samples artwork.** Before it, every exported pixel in the product's history was
a flat tint — `InstanceData` had no texture field, the only `texture_2d` in the WGSL set read
render targets, and `decode_png_rgba8` had zero callers outside `anim_assets`. There is now a
padded RGBA8 atlas (`anim_render::texture::pack_atlas`, layout keyed by `AssetId`), `DrawItem.asset`,
`InstanceData::uv_rect` (160→176 bytes, generated WGSL block), a 1×1 transparent fallback bound at
init so "no artwork" stays a data condition, and a test that reads a 4×4 test card out of a published
ProRes frame with a 1×1-white-PNG negative control beside it. Zero golden/digest/artifact movement.
**Slice E1 starts from measurements rather than from the roadmap's wording:** `bake_vfx_plan`
([crates/anim_render/src/lib.rs:118](crates/anim_render/src/lib.rs)) has **zero callers, in `src` or
in `tests`** — the arena is only ever built by `pack_packets` from the particles/secondary helpers;
`eval_face` is called only from two in-crate tests and `crates/anim_character/tests/face_pipeline.rs:54`;
and **no crate in the workspace declares `anim_camera` or `anim_combat` as a dependency at all**, so
`CameraUniforms` and `view_projection_matrix` have no consumer outside their own crate (both crates sit
on the `tools/unlinked_crates_allowed.txt` allowlist from ADR-0023 item 9 — this is the revisit
condition being paid). Face cels DO exist on the CPU side — `eval_face` step 10 builds a cel key and
`select_face_cel` returns an override key inside `FaceSolution` — but nothing carries that key to
`DrawItem.asset` / `uv_rect`, which is exactly the seam E0 was built to make possible.
**Slice E1a-1 landed and is certified (ADR-0028, gate row at `62895ca`):** the command
`AddFaceCelOverride` used to store `key -> cel` and discard `id`, `range`, `layer`, `blend`,
`cull_mask` and `priority`, and the existing test could not see it because it asserted the name
was reachable and that undo restored a container the record had never entered. `FaceData.overrides`
now holds the records (ascending by id, `skip_serializing_if` so no saved byte moved). **UPDATE 2026-11-20:** E1a-2b/2c landed as ANOTHER session's uncommitted diff and was audited here before acceptance (backup `D:/spare/backup/incoming_facecel_on_15a868f_20261119T202312Z.patch`): the export calls `publish_face_cel` per frame and `face_draw::apply_face_cel` puts the resolved asset on the frame, both proven fail-capable by plant; workspace 1346/0/2; clippy ratcheted 47->44 for real; dead-surface consumed-cross-crate 1106->1116, which is the number ADR-0029 D6 demanded move. PARTIAL cels persist (`FaceData.parts`) and REFUSE - they do not draw. `cull_mask` still has no consumer, and `apply_face_cel`'s CPU error is mislabelled `GpuRenderFailed` (open). See STATUS item 38.

**E1a-2 is
the rest, and it is named by the spec's own file list:** the selection rule (range + priority +
LOD), `crates/anim_render/src/face_draw.rs`, and WP19's refusal "Missing L0 cel key blocks strict
export" — until then the mask is stored but inert, which ADR-0028 D6 records as an open boundary
rather than a completed feature.
Remaining open items for the E1a-2 implementation work described in this historical handoff:\n\n
**Last verified**: 2026-11-18, task #13 slice (previous full-gate row: commit `7a06732`, log `D:/spare/logs/full_gate_1708c73.log`; the backslashes in that path had been eaten by an earlier PowerShell write and left a form-feed byte in this file — repaired, and paths here are now written with forward slashes so the next string interpolation cannot repeat it). **WP22 Tier 3 CLOSED — 11 of 11 items (ADR-0023), task #13 half-closed (ADR-0023 §8). Spec §20.12 end-to-end gate for this slice: 1 check FAILED that this slice owned (the orphan register went stale — see below), and it is now fixed and re-measured; the 2 checks still refusing are the standing user-decision items — `benchmarks/scenes/long_export/long_export_project.anim.json` does not exist, and no packaging tree is staged — which the gate reports as failures rather than absorbing into "passed" (earlier green runs got there by passing `-SkipLongExport -AllowUnstagedBinaries`, and the banner quoted those two as skipped).** The stale-register failure is the ratchet working: `tests/scene_content_truth.rs` began calling `determinism::frozen_scene_path()`, the item stopped being an orphan, and `tools/orphan_exports.txt` still listed it — pruned, header re-measured to 2551 declared / 1045 cross-crate / 1411 internal-only / **95** orphans, name-for-name diff showed exactly one departure and no new orphan. WP00 CAPABILITY PROBES ARE NOW GATE-INVOKED (they never persisted a report until 2026-11-18; the gate had been parsing hand-made redirects dated 2026-11-04 - ADR-0023 §7 follow-up), 3 of 11 bin targets remain allowlisted. **Per-step workspace gate GREEN** (fmt=0 / clippy=0 errors + 47 warnings == the frozen ceiling in `tools/clippy_warning_ceiling.txt` / test=0, **1270 tests**; wp00_gpu pre-gate = DiscreteGpu (RTX 3050 A, Vulkan), compute_readback_verified; G5 goldens 8/8 + smoke 2/2 live — **zero golden movement**). **ONE writer from 2026-11-17: the user stopped the parallel sessions — this checkout, branch `main`, single agent; no other session may write here, and no work is "done elsewhere".** WP22 **Tier 2** engine-semantics repair pass COMPLETE (ADR-0022, 26 commits, zero golden movement, 12 named debts); WP22 **Tier 3** blind-spot closures **10 of 11 items CLOSED** (ADR-0023, 2026-11-17, verification-only: registers + gates; WGSL layouts single-source BY CONSTRUCTION — T3.11 merged from branch `tier3-wgsl`); **T3.goldens is OPEN and re-queued here as single-writer work** — the golden rebuild another session reported never reached this repository (see the handover-measurement rule in ADR-0023). Build cache lives at `D:\spare\anim_engine_target` (2026-11-15 migration; the 37 GB C: cache was purged with explicit user approval — `export CARGO_TARGET_DIR=D:/spare/anim_engine_target` before EVERY cargo command; the repo `.cargo/config.toml` still names the old C: path and the env var takes precedence). **That rule bit again on 2026-11-19:** two `cargo clippy --all-targets` invocations run WITHOUT the export compiled into the C: cache and `C:` reached 26 MB free, so a test link died with `LNK1180: insufficient disk space` (plus `LINK 1318 / 1140` PDB-limit variants). Nothing was deleted on `C:` by that session; every cargo step was re-run with the export, and the two Slice E0 gate runs additionally exported `TMPDIR/TEMP/TMP=D:/spare/gate_tmp` so `tempfile` fixtures did not compete for the last of `C:`. Free space returned to 7.2 GB during the re-run with no action from this session, which is recorded as an observation and NOT attributed.**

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
$env:CARGO_TARGET_DIR = 'D:\spare\anim_engine_target'   # migrated 2026-11-15 (C: filled). The old C: mirror at %LOCALAPPDATA%\anim_engine_target was DELETED 2026-11-21 (11.06 GB; last write 2026-11-19, nothing referenced it) to clear C: from 0.50 GB free back to 12 GB.

# Three quick cargo steps (NOT the release gate: 3-5 min warm)
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" fmt --all --check'
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" clippy --workspace --all-targets'
cmd /c '"%USERPROFILE%\.cargo\bin\cargo.exe" test --workspace --locked'

# The actual release gate (spec 20.12) — measured cost, not 3-5 min:
#   ~6-9 min fully warm | ~15-22 min after Rust changes | 28m54s on 2026-11-21
#   (that last one ran right after a forced `cargo clean --workspace`).
# There is NO pwsh on PATH in this environment; use Windows PowerShell 5.1.
C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/verify_release.ps1
# Read the recorded gate_exit / banner, not the shell exit code of a wrapper, and
# grep the log for SKIPPED: a zero-skip run prints
#   "=== ALL GATES PASSED - release candidate verified ===".
# The gate refuses a dirty tree (Cargo.lock check + package source_dirty), so commit
# the slice BEFORE certifying it. Its own clippy line can print a warm-cache
# UNDER-COUNT (it printed 2 against the 44 ceiling on 81415aa); re-measure with
# `cargo clean --workspace` + the same command if the number is below the ceiling.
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
| §17–§18 | WP08–WP09 | ✅ **Export is real and audio is real** — `anim_headless export` runs the whole chain (document → sim → scene → GPU render → readback → rawvideo → mix → mux → ffprobe verify → atomic publish) and the gate exports 600 frames of it un-skipped (ADR-0024). Task #22 + #21 closed 2026-11-19 (ADR-0025): `mix_range` normalises i16 into [-1,1], preserves stereo, fades clip-relatively in both directions, and decides exhaustion/looping against the asset's real length; `write_wav` honours `range.start`. Two honest caveats remain: the **editor cannot export** (`Session::request_export` launches nothing), and **no committed scene plans a clip** — the planner still fabricates every cue as one second with `looped=false` and unity gain (task #32), so `pcm_hash` in the acceptance digests is still a digest of silence. | `anim_audio`, `anim_export`, `anim_headless` |
| §19–§20 | WP10–WP11 | ✅ Editor + Windows Ink, integration tests/benchmarks | `anim_editor`, `anim_app`, `anim_test_support` |
| §27–§41 | WP12–WP19 | ✅ **Part B** — Character, combat, camera, hands, face | `anim_character`, `anim_combat`, `anim_camera`, `anim_vfx` |
| **§29** | **WP14** | ✅ **Secondary Motion & Cinematic VFX** (particles, stylized, post, registry) | `anim_vfx`, `anim_render` passes |
| **§42** | **WP20** | ✅ **Character Action Mechanics Library** (20 mechanics, bake pipeline, commands, sim stage) | `anim_actions` |
| **§43** | **WP21** | ✅ **Timing, Spacing & Dope-Sheet Tools** (dope sheet, X-sheet, spacing, curves, exposure, onion, ghosts, markers, arcs, silhouette, review, clipboard, export isolation) | `anim_editor/src/timing/`, `anim_project::schema::{timing,annotations}`, `anim_commands::commands::timing`, `anim_export::timing_isolation` |

**Total**: 18 crates, 1260 tests, 0 failures (re-measured 2026-11-17 at commit `3d034d8`; was 1206 at the 2026-11-16 Tier 2 close).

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
APPROVAL; Tier 3 closes the blind spots.** → DONE as part of Tier 2 below.

### WP22 — Correctness repair pass, Tier 2 (engine semantics) — ✅ COMPLETE (2026-11-16)
Defect items 9–26 repaired in 26 commits (range `85fea7b..837c4d2`),
failing-test-first everywhere (runtime-red measured or compile-red
disclosed), five semantics forks decided by the user through option
dialogs. Highlights with their durable facts:
* **Root motion v2** (`0ac49be`): v1 mixed units inside one document
  (seconds integration, raw-frame stamps → 24×-slow position curves at
  24 fps). Frames→exact rational seconds converted ONCE at the stamp;
  profiles bind POSITIONALLY per phase; `ROOT_MOTION_ALGORITHM_VERSION
  = 2` is written into `BakeRecord.root_motion_version` — **any document
  baked before 2026-11-15 is version-1 output and should be rebaked**
  (detectable, not guessed).
* **Easing is ONE vocabulary** (`b2f99b5`): canonical set =
  `anim_project::Easing` {Linear, Smooth, Step} (EASE v1); camera
  `EaseInOut` IS canonical `Smooth` (bit-exact operand order),
  `EaseIn/EaseOut` are camera-internal pure powers. Never restate an
  easing formula at a call site — call `anim_camera::apply_easing`
  (six duplicate sites were consolidated into it).
* **Alpha-kind table is GENERATED** (`94baefe`):
  `anim_render::instance::alpha_kind::wgsl_consts()` produces the WGSL
  const block prepended at shader-module creation; scene/ordered_2d/
  transparent reference `ALPHA_KIND_*` names, never literals. Adding a
  kind = edit the Rust constants; `tests/alpha_table.rs` cross-checks
  (incl. CPU naga parse of header+source).
* **Post chain has a render-time reader** (`9d04348`):
  `resolve_render_post_settings(quality, requests, at)` — malformed
  chains refuse typed BEFORE submission; authored NUMERIC post
  parameters are refused `Unsupported` (v1 numeric profile is pinned in
  `graph::PINNED_POST_PROFILE`; per-request numbers = future versioned
  feature); Export no-downgrade is enforceable; callers supply requests
  via `Renderer::set_post_requests` (SceneSnapshot carries none).
* **Motion blur + alpha-test are NOT production features**
  (`537254c`): extract_frame emits no MRT items → velocity target
  measured 0/3072 texels written → `vd.z > 0.5` never fires.
  `tests/extract_pipeline_truth.rs` pins this; it flips meaning (and
  must be deliberately updated) the day velocity is wired into the
  blended passes. Edge-tap handling was separately made honest
  (`837c4d2`: out-of-frame taps dropped + renormalized, pixel-measured).
* **Library panics are typed refusals** (`719bd57`): no unwrap/expect/
  unreachable in library paths on the sim/readback/camera routes.
* **Orphan crate dirs cannot recur** (`5f3eb9b`): `tools/verify_release.ps1`
  section 3c refuses any `crates/*` dir without Cargo.toml AND any crate
  not in `[workspace] members` (both negative controls planted-and-caught).
* **Ledger corrections** (this pass corrected its own earlier claims):
  T2.b5 "default-before-struct unreproducible" (the site existed in
  anim_actions — found + fixed), T2.b3 "15 fabricated pairs" (count
  never observed), T2.f4 "edge renorm WILL move G5 goldens" (it did
  not — zero golden movement verified per commit on device).
Full item-by-item table, golden ledger, and the 12 named debts:
**ADR-0022**. Tier 3 (negative-control disciplines, register ratchets,
line-ending-immune checkers, crate-reachability guard, WGSL layouts
single-source by construction) is COMPLETE — **ADR-0023** (2026-11-17,
verification-only; 1260 tests at `3d034d8`, zero golden movement).
Not pushed by this session — a remote
(`https://github.com/pranavdhamane000-beep/engine-open-co.git`) **EXISTS**
and is NOT used by this session; nothing here was pushed by it; local
`refs/remotes/origin/main` still reads `758369b` (2026-11-10) while local
main is **54 ahead / 0 behind** (the earlier "the repo has no remotes by
design" statement was FALSE — corrected in ADR-0023).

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

### WP22 Tier 3 — blind-spot closures — ✅ 11 of 11 items CLOSED (2026-11-17, ADR-0023) + task #13 half-closed (2026-11-18, ADR-0023 §8)
Verification-only pass (user decision). Every defect class where a green
suite certified something unmeasured now has a check: prose-stripped count
scans (`Remove-RustProse`) + registers with two-direction ratchets
(`orphan_exports.txt` 97 orphans / 2549 declared / 1044 cross-crate /
1408 internal-only · `allow_suppressions.txt` 14 across 7 files ·
`weak_assertions.txt` 71 across 12 crates · clippy ceiling 47 - THOSE ARE THE 2026-11-17/18 VALUES; the live numbers are in the register files themselves, and clippy is 44 as of 2026-11-20), paired
self-test controls (9e/9f rewritten), a line-ending-immune WGSL layout
oracle (`normalize_newlines` + a non-vacuity control), `schemas/` deleted
as unenforced and its absence pinned, `MAX_SCENE_Z` exact-derivation guard,
checkpoint version refusal at the restore boundary, a missing GPU adapter
is now a test FAILURE (`tests/gpu_adapter_gate.rs`), a crate-linkage guard
(`anim_camera`/`anim_combat` registered unlinked), and WGSL layouts
GENERATED at module creation (`device.rs::wgsl_source` composes generated
blocks over the shader files' inert MIRROR PIN mirrors — the GPU never
reads the hand-typed text; the oracle `tests/wgsl_layout.rs`
was EDITED in the review-fix `3d034d8` — `normalize_newlines` inside `parse` plus
an 11th control, `line_endings_cannot_change_a_layout_verdict`, 11/11 green; the
merge had made one of its 10 controls CRLF-blind). Named debt deferred: the four VFX shaders' 112-byte
`CameraBlock` (no Rust producer), `is_err()` typed-variant tightening
(132 refusal sites), inert-mirror removal (needs a human-approved edit to
the frozen oracle's parser). Registers re-measured 2026-11-17 at commit
`446913b`; history `611a584` → `c8ef6b1` → `3d034d8` → `446913b`.

`GENERATED at module creation (`device.rs::wgsl_source` composes generated
blocks over the shader files' inert MIRROR PIN mirrors — the GPU never
reads the hand-typed text; the oracle `tests/wgsl_layout.rs`
was EDITED in the review-fix `3d034d8` — `normalize_newlines` inside `parse` plus
an 11th control, `line_endings_cannot_change_a_layout_verdict`, 11/11 green; the
merge had made one of its 10 controls CRLF-blind). Named debt deferred: the four VFX shaders' 112-byte
`CameraBlock` (no Rust producer), `is_err()` typed-variant tightening
(132 refusal sites), inert-mirror removal (needs a human-approved edit to
the frozen oracle's parser). Registers re-measured 2026-11-17 at commit
`446913b`; history `611a584` → `c8ef6b1` → `3d034d8` → `446913b`.

**Task #13 (ADR-0023 §8), the state a new reader must start from.** `scenes::bundle()`
now takes a `SceneContent` and builds the document from it. Test A = 1 body / 2 events
and Test D = 2 bodies / 6 events, as real parent chains (`root → torso → arm_upper →
arm_lower`) with one authored 4-key track per joint; they measure 4/4/2 and 8/8/6 against
their own manifests, pass `SceneData::validate_event_definitions`, and their rows were
deleted from `tools/scene_content_waivers.txt`. B/C/E are `SceneContent::NotSynthesized`
and their rows stay — hand/face rigging, prop sockets and 2.5D layers are WP12+/WP13+
art systems, and matching three counters with anonymous nodes would have produced a fake
acceptance scene instead of a known gap. Counters are not accepted alone:
`shape_violations()` in `crates/anim_test_support/tests/scene_content_truth.rs` checks
parentage, one root per body, single-child chain order, ≥2 keys with ≥2 distinct values,
and in-scene event sources — and it is controlled against filler built in the test file
(one correct hand-built chain must pass; six defects must each be refused for the recorded
reason). Plant that proves the point: setting `parent: None` in the builder kept the COUNT
rule green and turned the SHAPE rule red.
The fixture half was a deletion: `content_note` is gone from all ten
`benchmarks/scenes/test_*/` files, `SceneManifest` has `#[serde(deny_unknown_fields)]`, and
the test pins each fixture **byte-identical** to what the builder emits (`manifest.json` ==
`manifest_json()`; `scene.frozen` == the three-part text `determinism::frozen_scene_path()`
writes). Because that comparison is byte-exact, a new `.gitattributes` pins those paths and
`tools/scene_content_waivers.txt` to `eol=lf` — with core.autocrlf=true a fresh checkout
would otherwise hand the test CRLF files and produce the same false red that already broke
the WGSL layout oracle. The test refuses a `\r` in a fixture and tells you to fix the pin
rather than weaken the comparison. **Closed since then:** #12 (see the section below).
**Still open:** the B/C/E content, which is WP12+ art-system work and stays waived (#14).

**Task #12 — the spec §20.7 determinism gate now measures the engine (2026-11-18, ADR-0023 §9).**
The user approved the re-baseline, which released #12 from its block on #13. Read this before
quoting any determinism number written before 2026-11-18: those digests were BLAKE3 over
`frame * 0x9E3779B97F4A7C15`, not over engine state, and the gate printed "both runs identical"
about an arithmetic sequence. Now `crates/anim_headless/src/determinism.rs` loads
`benchmarks/scenes/test_a/project.anim.json` through `anim_project::load_document` (validates,
schema-gates), refuses the fixture unless the header ids and the manifest triple agree with the
document's own `counts()`, folds `SimState::canonical_hash()` over every `anim_sim::step_once`
tick at the cadence it was given (converted frames→ticks, because `CheckpointCache` counts ticks),
digests the compiled `TickSchedule` plus `anim_scene::events_hash` per frame, and mixes PCM through
`anim_audio::compile_plan`/`mix_range` one `--audio-chunk` window at a time. `--cadence` and
`--audio-chunk` are live inputs; `--readback-slots` is echoed and NOT consumed, deliberately —
the only ring needs a `&wgpu::Device` and production has no typed no-adapter refusal, so faking a
CPU consumer would re-open exactly the class of defect this tier closes. Four defects were found by
making the comparison real, and two of them were in the verifier, not the engine: authored key and
event times were frame counts in a seconds-typed field (so the 96-frame scene's keys sat at 24/48/72/96
seconds in a 4-second timeline, and two different scenes hashed identically — every count and shape
check passed on it, which is why rule (f) in `shape_violations` now bounds times by the manifest's own
duration); `anim_test_support::determinism::read_artifacts` expected a nested `RunArtifacts` while the
runner has always written the flat §20.8 report, so the spec's own two-process-plus-variant algorithm
had never once parsed a real child and its only caller was its own zero-frames guard; `compare_runs`
demanded EXACT `peak_rss_bytes` agreement, which no two fresh processes can satisfy (measured:
8007680 vs 8032256), so that algorithm was unsatisfiable by construction; and the same function
compared `Environment` by value including `recorded_at`, the wall-clock field this crate's own
`Environment::hash()` documents as needing exclusion. The blindness-characterization test was deleted
as its own text instructed and replaced by sensitivity, refusal and contract tests; the re-baselined
digests are pinned in `the_pinned_digest_is_the_current_engine_output` under the user's approval,
with a guard that rejects an all-zeros placeholder by name, and profile-independence was measured
(debug and release produce identical digests) rather than assumed. Also removed: `test_out/report.json`,
tracked since `758369b`, referenced by nothing, holding four literal digests of the fake runner.

 Up to
three concurrent sessions ran during Tier 3; the user stopped them on 2026-11-17 and the repository
is back to **one writer, this checkout, branch `main`**. Only two of the concurrent sessions'
outputs are actually in this object store: the T3.11 generator (`151cd10`, merged `c8ef6b1`,
review-fixed `3d034d8`) and the docs session's prose (arrived here as uncommitted writes, corrected
and committed at `446913b`). Everything else reported by those sessions is absent HERE, verified by
`git cat-file -t` failing for `8a311cc`, `15511d9`, `5e2b92c`, `b77206c`, `1a489b5`, `2c3263c`,
`b5d6135`, `e9d4761`, by `git ls-remote --heads origin` returning ONE ref (`758369b refs/heads/main`
— nothing from WP21/22 was ever published to the configured remote), by the absence of
`D:\spare\backup\from_wgsl-8a311cc.bundle` on this disk, and by `crates/anim_render/tests/` still
containing only `golden.rs` with no `golden_pipeline.rs` / `golden_committed.rs` /
`support/golden_helpers.rs`, `budget_report.rs` still fabricating 2 `DrawItem`s, and the registers
still at 97 orphans / 71 weak assertions. So **T3.goldens is OPEN, not done**, and a session's claim
that it pinned three golden families (1277/1280/1303 tests, 102 orphans, 74 weak) requires no digest
decision from the user — those digests do not exist in this repo. THE RULE, now in ADR-0023: a
cross-session handover is fiction until its artifact is measured in the receiving repo
(`git cat-file -t <sha>`, `ls` the bundle, `git worktree list`, `git ls-remote`); SHAs, "I merged",
"already visible in your checkout", "Everything up-to-date", "working tree clean at 446913b" and a
report of tests passing are all claims about SOME tree, and each one arrived here from a tree that is
not this one — the sessions share path *names*, not this filesystem.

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
| **Render passes** | `anim_render/src/passes/{particles.rs, secondary.rs, stylized.rs, post_chain.rs}` + `anim_render/src/gpu_arena.rs` (the arena is at crate top level — `ls crates/anim_render/src/passes` has 10 files and no arena, so the grouped path this row used until 2026-11-18 resolves to nothing) |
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
| A file TRACKED IN GIT but in no workspace member escapes fmt/clippy/test forever | `crates/anim_anim_core` lived outside every gate its whole life; item 25 deleted it and `verify_release.ps1` §3c now refuses orphan AND memberless crate dirs (ADR-0022) |
| Same enum NAME ≠ same FUNCTION: camera `EaseInOut` was a piecewise quadratic while canonical `Smooth` was smoothstep — 0.125 vs 0.15625 at u=1/4 across two pipelines | One `apply_easing` implementation; mapping table documented; reconciliation test drives BOTH evaluators at the same fraction (ADR-0022 T2.c) |
| Hand-restated constants drift silently (WGSL alpha-kind bands, post literals in device.rs) | Single source GENERATED into the other side: `alpha_kind::wgsl_consts()` prepends the Rust table into the shaders; `graph::PINNED_POST_PROFILE` replaces 8 literals; cross-check tests pin both (ADR-0022 items 19/20) |
| A golden built from hand-crafted inputs can prove a pass works while the production path never reaches it | Drive the proof through `extract_frame` (item 18): production emits no MRT items → velocity target measured 0/3072 → motion blur was an identity copy all along |
| `clamp()` upstream defeats the validation error downstream (opacity was clamped at hierarchy.rs/evaluator.rs while draw_list claimed to refuse it) | Validate the AUTHORED value at the first consumption point; refuse typed at evaluation — never launder at intake and police the laundered value (item 21) |
| IEEE-754 bit patterns sort negatives REVERSED (`f64::to_bits() as u64` as a sort key) | Standard sortable mapping: negatives `!bits`, positives `bits \| sign-extend` — and pin it with a negative-z fixture (item 22) |
| A prediction about goldens is a claim until the suite runs ("this WILL move G5" — it did not) | Re-verify per candidate commit and CORRECT the ledger in the next commit message when evidence disagrees (ADR-0022 corrections #1–#3) |
| `export CARGO_TARGET_DIR=D:/spare/anim_engine_target` before EVERY cargo command in this session | The repo `.cargo/config.toml` still points at the deleted C: cache; the env var wins — without it the build refills C: |

---

## Reference Documents

| Doc | Path |
|---|---|
| **Source of truth** | `STATUS.md` (gate log, session journal, next actions) |
| **WP20 decisions** | `docs/adr/0019_wp20_character_action_mechanics_library.md` |
| **WP21-R repair decisions** | `docs/adr/0021_wp21_correctness_repair_pass.md` |
| **WP22 Tier 2 repair decisions + named-debt ledger** | `docs/adr/0022_wp22_correctness_repair_pass.md` |
| **WP22 Tier 3 blind-spot closures (registers + gates)** | `docs/adr/0023_wp22_tier3_blind_spot_closures.md` |
| **WP14 decisions** | `docs/adr/0018_wp14_secondary_motion_cinematic_vfx.md` |
| **WP19 face integration** | `docs/adr/0017_wp19_face_integration_layer.md` |
| **Spec extract** | `docs/spec/des_v3.2_extract.txt` |
| **Agent handover for the export spine** | `HANDOVER_ASTRA.md` — written 2026-11-18 at HEAD `fa039fb` for a session picking up Task 1 (make `export` real) and the four open Tier-3 items. Contains the measured stub inventory (`cli.rs:130`, `pipeline.rs:55`, `ffmpeg.rs:32`, `OfflineRenderer`), the certified baseline an agent must not silently move, the stop-and-ask list, and the re-measured corrections to two path claims in THIS file (`gpu_arena.rs` is crate-top-level, and `anim_export/src/write_wav.rs` does not exist). Read it before trusting any ✅ row in the tables above. |

---

## Handoff Checklist

- [ ] Clone repo on friend's machine
- [ ] Install Rust 1.99.1 + VS Build Tools
- [ ] Verify FFmpeg path in `default.toml`
- [ ] Run `wp00_gpu` probe → confirm RTX 3050 detected
- [ ] Complete Task 26 and verify live document and transport behavior offscreen
- [ ] Complete Task 27 and verify the viewport against offline output
- [ ] When release sign-off is requested, run the Task 28 strict release gate and five-scene production checks against the same release candidate source (deferred under D-26)

---

**Contact**: All decisions are in ADRs + STATUS.md — no chat context needed. The code is the spec.



