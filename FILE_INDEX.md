# FILE INDEX — 2D/2.5D Animation Engine

Last refreshed: 2026-11-29 (character-pack pipeline, multi-rig switching, per-rig faces/combat, atlas paging, FFD/morph deformation and native authoring controls; runtime baseline `964068a`)
Root: Fight animation/animation_engine/

## TOP-LEVEL
- `Cargo.toml`
- `Cargo.lock`
- `.gitattributes` — pins the frozen acceptance fixtures and
  `tools/scene_content_waivers.txt` to `eol=lf`; `benchmarks/scenes/*/manifest.json`
  and `scene.frozen` are compared BYTE-FOR-BYTE against what
  `anim_test_support::scenes` emits, and this machine's `core.autocrlf=true`
  would otherwise hand that comparison CRLF files (ADR-0023 §8).
- `HANDOVER.md`
- `docs/production/level-3-capability-matrix.md` — §44 production scenario evidence and remaining acceptance requirements
- `tools/benchmark_level3_fixtures.ps1` and `tools/benchmark_scene.ps1` — A–E determinism and B/C/E hardware benchmark runner
- Hardware run report: `D:/spare/level3_fixture_verified/REPORT.md`
- `ROADMAP.md`
- `STATUS.md`
- `DECISIONS.md`
- `FILE_INDEX.md`

Directories:
- `artifacts/`
- `benchmarks/`
- `config/`
- `crates/`
- `docs/`
- `packaging/`
- `schemas/`
- `tests/`
- `tools/`

## CRATES (19)

### anim_core
- `Cargo.toml`
- `src/error.rs`
- `src/hash.rs`
- `src/id.rs`
- `src/lib.rs`
- `src/philox.rs`
- `src/rational.rs`
- `src/sim_config.rs`
- `src/time.rs`
- `src/atomic_replace.rs`
- `src/mod.rs`
- `src/windows.rs`

### anim_assets
- `Cargo.toml`
- `src/audio.rs`
- `src/decode.rs`
- `src/hash.rs`
- `src/image.rs`
- `src/import.rs`
- `src/lib.rs`
- `src/manifest.rs`
- `src/resolver.rs`
- `src/store.rs`

### anim_project
- `Cargo.toml`
- `src/document.rs`
- `src/lib.rs`
- `src/migrate.rs`
- `src/property.rs`
- `src/recovery.rs`
- `src/save.rs`
- `src/scene.rs`
- `src/import/animvis.rs`
- `src/import/character_pack.rs` — pure deterministic single-rig and all-rig pack importers returning ProjectDocument, asset objects, bindings and key-cel tracks
- `src/import/mod.rs`
- `src/import/pcm_envelope.rs`
- `src/import/phonetic_text.rs`
- `src/import/viseme_csv.rs`
- `src/schema/actions.rs`
- `src/schema/character_pack.rs` — shared strict authoring-pack, rig, part, joint, key-cel and trim DTOs
- `src/schema/character_variant.rs` — multi-rig catalog validation, Step/cut/shot selection and active intervals
- `src/schema/cel.rs` — general per-art-node cel tables, local transform deltas and validation
- `src/schema/combat.rs` — global combat data plus complete per-participant/per-rig grip-socket and bone mappings
- `src/schema/dialogue.rs`
- `src/schema/deformation.rs` — versioned morph targets and bounded FFD lattices with exact-time channel validation
- `src/schema/expression_library.rs`
- `src/schema/face_blink.rs`
- `src/schema/face_data.rs` — global face performance/data plus versioned per-rig `CharacterFaceBindingV1` target/parts mappings
- `src/schema/face_gaze.rs`
- `src/schema/face_override.rs`
- `src/schema/face_rig.rs`
- `src/schema/face_timeline.rs`
- `src/schema/mod.rs`
- `src/schema/secondary.rs`
- `src/schema/timing.rs`
- `src/schema/annotations.rs`
- `src/schema/vfx.rs`

### anim_commands
- `Cargo.toml`
- `src/command.rs`
- `src/dry_run.rs`
- `src/envelope.rs`
- `src/history.rs`
- `src/lib.rs`
- `src/models.rs`
- `src/processor.rs`
- `src/registry.rs`
- `src/commands/actions.rs`
- `src/commands/character.rs` — character/binding/IK/contact/socket commands and undoable `SetSkinDeformation`
- `src/commands/combat.rs` — combat operands and atomic `SetCombatRigBindings` catalog replacement with exact inverse
- `src/commands/face.rs`
- `src/commands/mod.rs`
- `src/commands/timing.rs`
- `src/commands/vfx.rs`

### anim_scene
- `Cargo.toml`
- `src/action_events.rs`
- `src/animation.rs`
- `src/cache.rs`
- `src/camera.rs`
- `src/components/secondary.rs`
- `src/components/vfx.rs`
- `src/deformation.rs` — exact rational morph/FFD channel resolution for immutable snapshots
- `src/evaluator.rs`
- `src/events.rs`
- `src/error.rs`
- `src/hierarchy.rs`
- `src/lib.rs`
- `src/properties.rs`
- `src/snapshot.rs`

### anim_sim
- `Cargo.toml`
- `src/checkpoint.rs`
- `src/clock.rs`
- `src/error.rs`
- `src/events.rs`
- `src/lib.rs`
- `src/mode.rs`
- `src/particles.rs`
- `src/random.rs`
- `src/seek.rs`
- `src/springs.rs`
- `src/state.rs`
- `src/step.rs`
- `src/vfx_state.rs`
- `src/secondary/collision.rs`
- `src/secondary/follow.rs`
- `src/secondary/integration.rs`
- `src/secondary/mod.rs`
- `src/secondary/params.rs`
- `src/secondary/stage.rs`
- `src/secondary/state.rs`
- `src/secondary/topology.rs`
- `src/secondary/warmup.rs`
- `src/steps/mod.rs`
- `src/steps/vfx_step.rs`
- `src/stages/action_phase.rs`
- `src/stages/character.rs` — compiled default/variant rigs, active-only solve, contact interval clipping and replay packets
- `src/stages/combat.rs` — active-rig grip sockets, reaction bones and contact-capsule targets on the global combat timeline
- `src/stages/mod.rs`

