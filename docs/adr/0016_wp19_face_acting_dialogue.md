# ADR-0016: WP19 — Facial Acting, Expressions and Dialogue

**Date**: 2026-11-12
**Status**: Accepted
**Supersedes**: —
**Related**: ADR-0015 (WP11), ADR-0009 (WP05 simulation/random/checkpoints), ADR-0005 (WP01 canonical time), ADR-0008 (WP04 scene snapshots)

---

## Context

WP19 (spec §41, lines 2383–2488) adds Level 3 facial mechanics: a deterministic face rig, expression channels, emotional acting lanes, brows, eyelids, eyes, gaze, blink, jaw, mouth, teeth, tongue, viseme tracks, imported dialogue timing, close-up cel replacement and face LOD.

Key constraints from the spec:

- **No ML/AI runtime is permitted in WP19** (§41 Prerequisites) — every rule table is deterministic and human-editable.
- **Face channels are normalized [0,1]**; the lane order is fixed: `Baseline < Shot < Intent < Reactive` (§41 Algorithms).
- **Reaction lanes have a bounded amplitude** so automatic/layered systems cannot overwrite the authored baseline without control.
- **Only blink scheduling has a stream position**; its seed, epoch and consumed draw count are checkpointed — a seek restores those fields and replays forward (§41 Internal logic).
- **Blink timing uses a versioned Philox stream keyed by character ID and blink epoch.**
- **Gaze emits a `HeadLookRequest`** for WP12 rather than rotating the head directly; eyes may lead the head by authored frames; convergence is derived from the target position and the interpupillary distance.
- **Face evaluation uses absolute project/timeline data**, not mutable accumulators.
- **Dialogue importers live in `anim_project`** because their results become saved project data; they must not read files during evaluation.
- **The viseme set is versioned**: Sil, Ah, Ee, Ih, Oh, Oo, W, F, L, R, Mm, N, K.
- **A flat PCM envelope produces silence cues and a warning** — it must never invent mouth movement.
- **A missing L0 cel key blocks strict export**; the nearest-fallback path must be explicitly allowed and logged.

---

## Decisions

### D1: The face solver lives in `anim_character::face` and depends on `anim_core` + `anim_project` only

The solver must not depend on `anim_sim` (the simulation crate) — `anim_character` already depends on `anim_sim`, so pulling it into the face module would invert the intended layering and drag the simulation clock into a pure solver.

**Consequence**: the face tick is `anim_core::FramePos` (canonical project frames), NOT `anim_sim::SimTick`. This mirrors the WP18 hand module, which uses `anim_core::FramePos` for the same reason.

### D2: The published face schemas live in `anim_project::schema`, split per the spec's file list

| File | Contents |
|------|----------|
| `schema/face_rig.rs` | `FaceRigId`, `FaceChannelId`, `FaceChannel`, `FaceZone`, `FaceRig` |
| `schema/expression_library.rs` | `ExpressionPresetId`, `EmotionFamily`, `ExpressionPreset`, `ExpressionLibrary` |
| `schema/face_timeline.rs` | `ActingLaneId`, `FaceKeyframe`, `FaceTimeline`, `ActingLane` |
| `schema/dialogue.rs` | `VisemeId`, `StableId`, `CueSource`, `VisemeCue`, `DialogueLine`, `DialogueScript` |
| `schema/face_override.rs` | `OverrideId`, `CelRef`, `DeformMask`, `FaceCelLayer`, `FaceCelBlend`, `FaceKey`, `FaceCelOverride`, `FaceCelLibrary` |

`anim_project/src/schema.rs` was converted to `schema/mod.rs` to make room for the directory. The importers live in `anim_project/src/import/{animvis,viseme_csv,phonetic_text,pcm_envelope}.rs` — the spec's file list.

### D3: The Philox engine moved to `anim_core` — there is exactly ONE implementation

The blink stream needs Philox, but `anim_sim::random` is not reachable from `anim_character::face` (D1). Rather than duplicate the algorithm, the engine moved to `anim_core::philox` (pure, no dependencies) and `anim_sim::random` now re-exports it.

**The published Random123 KAT vectors stay in both crates** — the known-answer test is the contract that proves the single implementation is correct.

### D4: `Rational` and `FramePos` are now `Copy`

Both are small value types (`i128` pairs) that are copied by value everywhere in the workspace. Making them `Copy` removes hundreds of defensive `.clone()` calls and lets the face/hand code pass positions by value.

**Consequence**: `clippy::clone_on_copy` became an error across the workspace; the redundant clones were removed. The `Copy` derive is additive — no call site changed semantics.

### D5: `FramePos::from_f64` preserves the subframe fraction

