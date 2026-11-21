# Architecture Decision Records — Index

| ADR | Title | Date |
|---|---|---|
| [0001](0001_workspace_toolchain.md) | Workspace + toolchain | 2026-11-04 |
| [0002](0002_gpu_backend_adapter.md) | GPU backend / adapter rule | 2026-11-04 |
| [0003](0003_adapter_luid_budget.md) | Adapter LUID correlation + budget | 2026-11-04 |
| [0004](0004_media_export_replace.md) | Media / export / replace probes | 2026-11-04 |
| [0005](0005_wp01_canonical_time_identity.md) | WP01 canonical time + identity | 2026-11-05 |
| [0006](0006_wp02_assets_manifest.md) | WP02 assets + manifest | 2026-11-05 |
| [0007](0007_wp03_commands_undo_persistence.md) | WP03 commands / undo / persistence | 2026-11-05 |
| [0008](0008_wp04_scene_snapshots_events.md) | WP04 scene snapshots + events | 2026-11-06 |
| [0009](0009_wp05_simulation_random_checkpoints.md) | WP05 simulation / random / checkpoints | 2026-11-07 |
| [0010](0010_wp06_forward_render_graph_g5_goldens.md) | WP06 forward render graph + G5 goldens | 2026-11-08 |
| [0011](0011_wp07_dxgi_budget_memory.md) | WP07 DXGI-budget memory (G6) | 2026-11-08 |
| [0012](0012_wp08_deterministic_offline_audio.md) | WP08 deterministic audio | 2026-11-08 |
| [0013](0013_wp09_headless_export_ffmpeg_verified_publication.md) | WP09 headless export | 2026-11-08 |
| [0014](0014_wp10_editor_integration_windows_ink.md) | WP10 editor integration + Ink | 2026-11-09 |
| [0015](0015_wp11_integration_testing_benchmarks_delivery.md) | WP11 integration tests / benchmarks / delivery | 2026-11-10 |
| [0016](0016_wp19_face_acting_dialogue.md) | WP19 face acting / dialogue | 2026-11-12 |
| [0017](0017_wp19_face_integration_layer.md) | WP19 face integration layer | 2026-11-13 |
| [0018](0018_wp14_secondary_motion_cinematic_vfx.md) | WP14 secondary motion + VFX | 2026-11-13 |
| [0019](0019_wp20_character_action_mechanics_library.md) | WP20 action mechanics library | 2026-11-13 |
| [0020](0020_wp21_timing_spacing_dope_sheet_tools.md) | WP21 timing / spacing / dope-sheet tools | 2026-11-14 |
| [0021](0021_wp21_correctness_repair_pass.md) | WP21-R Tier 1 correctness repair | 2026-11-15 |
| [0022](0022_wp22_correctness_repair_pass.md) | WP22 Tier 2 engine-semantics repair | 2026-11-16 |
| [0023](0023_wp22_tier3_blind_spot_closures.md) | WP22 Tier 3 blind-spot closures | 2026-11-17 |
| [0024](0024_export_spine_acceptance.md) | WP23 Task 1 export spine: acceptance + contract changes | 2026-11-19 |
| [0025](0025_mixer_correctness.md) | WP23 Slice C offline-mixer correctness, WAV range offsets (#22/#21) | 2026-11-19 |
| [0026](0026_readback_slots_consumed.md) | WP23 Slice D readback-slot ring capacity as a live input (#20) | 2026-11-19 |
| [0027](0027_artwork_atlas_substrate.md) | WP23 Slice E0 artwork atlas: the renderer samples for the first time | 2026-11-19 |
| [0028](0028_face_cel_override_records.md) | WP23 Slice E1a-1 face cel override records keep their fields | 2026-11-19 |
| [0029](0029_face_cel_resolution.md) | WP23 Slice E1a-2a scene-layer cel resolution (range/priority, refusal over guessing) | 2026-11-19 |
| [0030](0030_face_solve_stage_and_strict_gate.md) | WP23 #29-a face-solve stage driver-composed (spec's anim_sim home is a hard cycle) + `--strict` L0 cel-key gate | 2026-11-20 |
| [0031](0031_face_deform_draw_packet.md) | WP23 #29-R4 face-deform draw packet: versioned zone table, `draw_bones.rs` discipline, `face.wgsl` deliberately deferred | 2026-11-21 |
| [0032](0032_blink_stream_checkpoint_data.md) | WP23 #29-R2 blink stream as checkpoint data: gated append (zero digest movement), signature-before-hash refusal, the regeneration-masks-seeding trap | 2026-11-21 |
| [0033](0033_export_prepare_warmup.md) | WP23 Slice E2b export range warm-up through `prepare_export` (spec line 724) + face-stream warming across skipped frames; blink position-purity measured, strict refusal kept on rendered frames | 2026-11-21 |
| [0034](0034_blink_epoch_authoring.md) | WP23 Slice E2c blink epoch authoring command: `blink_epoch` field on `FaceData` + `set_blink_epoch` undoable command; epoch re-keys stream, checkpoint signature already covers it | 2026-11-21 |
| [0035](0035_authored_camera_export.md) | WP23 E3 authored cameras, render history and face LOD in headless export | 2026-11-21 |