### anim_render
- `Cargo.toml`
- `src/alpha.rs`
- `src/camera.rs`
- `src/device.rs`
- `src/draw_bones.rs` — active character-binding rigid/skinned attachment and face deformation
- `src/draw_list.rs` — draw extraction, physical depth and rig topology history
- `src/error.rs`
- `src/gpu_arena.rs`
- `src/graph.rs`
- `src/instance.rs`
- `src/lib.rs`
- `src/memory.rs`
- `src/passes/mod.rs`
- `src/passes/opaque.rs`
- `src/passes/ordered_2d.rs`
- `src/passes/output.rs`
- `src/passes/particles.rs`
- `src/passes/post.rs`
- `src/passes/post_chain.rs`
- `src/passes/secondary.rs`
- `src/passes/stylized.rs`
- `src/passes/transparent.rs`
- `src/readback.rs`
- `src/shaders/chain_ribbon.wgsl`
- `src/shaders/ordered_2d.wgsl`
- `src/shaders/output.wgsl`
- `src/shaders/particle_billboard.wgsl`
- `src/shaders/post.wgsl`
- `src/shaders/scene.wgsl`
- `src/shaders/shockwave.wgsl`
- `src/shaders/speed_lines.wgsl`
- `src/shaders/transparent.wgsl`
- `src/targets.rs`
- `src/texture.rs` — deterministic single/paged atlas packing, page-local UVs, project atlas-set loading and capacity refusals

### anim_vfx
- `Cargo.toml`
- `src/error.rs`
- `src/gpu_abi.rs`
- `src/lib.rs`
- `src/particles/emitter.rs`
- `src/particles/integration.rs`
- `src/particles/mod.rs`
- `src/particles/presets.rs`
- `src/particles/presets.rs`
- `src/post/mod.rs`
- `src/post/order.rs`
- `src/post/spec.rs`
- `src/registry.rs`
- `src/stylized/impact_flash.rs`
- `src/stylized/mod.rs`
- `src/stylized/shockwave.rs`
- `src/stylized/smear.rs`
- `src/stylized/speed_lines.rs`
- `src/stylized/sword_trail.rs`

### anim_actions
- `Cargo.toml`
- `src/baker.rs`
- `src/contacts.rs`
- `src/corrections.rs`
- `src/error.rs`
- `src/layers.rs`
- `src/lib.rs`
- `src/library.rs`
- `src/mechanics/combat.rs`
- `src/mechanics/lateral.rs`
- `src/mechanics/locomotion.rs`
- `src/mechanics/mod.rs`
- `src/mechanics/reactive.rs`
- `src/mechanics/turn.rs`
- `src/mechanics/vertical.rs`
- `src/merge.rs`
- `src/overrides.rs`
- `src/params.rs`
- `src/phases.rs`
- `src/registry.rs`
- `src/resample.rs`
- `src/root_motion.rs`
- `src/template.rs`
- `src/types.rs`

### anim_character
- `Cargo.toml`
- `src/error.rs`
- `src/face/channels.rs`
- `src/face/envelope.rs`
- `src/face/eval.rs`
- `src/face/gaze.rs`
- `src/face/mod.rs`
- `src/face/phonemes.rs`
- `src/face/presets.rs`
- `src/face/rig.rs`
- `src/face/visemes.rs`
- `src/face/blink.rs`
- `src/hand/chain.rs`
- `src/hand/contacts.rs`
- `src/hand/error.rs`
- `src/hand/grips.rs`
- `src/hand/interpenetration.rs`
- `src/hand/limits.rs`
- `src/hand/lod.rs`
- `src/hand/mod.rs`
- `src/hand/object_fit.rs`
- `src/hand/pose_library.rs`
- `src/hand/secondary.rs`
- `src/hand/solve.rs`
- `src/ik/ccd.rs`
- `src/ik/fabrik.rs`
- `src/ik/jacobian.rs`
- `src/ik/mod.rs`
- `src/ik/switch.rs`
- `src/ik/two_bone.rs`
- `src/lib.rs`
- `src/limits.rs`
- `src/motion.rs`
- `src/pose.rs`
- `src/skeleton.rs`
- `src/socket.rs`
- `src/types.rs`

### anim_combat
- `Cargo.toml`
- `src/combat/anti_penetration.rs`
- `src/combat/contacts.rs`
- `src/combat/manual_override.rs`
- `src/combat/mod.rs`
- `src/combat/ordering.rs`
- `src/combat/paired_tracks.rs`
- `src/combat/participants.rs`
- `src/combat/reactions.rs`
- `src/combat/root_align.rs`
- `src/error.rs`
- `src/lib.rs`
- `src/weapon/actions.rs`
- `src/weapon/anchor.rs`
- `src/weapon/attachment.rs`
- `src/weapon/grip.rs`
- `src/weapon/mod.rs`
- `src/weapon/trail.rs`

### anim_camera
- `Cargo.toml`
- `src/authored.rs`
- `src/choreography/mod.rs`
- `src/choreography/types.rs`
- `src/lib.rs`
- `src/movement/adaptive_framing.rs`
- `src/movement/arc_pan.rs`
- `src/movement/collision.rs`
- `src/movement/config.rs`
- `src/movement/controller.rs`
- `src/movement/crane.rs`
- `src/movement/dolly_zoom.rs`
- `src/movement/handheld.rs`
- `src/movement/history.rs`
- `src/movement/lens.rs`
- `src/movement/lead_follow.rs`
- `src/movement/mod.rs`
- `src/movement/movement.rs`
- `src/movement/occlusion.rs`
- `src/movement/orbital.rs`
- `src/movement/post_params.rs`
- `src/movement/rack_focus.rs`
- `src/movement/speed_ramp.rs`
- `src/movement/trauma.rs`
- `src/movement/whip_pan.rs`
- `src/camera.rs`
- `src/framing.rs`
- `src/focus.rs`
- `src/motion.rs`
- `src/params.rs`
- `src/track.rs`