The previous implementation truncated the subframe to zero (`(v - frame) as i128`), so `FramePos::from_f64(2.5)` silently became frame 2 with NO subframe — a position error of half a frame. This was found by the WP19 importer tests.

**Fix**: the fraction is preserved to 1 part in 1,000,000 of a frame (`Rational::new(num, 1_000_000)`), clamped into `[0,1)`.

### D6: The lane envelope uses i128 fractions instead of the BigInt-backed `Rational`

`anim_core::Rational` is exact but BigInt-backed, which made the per-tick envelope evaluation ~66 µs. The envelope is evaluated once per lane per tick, per character.

**Fix**: an internal `Frac { num: i128, den: i128 }` with checked operations and exact cross-multiplication comparison. The public API (`envelope_value`, `duration_to_frames`, `frame_rational`) is unchanged and still exact.

**Measured**: the 10⁶-iteration lane sweep went from 66 s to 2.9 s in a debug test binary.

### D7: The canonical channel list is a fixed 47-entry table

A dense, ordered list of `(name, zone, mirror partner)` tuples. The channel id IS the index. A rig with a hole in the list is invalid and aborts the load (§41 Error handling).

The canonical list covers 13 zones: Jaw, Mouth, Lips, Cheeks, Tongue, Brows, Eyelids, Eyes, Gaze, Nostrils, Nasolabial, Chin, Expression. Mirror pairs are declared by name and resolved to ids when the rig is built.

### D8: The reactive-lane amplitude is capped at 0.35

A reactive lane contributes `min(lane_weight * envelope, REACTIVE_MAX_AMPLITUDE) * preset_channel`. The cap is what stops an automatic/layered system from overwriting the authored baseline without explicit control.

### D9: `eval_face` publishes the fixed evaluation order

Baseline and key channels → expression presets → lane mixing in fixed priority order → blink and gaze → viseme/dialogue → hand/prop blockers → clamp (asymmetry, then ranges) → head-look request → face LOD → cel override.

The whole face is scaled by a single global amplitude factor AFTER the clamp so the published weights are always inside [0,1].

### D10: The blink stream position is `(epoch, draws, next_start)`

`advance_blink` keeps the active blink until it finishes, so advancing twice at the same frame consumes exactly one draw. A seek restores the checkpointed fields and replays forward; the stream never assumes previous mutable state.

---

## Consequences

**Positive**

- The face solver is a pure function of absolute project data plus one checkpointed draw count.
- No AI/ML runtime anywhere in WP19; every table is human-editable.
- The viseme set, the viseme→channel map, the phonetic rule table and the blink profile are all versioned project data.
- The workspace gate stays green: `fmt=0`, `clippy --workspace --all-targets = 0 errors`, `test --workspace --locked = 0` (805 tests).

**Negative / accepted**

- `FramePos` and `Rational` are now `Copy` — a workspace-wide API change, but additive and mechanically checked.
- The face tick is a canonical frame position, not a simulation tick. A sub-frame face evaluation is not expressible; this matches the WP18 hand module and keeps the solver free of the simulation crate.

**Remaining (cross-WP integration backlog, not WP19-specific)**

The scene/simulation/render/command integration layers (`anim_scene::face_state`, `anim_sim` face stages, `anim_render::face_draw`, the `anim_commands` face command set and the document schema migration) are deferred in the same way as the equivalent layers for WP12–WP18. They are a single cross-WP integration effort, not per-WP work.

---

## Validation

| Spec requirement (§41 Validation) | Test |
|---|---|
| All channels remain normalized under 10⁶ randomized lane stacks | `face_channels::all_channels_remain_normalized_under_a_million_randomized_lane_stacks` |
| Preset intensity and lane priority produce identical results across runs | `face_channels::preset_intensity_and_lane_priority_produce_identical_results_across_runs` |
| Blink sequences regenerate exactly from epoch/draw state | `face_blink_gaze::blink_sequences_regenerate_exactly_from_the_epoch_and_draw_state` |
| Gaze lead and convergence match analytic references | `face_blink_gaze::the_gaze_lead_matches_the_analytic_reference`, `..._convergence_matches_the_analytic_reference` |
| Every viseme importer produces identical ordered cue lists | `face_visemes::every_importer_produces_an_identical_ordered_cue_list` |
| Dialogue cues remain within ±1 authored frame after seek | `face_visemes::dialogue_cues_stay_within_one_authored_frame_after_a_seek` |
| Face cel override culling matches expected layer visibility | `face_visemes::the_cel_override_culling_matches_the_expected_layer_visibility` |
| Save/load and migration preserve timelines exactly | `anim_project` schema round-trip tests (dialogue/face timeline) |