### anim_editor
- `Cargo.toml`
- `src/error.rs`
- `src/ink.rs`
- `src/lib.rs`
- `src/overlays/mechanic_preview.rs`
- `src/overlays/mod.rs`
- `src/panels/mechanic_browser.rs`
- `src/panels/mechanic_inspector.rs`
- `src/panels/mod.rs`
- `src/preview_quality.rs`
- `src/session.rs`
- `src/timing/mod.rs`
- `src/timing/analysis.rs`
- `src/timing/arcs.rs`
- `src/timing/cache.rs`
- `src/timing/clipboard.rs`
- `src/timing/curves.rs`
- `src/timing/derivatives.rs`
- `src/timing/dope_sheet.rs`
- `src/timing/error.rs`
- `src/timing/exposure.rs`
- `src/timing/ghosts.rs`
- `src/timing/markers.rs`
- `src/timing/model.rs`
- `src/timing/onion.rs`
- `src/timing/painter.rs`
- `src/timing/review.rs`
- `src/timing/selection.rs`
- `src/timing/silhouette.rs`
- `src/timing/spacing.rs`
- `src/timing/x_sheet.rs`
- `src/transport.rs`

### anim_audio
- `Cargo.toml`
- `src/decode.rs`
- `src/error.rs`
- `src/lib.rs`
- `src/mix.rs`
- `src/offline.rs`
- `src/output.rs`
- `src/plan.rs`
- `src/preview.rs`
- `src/resample.rs`
- `src/time.rs`
- `src/wav.rs`

### anim_export
- `Cargo.toml`
- `src/error.rs`
- `src/ffmpeg.rs`
- `src/lib.rs`
- `src/manifest.rs`
- `src/pipeline.rs`
- `src/progress.rs`
- `src/publish.rs`
- `src/readback.rs`
- `src/settings.rs`
- `src/timing_isolation.rs`
- `src/verify.rs`
- CORRECTED 2026-11-18: this index listed `src/write_wav.rs`, and `ls
  crates/anim_export/src` says it does not exist (11 files, none of them that one).
  The WAV writer lives in `anim_audio/src/wav.rs`; `anim_export` declares a
  dependency on `anim_audio` and does not call it (0 `anim_audio::` sites in
  `crates/anim_export/src`). Same defect class as the `anim_headless/src/lib.rs`
  entry corrected above: an index line asserting a file nobody checked.

### anim_playback
- [Shared frame recipe and session](crates/anim_playback/src/frame.rs)
- [Camera replay and planner inputs](crates/anim_playback/src/camera.rs)
- [Transition compositing](crates/anim_playback/src/composite.rs)
- [Face solving and per-view selection](crates/anim_playback/src/face.rs)

### anim_headless
- `Cargo.toml`
- `src/main.rs` — binary `anim_headless` (declares `camera`, `character_pack`, `cli` and `determinism`)
- `src/cli.rs` — clap schema + export, §20.7 determinism, read-only character-pack validation and asset-first persistence import wiring
- `src/character_pack.rs` — strict pack/trim schemas, PNG/alpha/registration checks, joint/swap/framing gates and real paged-atlas validation
- `src/determinism.rs` — the spec §20.7 runner as it now is: loads the document,
  steps `anim_sim`, digests `anim_scene` events and mixes through `anim_audio`
  (task #12, ADR-0023 §9). No `src/lib.rs` exists in this crate; the index said one
  did until this line was checked against `ls crates/anim_headless/src` on 2026-11-18.
- `src/budget_report.rs` — binary `budget_report`
- `src/export.rs` — binary `export` (compiles its own copy of `cli`/`determinism`)

### anim_app
- `Cargo.toml`
- `src/main.rs`
- `src/window.rs`
- `src/win32_ink.rs`

### anim_test_support
- `Cargo.toml`
- `src/benchmark.rs`
- `src/determinism.rs`
- `src/faults.rs`
- `src/golden.rs`
- `src/gpu_memory.rs`
- `src/lib.rs`
- `src/png.rs` — deterministic test PNG writers, including production-style sRGB RGBA8
- `src/scenes.rs`
- `src/scenes/clip.rs` — E4-a clip builder: RIG_STACK, MotionKeys, foot_windows, CharacterBinding, write_fixture
- `src/scenes/clip.rs` (Task 09 additions): `build_character_binding`, `seed_from_worlds`, foot sockets, TwoBone IK chains, ground contact spans

## TESTS (per crate)

### anim_actions/tests/
- `bake_determinism.rs` (9 tests)
- `common/mod.rs`
- `correction_bounds.rs` (7 tests)
- `migration.rs` (3 tests)
- `reapply_merge.rs` (4 tests)

### anim_commands/tests/
- `face_commands.rs` (18 tests)
- `vfx_commands.rs` (12 tests)
- `character_commands.rs` (10 tests)
- `combat_commands.rs` (registry dispatch, candidate validation, exact inverses and atomic rig-catalog replacement)

### anim_vfx/tests/
- `determinism.rs` (15 tests)

### anim_render/tests/
- `g6_memory.rs` (16 tests)
- `golden.rs` (8 tests)
- `camera_post.rs` (4 GPU tests for focus, shutter, coverage, timing, and the pinned baseline)
- `post_chain.rs` (7 tests)
- `smoke.rs` (2 tests)
- `skin_reference.rs` (15 tests; includes CPU morph/FFD, triangle-flip refusal and previous-geometry continuity)
- `extract_pipeline_truth.rs` (production extraction, motion and weighted-mesh history)
- `face_fade.rs` (GPU full and masked face blends, allocation and non-color ownership)
- `cel_swapping.rs` (selected asset/transform reach one draw item; face-cel coexistence; cel/face velocity invalidation and reacquisition)
- `character_variants.rs` (rig culling, topology invalidation, inherited physical depth and active variant attachment)
- `atlas_paging.rs` (interleaved pages, cross-page face/two-shot blends, atomic replacement and memory accounting)
- `support/weighted_mesh.rs` (RTX mesh growth refusal, 120-frame reuse, seek/resize, and layer-order tests)

### anim_scene/tests/
- `evaluation.rs` (9 tests)
- `cel_swapping.rs` (Step selection, local delta/parent composition, legacy behavior and missing-index refusal)
- `character_variants.rs` (active-rig culling, shared actor transform, physical depth inheritance and gated hashes)
- `deformation.rs` (exact-time morph/FFD resolution, snapshot hashes and typed refusals)

### anim_sim/tests/
- `cross_process.rs` (1 test)
- `determinism.rs` (8 tests)
- `character_replay.rs` (7 tests)
- `character_variants.rs` (active-only solve, contact reacquisition and gated checkpoint rig identity)
- `combat_replay.rs` (14 tests)
- `combat_rig_variants.rs` (active-rig grips, reactions and contact capsules; participant-scoped hands, non-participant characters, stable identities and checkpoint/seek/fresh-run parity)
- `checkpoint_versions.rs` (6 tests)

### anim_editor/tests/
- `arc_silhouette_goldens.rs` (25 tests)
- `common/mod.rs` (WP21 fixture: property + camera + action/bake + face rows, markers, annotations)
- `end_to_end.rs` (3 tests)
- `ink.rs` (10 tests)
- `preview_quality.rs` (6 tests)
- `timing_purity.rs` (11 tests)
- `timing_spacing.rs` (26 tests)
- `timing_undo.rs` (28 tests)

### anim_export/tests/
- `faults.rs` (2 tests, feature=test-faults)
- `timing_isolation.rs` (7 tests)

### anim_headless/tests/
- `character_pack.rs` — full-pack CLI pass, deterministic report, schema/semantic negative controls and real Itachi trim/atlas validation
- `character_pack_import.rs` — persistence CLI success, all-rig shared-actor import, deterministic repeat, overwrite protection and failure-before-document-publication controls
- `determinism.rs` (2 tests)
- `export_pipeline.rs` (38 tests: 37 passed / 1 ignored regeneration test; includes real multi-page artwork export)
- `rig_pixel.rs` (decoded rigid-attachment pixel proof)
- `combat_rig_pixel.rs` (real production switched-combat export against a standalone active-rig reference)

### anim_audio/tests/
- `offline.rs` (6 tests)
- `preview.rs` (7 tests)

### anim_project/tests/
- `face_persistence.rs` (8 tests)
- `persistence.rs` (11 tests)
- `character_schema.rs` (13 tests)
- `character_variants.rs` (catalog validation, Step/cut/shot selection, intervals and legacy JSON omission)
- `deformation.rs` (morph/FFD schema, persistence, bounds/count/type refusals and live-skin requirement)
- `combat_schema.rs` (10 tests)
- `combat_rig_bindings.rs` (complete-catalog persistence, missing/wrong-rig/ambiguous-target refusals and legacy omission)

### anim_character/tests/
- `face_blink_gaze.rs` (13 tests)
- `face_channels.rs` (13 tests)
- `face_pipeline.rs` (7 tests)
- `face_visemes.rs` (11 tests)
- `hand_limits.rs` (17 tests)
- `ik_truth.rs` (18 tests)
- `ik_stubs.rs` (2 tests)
- `ground_contact.rs` (12 tests)

### anim_combat/tests/
- `combat_truth.rs` (23 tests)
- `wire_adapter.rs` (2 tests)

### anim_test_support/tests/
- `character_acceptance.rs` (9 tests)
- `character_clip.rs` (6 passed, including weighted cloak replay / 1 ignored regeneration test)
- `scene_content_truth.rs` (6 passed / 1 ignored regeneration test)

## BENCHMARKS
- `benchmarks/scenes/test_a/manifest.json` + `scene.frozen` + `project.anim.json`
- `benchmarks/scenes/test_b/manifest.json` + `scene.frozen` + `project.anim.json`
- `benchmarks/scenes/test_c/manifest.json` + `scene.frozen` + `project.anim.json`
- `benchmarks/scenes/test_d/manifest.json` + `scene.frozen` + `project.anim.json`
- `benchmarks/scenes/test_e/manifest.json` + `scene.frozen` + `project.anim.json`
- `benchmarks/scenes/level3_walk_jump_landing/manifest.json` + `project.anim.json` + `trim_table.json` + `trimmed/` + `source/` + `assets/` — Task 09 contact acceptance scene (nodes=53, tracks=207, events=0, 120 frames at 1920×1080@24fps)
  - `scene.frozen` is the §20.13 metadata bundle (project id, scene id, manifest) and
    carries NO document; `project.anim.json` is the document in `canonical_json` bytes
    and is what the §20.7 runner loads. Both are generated by
    `anim_test_support::determinism::frozen_scene_path`, byte-pinned by
    `crates/anim_test_support/tests/scene_content_truth.rs`, pinned `eol=lf` in
    `.gitattributes`, and regenerated only by that file's `#[ignore]`d
    `regenerate_frozen_fixtures`. Tests B/C/E now contain synthesized scene content and
    their waiver rows were removed on 2026-11-21; the §20.13 manifest triples are derived
    from measurement, with the structural-check limitation recorded in STATUS item 49.
- DELETED 2026-11-18: `test_out/report.json`, tracked since `758369b`, named by no code
  path, and holding four literal digests of the pre-#12 fake runner. Keeping it would
  have preserved a committed "result" that no longer describes anything the engine does.

## DOCS / SPECS
- `docs/adr/0001_workspace_toolchain.md` → `0020_wp21_timing_spacing_dope_sheet_tools.md`
- `docs/spec/des_v3.2_extract.txt` (full spec v3.2)
- `HANDOVER.md`
- `IMPLEMENTATION_BLUEPRINT.md` — 28-task production character/camera schedule plus the current production-status addendum
- `docs/production/character-asset-specification.md` — normative character-pack, cel, multi-rig, atlas and morph/FFD authoring contract
- `docs/production/level-3-capability-matrix.md` — §44 production scenario evidence and remaining acceptance requirements
- `tools/benchmark_level3_fixtures.ps1` and `tools/benchmark_scene.ps1` — A–E determinism and B/C/E hardware benchmark runner
- Hardware run report: `D:/spare/level3_fixture_verified/REPORT.md`
- `ROADMAP.md`
- `STATUS.md` (gate log, session journal, next actions)
- `DECISIONS.md`

## CONFIG / TOOLS
- `config/default.toml` (FFmpeg paths, etc.)
- `tools/verify_release.ps1`
- `packaging/windows/layout.ps1`
- `.cargo/config.toml` (build cache outside OneDrive)

## SCHEMAS (external JSON for migration)
- `schemas/project/project_v1.json`
- `schemas/commands/command_envelope_v1.json`

## VFX PRESETS
- `crates/anim_vfx/presets/particles/presets.json`
- `crates/anim_vfx/presets/stylized/presets.json`

## TIMING ASSETS (WP21)
- `assets/timing/checklists/level3_action.json` (version 1; bundled via `include_str!`, pinned to `ReviewRules::default()` by test)
## Addenda 2026-11-21–24 — files added since this index was generated (2026-11-14)
Grouped, verified against the tree (`git log --diff-filter=A` for the slice range); the
sections above predate the WP23 face line, so these entries are the delta it landed.
- `crates/anim_scene/src/face_cel_override.rs` — range/priority cel selection, refuses ties (ADR-0029)
- `crates/anim_scene/src/face_state.rs` — legacy and keyed CelRef→AssetId publication with exact fade weight in `PublishedCelOverride`
- `crates/anim_scene/src/face_deform.rs` — face-deform draw packet (ADR-0031)
- `crates/anim_scene/tests/face_cel_select.rs` — range and priority, resolution refusals and exact face fade timing
- `crates/anim_render/src/face_draw.rs` — full replacement, partial cull and two-list fade recipes
- `crates/anim_render/src/shaders/face.wgsl` — premultiplied linear HDR face composite before shared post-processing
- `crates/anim_render/src/draw_bones.rs` — face deform (ADR-0031), rigid body attachment and shared body-depth convention; Task 16 later added weighted-mesh rasterization
- `crates/anim_render/tests/extract_pipeline_truth.rs` — extraction-shape truth + cull unit
- `crates/anim_character/src/face/stage.rs` — `FaceSolveStage`: production driver of `eval_face` (ADR-0030)
- `crates/anim_character/src/face/deform.rs` — versioned zone→offset table (ADR-0031)
- `crates/anim_character/tests/face_stage.rs` — determinism, seed pin, restore refusals
- `crates/anim_export/src/face_gate.rs` — `FaceOracle`/`FaceVerdict`/`check_strict` (ADR-0030/32)
- `crates/anim_sim/src/state.rs` — `FaceStreamState` + `SimState.face` (ADR-0032)
- `crates/anim_sim/tests/face_determinism.rs` — spec-named; capture→verify→restore + §41:2470 refusals
- `crates/anim_headless/tests/export_pipeline.rs` — grew the face pixel tests (full/partial/deform/strict)
- `docs/adr/0028_face_cel_override_records.md` … `0032_blink_stream_checkpoint_data.md` — five new ADRs
- `tools/verify_release.ps1` — grew `Test-PackageProvenance`, `Stage-PackageInRun`, `-PackagingReport`, controls C1–C14

### Added by the WP23 E2/E3 slices (2026-11-21, measured against `git diff-filter=A` for `2dae0b5..81415aa`)
- `crates/anim_project/src/schema/camera.rs` — authored-camera track schema, mounted `serde(default, skip_serializing_if)` so a camera-less document costs zero bytes (ADR-0035)
- `crates/anim_headless/src/camera.rs` — the `camera_sampler` the leaf binary hands to export; resolves the active snapshot camera, never a default (ADR-0035)
- `crates/anim_export/src/gpu_telemetry.rs` — `--gpu-telemetry` capture for the benchmark runners. Open item: no test sets the flag and the gate never passes it, so this file has zero gate coverage (STATUS item 49d)
- `crates/anim_test_support/src/scenes/performance.rs` — the B/C/E fixture authors that replaced the three content waivers (#14)
- `crates/anim_commands/tests/camera_commands.rs` — camera authoring commands + inverses
- `tools/benchmark_test_e.ps1` — Test E export/PCM measurement runner (companion to `benchmark_scene.ps1`)
- `docs/adr/0033_export_prepare_warmup.md` — export warms its range through `prepare_export` (spec line 724)
- `docs/adr/0034_blink_epoch_authoring.md` — `blink_epoch` becomes an authorable, checkpoint-signed property
- `docs/adr/0035_authored_camera_export.md` — authored cameras in headless export; render history + face framing

### Added by WP23 Blueprint Tasks 01–04 (2026-11-22–23)

- `IMPLEMENTATION_BLUEPRINT.md` — 28-task production character and camera integration schedule
- `D:\spare\e3_baseline_ref\BASELINE.md` — Task 01 measured baseline (hashes, frame measurements, apex clipping finding)
- `crates/anim_project/src/schema/character.rs` — Task 03: `CharacterBinding` schema with bones, sockets, chains, targets, contacts, mechanic owner
- `crates/anim_project/tests/character_schema.rs` — Task 03: 13 tests (valid UUIDs, missing/cyclic bone, zero segment, duplicate ownership, reversed keys, bad solver params, wrong foot, pre-feature round-trip, complete fixture, weighted-skin validation)
- `crates/anim_project/src/scene.rs` — Added `characters: BTreeMap<NodeId, CharacterBinding>` field to `SceneData`
- `crates/anim_project/src/schema/mod.rs` — Exports character types; validator calls `CharacterBinding::validate`
- `crates/anim_commands/src/commands/character.rs` — character commands including `SetSkinDeformation` for undoable morph/FFD authoring
- `crates/anim_commands/src/commands/mod.rs` — Exposes `character` module
- `crates/anim_commands/src/command.rs` — Added 9 command variants with `deny_unknown_fields`
- `crates/anim_commands/src/registry.rs` — Dispatch for 9 character command types
- `crates/anim_commands/src/lib.rs` — Added `From<anim_project::ProjectError>` for `CommandError`
- `crates/anim_commands/tests/character_commands.rs` — 10 acceptance tests, including skinned-binding registry/undo/redo and invalid rejection
- `crates/anim_character/src/face/stage.rs` — Updated to use `anim_project::schema::face_blink::FaceStreamState` directly
- `crates/anim_character/Cargo.toml` — Removed `anim_sim` dependency
- `crates/anim_character/tests/face_stage.rs` — Added invariant test `the_normal_dependency_graph_does_not_reach_anim_sim`
- `crates/anim_combat/Cargo.toml` — Removed `anim_sim` dependency
- `crates/anim_combat/src/lib.rs` — Updated doc comment (removed `anim_sim` from deps)
- `crates/anim_combat/tests/combat_truth.rs` — Added invariant test `the_normal_dependency_graph_does_not_reach_anim_sim`
- `crates/anim_sim/src/state.rs` — Moved `FaceStreamState`, `VERSION`, `verify_blink_stream` to `anim_project`; re-exports via `pub use`

### Added by WP23 Blueprint Tasks 05–09 (2026-11-23–24)

- `crates/anim_character/src/ik/mod.rs` — Task 05: `solve_full_body` (scratch solve, blend, terminal orientation, owner-root compose, socket resolve); `ik_truth` 18 + `ik_stubs` 2 tests; 4 solver kinds
- `crates/anim_character/src/ik/two_bone.rs` — Task 05: analytic two-bone IK with limit conflict reporting, pole sources (Fixed/Bone/AuthoredSign)
- `crates/anim_character/src/ik/fabrik.rs` — Task 05: FABRIK with separate position/orientation tolerance
- `crates/anim_character/src/ik/ccd.rs` — Task 05: CCD with gain and per-iteration limit enforcement
- `crates/anim_character/src/ik/jacobian.rs` — Task 05: Jacobian DLS with lambda, singular eps, max delta
- `crates/anim_character/src/ik/switch.rs` — Task 05: `blend_ik_fk`, `lerp_angle` (half-open [-π, π))
- `crates/anim_character/src/motion/mod.rs` — Task 06: `GroundPlane`, `GroundContact`, `ContactLock`, `LockRelease`, `stabilize_contacts` (bounded pelvis); `ground_contact` 12 tests
- `crates/anim_character/src/types.rs` — Task 05/07: `CharacterState.seed_from_worlds` (local = inverse(rest) × inverse(parentWorld) × pivotWorld); `CharacterState`, `ResolvedCharacter`, `RootTransform`
- `crates/anim_character/src/pose/mod.rs` — Task 05: `invert_affine`, `matrix_to_world_transform_with_depth`, `fk_eval_world`, row-major `Matrix3`, TRS arithmetic
- `crates/anim_sim/src/stages/character.rs` — Task 07: `CompiledCharacter`, `compile_character`, `solve_frame`, `CharacterFrame` (world_affines), `compile_all`
- `crates/anim_sim/src/step.rs` — Task 07: character solve at canonical ticks, evaluates snapshot for seeding
- `crates/anim_sim/src/state.rs` — Task 07: `initial_state` solves tick 0 with snapshot
- `crates/anim_sim/tests/character_replay.rs` — Task 07: 7 tests covering tick-zero pose, cold/warm-up/seek/checkpoint parity, legacy bytes and solved depth
- `crates/anim_render/src/draw_bones.rs` — Task 08: `rigid_attachment`, `character_affine_to_mat4`, `apply_character_attachments`; `apply_face_deform`
- `crates/anim_export/src/execution.rs` — Task 08: applies attachments after `extract_frame_with_camera`, before face deform/cel
- `crates/anim_headless/tests/rig_pixel.rs` — Task 08 decoded-pixel acceptance plus synthetic two-rig body/face Step-switch parity against a standalone variant render; suppressing the switch fails the exact-pixel assertion
- `crates/anim_test_support/src/scenes/clip.rs` — Task 09: `build_character_binding` (15 articulated bones / 26 art bindings, child-directed segment lengths, TwoBone IK chains, ten heel/toe contact spans measured from opaque sole pixels, 384 airborne targets, valid phase-linked bakes); `write_fixture` writes the document and measured manifest
- `crates/anim_test_support/tests/character_acceptance.rs` — Task 09: 480-tick contact/flight/landing trace, exact review frames, independently recomputed bake digests, and lock/target/binding/pelvis-limit mutation plants
- `crates/anim_headless/tests/export_pipeline.rs` — Task 09: 120-frame 1080p production export, six decoded review frames, exact frame-86 range mapping, and a binding-removal pixel control
- `benchmarks/scenes/level3_walk_jump_landing/manifest.json` — Task 09: scene counts (nodes=53, tracks=207, events=0), resource_counts (bones=15, contact_spans=10, airborne_target_keys=384), review frames

### Added by WP23 Blueprint Task 10 (2026-11-24)

- `crates/anim_project/src/schema/combat.rs` — Task 10: `CombatData` schema (weapons, grips, sequences, tracks, proposals); full validation; wire types mirror `anim_combat` types
- `crates/anim_project/src/schema/mod.rs` — Task 10: exports combat types; validator calls `CombatData::validate`
- `crates/anim_project/src/scene.rs` — Task 10: added `combat: CombatData` field to `SceneData`
- `crates/anim_commands/src/commands/combat.rs` — Task 10: 11 commands (SetCombatData, SetCombatSequence, RemoveCombatSequence, UpsertWeapon, RemoveWeapon, UpsertGrip, RemoveGrip, UpsertWeaponTrack, RemoveWeaponTrack, UpsertCorrectionProposal, RemoveCorrectionProposal) with exact inverses
- `crates/anim_commands/src/command.rs` — Task 10: Command variants and dispatch for all 11 combat commands
- `crates/anim_commands/src/commands/mod.rs` — Task 10: exposes `combat` module
- `crates/anim_project/tests/combat_schema.rs` — Task 10: operand, reference, action, transition, timing and version refusal tests
- `crates/anim_commands/tests/combat_commands.rs` — Task 10: registry dispatch, candidate validation, exact inverses and event-time preservation
- `crates/anim_combat/src/wire.rs` — Task 10: project-to-domain load adapter used by simulation compile
- `crates/anim_combat/tests/wire_adapter.rs` — Task 10: full operand parity and runtime-flag reset tests

### Added by WP23 Blueprint Task 11 (2026-11-24)

- `crates/anim_combat/src/combat/timeline.rs` — `CompiledTimeline::compile` v4: exact frame-unit timing links, half-open intervals, once-only triggers, canonical occurrence IDs and transition enforcement
- `crates/anim_combat/src/combat/ordering.rs` — canonical trigger/interval ordering
- `crates/anim_combat/src/weapon/actions.rs` — record-aware weapon state transitions
- `crates/anim_combat/tests/combat_truth.rs` — 23 tests, including window-membership and participant/entity source plants

### Added by WP23 Blueprint Task 12 (2026-11-24)

- `crates/anim_sim/src/stages/combat.rs` — Compiles saved choreography and samples character reactions, prop transforms, off-hand IK and separation on the simulation clock.
- `crates/anim_sim/tests/combat_replay.rs` — 14 tests covering combat through fixed-step, checkpoint, seek, export warm-up, prop trails and checkpoint trail-policy hashing.

### Added by WP23 Blueprint Task 13 (2026-11-24)

- `crates/anim_sim/src/events.rs` — contact audio/effect schedule compilation, exact subframe audio and ceiling-tick effect ownership
- `crates/anim_scene/src/events.rs` — contact-audio merge/deduplication
- `crates/anim_sim/src/particles.rs` — posed contact-effect spawning
- `crates/anim_export/src/execution.rs` — contact audio/effects in full and partial exports
- `crates/anim_headless/tests/export_pipeline.rs` — contact-cue subrange parity, exact PCM onset and missing-asset refusal

### Added by WP23 Blueprint Task 14 (2026-11-24; repair committed in `7bc2aca`)

- `crates/anim_combat/src/weapon/trail.rs` — rate-aware trail sampling, speed width, age fade and tick-rate agreement
- `crates/anim_sim/src/stages/combat.rs` — bounded tip history, detach/gap clearing and trail extraction
- `crates/anim_render/src/trail.rs` — beveled ribbon geometry, packed GPU buffers and allocator records
- `crates/anim_render/src/{draw_list.rs,device.rs,passes/ordered_2d.rs}` — reserved trail draw key and sorted indexed submission
- `crates/anim_vfx/src/stylized/sword_trail.rs` — bounded bevel tessellation
- `crates/anim_headless/tests/export_pipeline.rs` — curve/occluder/disabled/grip-shift/warm-up proof

### Added by WP23 Blueprint Task 15 (2026-11-24; repairs committed in `7bc2aca`)

- `crates/anim_project/src/schema/skin.rs` — versioned weighted mesh, inverse binds, validation and canonical weight tolerance
- `crates/anim_project/src/schema/character.rs` — optional `skins` map; missing entries remain rigid
- `crates/anim_commands/tests/character_commands.rs` — skinned binding registry/undo/redo and invalid rejection
- `crates/anim_render/src/skinning.rs` — CPU linear-blend reference, depth deltas, full-geometry topology version, mesh packing and GPU buffers
- `crates/anim_render/tests/skin_reference.rs` — 11 numerical/history/packing tests
- `crates/anim_character/src/{pose/mod.rs,types.rs}` — FK depth accumulation and rest-depth-cancelling authored seed
- `crates/anim_sim/tests/character_replay.rs` — solved-depth reconstruction test
- `crates/anim_render/src/draw_bones.rs` and `crates/anim_export/src/execution.rs` — shared mesh/rigid perspective depth-delta convention


### WP23 Blueprint Tasks 16–19 (2026-11-25)

- `crates/anim_render/src/skinning.rs` — weighted mesh submission, stable atlas coordinates, bounded buffers, and previous positions for motion.
- `crates/anim_headless/tests/export_pipeline.rs` — decoded checker and trimmed-cloak exports, plus face fade endpoints and range parity.
- `crates/anim_render/tests/support/weighted_mesh.rs` — GPU buffer reuse, allocation refusal, seek, resize, and painter-order coverage.
- `crates/anim_scene/src/face_cel_override.rs` and `crates/anim_render/src/face_draw.rs` — exact fade sampling and full or masked linear-HDR compositing.

### WP23 Blueprint Tasks 20–23 (2026-11-25)

- [Authored camera sampler and movement input](crates/anim_camera/src/authored.rs) — track sampling, saved movement and shot-board adaptation, and evaluated camera matrices paired with optics.
- [Evaluated movement controller](crates/anim_camera/src/movement/evaluated.rs) — solved subject inputs, exact shot time, protected channels, and replayable camera history.
- [Obstacle resolution](crates/anim_camera/src/movement/obstructions.rs) — missing or empty geometry, ordered candidate selection, fallback, and diagnostics. The query math lives in [collision.rs](crates/anim_camera/src/movement/collision.rs) and [occlusion.rs](crates/anim_camera/src/movement/occlusion.rs).
- [Camera movement schema](crates/anim_project/src/schema/camera.rs) — saved obstruction inputs and fallback, distinct missing and empty occluders, and zero aperture and shutter values.
- [Typed optics](crates/anim_core/src/camera_optics.rs) and [movement publication](crates/anim_camera/src/movement/post_params.rs) — focus, shutter, motion history, and explicit preview effect levels.
- [Render frame extraction](crates/anim_render/src/draw_list.rs) carries exact project position and optional camera optics. [VFX post ordering](crates/anim_vfx/src/post/order.rs) compares project positions directly.
- [Render device](crates/anim_render/src/device.rs), [render targets](crates/anim_render/src/targets.rs), [ordered shader](crates/anim_render/src/shaders/ordered_2d.wgsl), and [post shader](crates/anim_render/src/shaders/post.wgsl) — optional depth and velocity attachments, generated geometry uniforms, and HDR focus and shutter passes.
- [Preview quality policy](crates/anim_editor/src/preview_quality.rs) — editor effect levels map to full optics, shutter only, or optics off.
- [Camera truth](crates/anim_camera/tests/camera_truth.rs), [movement and obstruction tests](crates/anim_camera/tests/movement.rs), and [camera-post GPU tests](crates/anim_render/tests/camera_post.rs) — verification from fixed-tick input to rendered pixels.

### WP23 Blueprint Tasks 24–25 (2026-11-25)

- [Desktop offscreen preview](crates/anim_app/src/preview.rs) and [export execution](crates/anim_export/src/execution.rs) use the shared playback session.
- [Camera planner](crates/anim_camera/src/choreography/planner.rs) builds typed proposals and applies them through camera and shot-board commands.
- [Saved camera plan and protected edits](crates/anim_project/src/schema/camera.rs) are part of the authored camera schema.
- [Frame parity](crates/anim_playback/tests/frame_parity.rs), [choreography](crates/anim_camera/tests/choreography.rs), and [planner API tests](crates/anim_camera/tests/planner_surface.rs) cover replay, planning, persistence, and atomic edits.

### WP23 Blueprint Tasks 26–28 (2026-11-26; committed in `7bc2aca`)

- [Editor session](crates/anim_editor/src/session.rs) and [transport](crates/anim_editor/src/transport.rs) drive revision-safe preview, project/scene loading, play/pause, stepping and undo/redo.
- [App entry point](crates/anim_app/src/main.rs), [window routing](crates/anim_app/src/window.rs), [offscreen preview](crates/anim_app/src/preview.rs) and [presentation shader](crates/anim_app/src/present.wgsl) implement live surface presentation, resize/recovery and paused-no-spin behavior.
- `benchmarks/scenes/level3_{walk_jump_landing,basic_weapon_attack,two_character_exchange,dodge_roll_expression,cinematic_reaction}/` contain the five production scenes and `review.json` records; all five remain `pending_human_review`.
- `tools/verify_level3_production.ps1` runs five-scene 1080p ProRes repeat/subrange/resource checks and four negative controls. Its passing evidence belongs to `7bc2aca`, not current HEAD `964068a`.

### Production character upgrades (2026-11-27–29; committed `eea4828..964068a`)

- [Character asset specification](docs/production/character-asset-specification.md) and [shared pack schema](crates/anim_project/src/schema/character_pack.rs) define the authoring/import/validation contract.
- [Character-pack importer](crates/anim_project/src/import/character_pack.rs) and [persistence CLI](crates/anim_headless/src/character_pack.rs) provide deterministic single/all-rig import, general cels and asset-first atomic publication.
- [Rig catalog](crates/anim_project/src/schema/character_variant.rs), [scene evaluator](crates/anim_scene/src/evaluator.rs), [simulation character stage](crates/anim_sim/src/stages/character.rs) and [render draw list](crates/anim_render/src/draw_list.rs) implement one-actor rig switching, active-only solving and topology/history invalidation.
- [Atlas paging](crates/anim_render/src/texture.rs) and [render device](crates/anim_render/src/device.rs) implement deterministic pages, per-draw bind-group switching and GPU memory accounting.
- [Deformation schema](crates/anim_project/src/schema/deformation.rs), [scene resolver](crates/anim_scene/src/deformation.rs), [skinning](crates/anim_render/src/skinning.rs) and `SetSkinDeformation` implement rest-space morph/FFD deformation before weighted skinning with exact undo/redo.

### Native character authoring controls (2026-11-29)

- [Character panel helpers](crates/anim_editor/src/panels/character.rs) provide deterministic rig/weighted-art choices, exact-playhead Step keys and validated deformation commands.
- [Editor session](crates/anim_editor/src/session.rs) submits atomic panel transactions and initializes undo/redo depth from the processor.
- [Character authoring window](crates/anim_app/src/editor_ui.rs) renders the native egui panel and keeps deformation drafts local until Apply/Clear.
- [App event loop](crates/anim_app/src/main.rs) and [surface presentation](crates/anim_app/src/preview.rs) route UI events, redraw consumed input, and render egui after the viewport blit without changing export/offscreen recipes.

### Per-rig face binding (2026-11-29)

- [Face data schema](crates/anim_project/src/schema/face_data.rs) defines `CharacterFaceBindingV1`; [character validation](crates/anim_project/src/schema/character.rs) and the [variant catalog](crates/anim_project/src/schema/character_variant.rs) enforce rig-local nodes, complete catalogs and one document face owner.
- [Face publication](crates/anim_scene/src/face_state.rs) accepts an explicit target while preserving the legacy global-target wrappers.
- [Playback face oracle](crates/anim_playback/src/face.rs) and [frame assembly](crates/anim_playback/src/frame.rs) select active target/parts for framing, deform, cel and cull on one face stream.
- `SetCharacterFaceBinding` in [character commands](crates/anim_commands/src/commands/character.rs) provides exact default/variant undo/redo.
- [Frame parity](crates/anim_playback/tests/frame_parity.rs) and [rig pixels](crates/anim_headless/tests/rig_pixel.rs) prove A→B target/part switching, stream continuity and exported-pixel parity.

### Multi-rig combat mapping (2026-11-29)

- [Combat schema](crates/anim_project/src/schema/combat.rs) defines `CombatRigBindingV1` and complete participant/rig catalogs; [variant validation](crates/anim_project/src/schema/character_variant.rs) and document validation allow multi-rig participants only when every logical hand/bone resolves.
- `SetCombatRigBindings` in [combat commands](crates/anim_commands/src/commands/combat.rs) replaces one participant catalog atomically with exact undo/redo.
- [Combat simulation](crates/anim_sim/src/stages/combat.rs) resolves active-rig sockets and bones for grips, off-hand solve, reactions and contact capsules while preserving global action/contact IDs and checkpoint state.
- [Schema tests](crates/anim_project/tests/combat_rig_bindings.rs), [command tests](crates/anim_commands/tests/combat_commands.rs), [replay tests](crates/anim_sim/tests/combat_rig_variants.rs) and [exported-pixel parity](crates/anim_headless/tests/combat_rig_pixel.rs) cover validation, exact undo, switched behavior, participant-scoped logical hands, non-participant characters, seek/checkpoint/save/reopen/fresh-run parity and standalone-reference pixels.
