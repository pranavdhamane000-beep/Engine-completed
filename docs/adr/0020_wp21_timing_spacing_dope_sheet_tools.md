# ADR-020: WP21 — Timing, Spacing and Dope-Sheet Production Tools

**Date**: 2026-11-14
**Status**: Accepted
**Supersedes**: —
**Related**: ADR-0005 (WP01 rational time), ADR-0007 (WP03 commands/undo), ADR-0008 (WP04 snapshots/events), ADR-0016/0017 (WP19 face), ADR-0018 (WP14 VFX), ADR-0019 (WP20 action mechanics)

---

## Context

WP21 (spec §43) gives animators and timing directors the inspection tools that
make Level 3 motion readable: dope sheet, X-sheet, spacing charts,
velocity/acceleration curves, frame exposure (ones/twos/threes), onion skinning,
pose ghosts, phase markers, anticipation/recovery review, silhouette checks, arc
checks, annotations and command-based copy/paste.

The spec is explicit about the boundary: *"The tools measure and organize
animation. They do not automatically make motion 'good.'"* Every decision below
follows from that sentence — nothing in this work package makes an aesthetic
claim, and nothing writes to the document except through a WP03 command.

Delivered surface: `anim_editor/src/timing/` (19 modules + mod.rs), `anim_project`
schema (`timing.rs`, `annotations.rs`), `anim_commands/src/commands/timing.rs`
(19 command variants), `anim_export/src/timing_isolation.rs`, and the bundled
`assets/timing/checklists/level3_action.json`.

Constraints the dependency graph imposed:
- `anim_commands` cannot depend on `anim_editor`, `anim_actions`, `anim_character`
  or `anim_sim` → timing command payloads carry `anim_project::schema` types
  (the same lesson recorded in ADR-0017 and ADR-0018).
- Dope-sheet rows come from four different owners with **two time currencies**:
  node property tracks and WP20 channel writes are `Rational` SECONDS, face
  timeline keys are `FramePos` ticks. The model carries both.
- The editor is the first consumer that needs scene evaluation for measurement,
  so `anim_editor` gained `anim_scene` (and `anim_assets`) as dependencies —
  sanctioned by §43 ("anim_editor depends on project/command/scene/simulation/
  public APIs"). It gained `anim_render` on NO body: measurement never needs the
  GPU path.

---

## Decisions

### D1: One row/key model shared by the dope sheet and the X-sheet

§43 requires "Dope sheet and X-sheet share the same underlying row/key model,
so views cannot disagree." `timing::model::DopeSheetModel` is that single
source: `rows: Vec<KeyRow>`, `blocks: Vec<IntervalBlock>`,
`markers: Vec<PhaseMarkerView>`, `annotations: Vec<AnnotationId>`, all in
canonical order with a domain-separated `model_digest()`.

`XSheetView::from_model(&DopeSheetModel, &ViewConfig)` reads the model and never
re-opens the document. There is no second code path that could disagree.

### D2: Key identity is (owner, channel role, exact time); the slot id is derived

The spec's `KeySlot.key: StableId` implies a stored key identity. This engine has
none — a property key is identified by `(node, property, exact rational time)`,
and that triple is what commands address. So `KeySlot.key` is a
**deterministic view id**: BLAKE3 over the canonical identity material, domain
`anim_engine/key_slot_id_v1`, truncated to u64.

Consequences, all deliberate:
- Same document ⇒ same ids in every process and every cache state (§43
  validation: identical report hashes across threads/cache states).
- Moving a key changes its id, which is exactly §43's "paste assigns new IDs".
- A selection is therefore **re-resolved** against the current model after every
  revision change; unresolvable handles are reported stale and the operation
  refuses (`resolve_selection` → `SelectionResolution { live, stale }`). §43:
  "Stale selection entries are filtered and reported; commands do not partially
  apply."

`KeyRowId` and `PhaseMarkerView.id` follow the same derivation rule.

### D3: Every slot carries BOTH time currencies

`KeySlot { time: Rational (exact seconds), frame: FramePos (grid floor), origin,
flags }`. §43's data sketch pins `KeySlot.time: FramePos` for display, but
commands must locate keys by EXACT time or they would hit the wrong key when two
keys share a frame. Holding both makes the loss explicit instead of reintroducing
a conversion at every call site.

Field order in `KeySlot` IS the canonical order (time-major), so the derived
`Ord` sorts keys along the timeline. `append_canonical` deliberately keeps its
released field order and is documented as NOT declaration order.

### D4: Channel ownership is explicit; face rows are scene-owned

`ChannelOwner::Node(NodeId) | Face(SceneId)`. The face timeline is scene-level
data (WP19), so faking a node for it would have produced rows that no track
lookup can resolve. The trade-off is stated in D14: face rows display in the
dope sheet but are not editable through the WP21 timing command set.

### D5: Views are content-addressed by (document digest, revision, config digest)

`timing::cache::TimingViewCache` keys on exactly the §43 triple.
`cache_key()` hashes the whole document (canonical JSON → BLAKE3, the WP02/WP03
path), plus `Revision`, plus a domain-separated `ViewConfig::digest()`.

Eviction is **deterministic**: over capacity, the canonically-smallest key goes.
No wall clock, no access-order hash map — `BTreeMap` throughout, so §43's
"identical input/config must yield identical report hashes across cache states"
holds by construction rather than by argument.

### D6: Spacing and derivatives are measured, never invented

- `measure_spacing` returns exact rational frame distances (`min/max/mean`,
  `uniform`) and reports `TooFewKeys`/`CoincidentFrames`/`DistanceOverflow`.
- `derivatives` samples on the exact tick grid via
  `anim_scene::properties::evaluate_property` — the SAME versioned EASING_V1 the
  evaluator and renderer use. The editor carries no second interpolation
  implementation.
- `velocity[i] = value[i+1] - value[i]`, `acceleration` = difference of adjacent
  velocities, per §43.
- Too few samples ⇒ `TimingError::InsufficientSamples`, never extrapolation.
- Non-numeric (Bool/Text) and nonfinite samples become **gaps that are
  preserved**, reported once per row rather than poisoning normalization.
- Normalization by max-abs exists only in `curves::CurveView::normalized`; the
  raw measurement stays in the series and in every report.

### D7: Exposure conversion never invents a pose

`to_cadence` (ones → twos/threes) selects **authored hold-start poses** and
records every `dropped` frame. `back_to_ones` classifies each frame as either
resolved (an authored pose on that frame, or a pose explicitly HELD by a Step
key) or `needs_generated_key`, setting `requires_animator_approval`. It never
emits a generated key: insertion requires an explicit `PlaceKey` command
(§43: "No automatic key insertion may happen without an explicit command and
provenance flag").

`KeyFlags::STEPPED` is set during derivation from the outgoing easing, so
"held" is one flag test everywhere instead of a block scan.

### D8: Overlay data is project data, session-only state is not

`anim_project::schema::timing::TimingData` (markers, ghosts, exposure maps,
preferences) and `schema::annotations::TimingAnnotations` are new
`#[serde(default)]` fields on `SceneData`. §43 requires annotations/ghosts/
markers/preferences to be "saved as project data or explicitly marked
session-only"; selection, drag previews, scroll position and onion depth are
session-only and live in `KeySelection`/editor state only.

### D9: No schema-version bump; additive fields with current-version defaults

`PROJECT_SCHEMA_VERSION` stays 2. Pre-WP21 documents deserialize to
`TimingData::new()` / `TimingAnnotations::new()`.

Hand-written `Default` impls are **load-bearing**: the derived default set
`version: 0`, which the section validator rejected — exactly the WP19
integration-layer bug, recurring. `migration_chain_v0_to_current` now asserts
that a migrated document arrives at the CURRENT version with empty contents
("the migration invents nothing").

### D10: Marker provenance is four-valued and derived data stays read-only

`MarkerViewOrigin::{Manual, Generated, Cut, Phase}`. Manual/Generated mirror the
persisted `MarkerOrigin` (a Generated marker exists only because an animator ran
`PlaceMarker` on a WP20 boundary); Cut comes from `SceneMarker { kind: Cut }`;
Phase is computed at view time.

Phase markers resolve through `anim_actions::resolve_action_phase` — the SAME
function the `anim_sim` stage uses. The editor re-bakes nothing and duplicates no
phase arithmetic (the WP20 "never re-bake" rule, extended to the view layer).

### D11: Nineteen timing commands, every one with an exact inverse

`MoveKeys, ScaleKeys, NudgeKeys, PlaceKey, DeleteSelection, RestoreKeys,
HoldRange, SetKeyEasings, RemoveHolds, ReexposeRange, PlaceMarker, RemoveMarker,
EditAnnotation, RemoveAnnotation, SetGhost, RemoveGhost, ClipboardPaste,
RemovePastedKeys, SetTimingPreferences`.

The 12 §43-named commands plus 7 inverse-support commands (the WP19 pattern:
13 named + 9 inverse). Multi-key operations validate the ENTIRE batch before the
first write, so a rejection leaves nothing behind; `CommandProcessor` additionally
executes on a clone.

`MoveKeys` vacates all source slots before claiming targets, so sliding a whole
block one second onto its own vacated range succeeds while a single key aimed at
an occupied time is refused.

### D12: Paste collision policy is explicit and deterministic

`PastePolicy::{Refuse, Shift, Overwrite}` — §43: "Overlapping paste is shifted,
refused or overwritten only by explicit collision policy."

`Shift` needed a definition that terminates on exact rationals: advance the whole
block by the gap to the next existing key after the collision; when the collision
is past the last key, step by the payload's own minimum inter-key span (fallback
1 frame), iterating until collision-free, with a hard attempt bound so a
pathological track yields a typed error instead of spinning. The resulting
placement is a pure function of (document, payload, offset), so it reproduces
across processes.

The inverse `RemovePastedKeys { placed, overwritten }` removes exactly what was
inserted and restores exactly what was displaced, which makes redo of a paste
re-derive to the identical state.

### D13: The clipboard is a versioned canonical payload with a digest

`ClipboardPayloadV1 { version, entries }` with entries canonically ordered by
(node, property, time); `digest()` is domain-separated BLAKE3 over those bytes
(`anim_engine/timing_clipboard_v1`). Copy is selection-order agnostic — proven by
test. External text goes through `parse_external`, which rejects unknown fields
at BOTH the top level and per entry (§43: "parsed by versioned schema and unknown
fields are rejected") and maps a version mismatch to
`TimingError::ClipboardVersion { found, supported }`.

### D14: Face rows are displayed, not edited, by the timing command set

Face timeline keys are addressed by `(channel, tick)` and mutated by WP19's
`AddFaceKey`/`RemoveFaceKeys`/`RestoreFaceKeys`. Re-targeting a face key into a
node property track would corrupt both, so `clipboard::copy` refuses a face row
with a typed error naming the WP19 route, `sample_row` reports face rows as
having no evaluable node track (the face solver owns that evaluation), and
`to_cadence` refuses a face-owned row (no drawable group). Display coverage is
complete; edit authority stays with WP19. Deferred to the cross-WP integration
pass.

### D15: Drawable group identity is the scene node

`DrawableGroupId(NodeId)`. §43 names a `DrawableGroupId` type that does not exist
upstream; the draw list's group key IS the node (`DrawItem.entity == NodeId`), so
aliasing it avoids inventing a second identity that would need reconciling.
Particle groups are not exposure targets in this pass, and
`ExposureMapData` gained an explicit `base: FramePos` so a schedule is
self-contained (validated: `base <= source_ticks[0]`, strictly increasing ticks,
in-range strictly increasing override indices).

### D16: Arc measurement is space-agnostic; the caller supplies the projection

`measure_arc(path: &[ProjectSample], thresholds)` computes circumradius and turn
from consecutive triples. `PlaneTransform` (scale/offset) is how the editor
requests SCREEN space; identity measures WORLD space. `anim_editor` therefore
takes no `anim_render` dependency for analysis, and there is exactly one
implementation of the curvature math.

Degenerate handling follows §43 literally: collinear or coincident triples become
`DegenerateCollinear` entries in `degenerate_frames` and do NOT set `clean =
false`, while a tight radius, an excessive turn, or a nonfinite sample DO. A
measurable turn still counts toward `mean_turn_radians` even when no
through-circle exists — a straight run has a direction, it just has no radius.

### D17: Silhouette analysis is the deterministic CPU path

`measure_silhouette(&SceneSnapshot, at, resolution)` rasterizes visible, non-zero
opacity nodes into a bounded buffer (clamped 16..512 per axis, clamp reported)
using the pinned 10-unit view height, and emits the five §43 metrics:
`coverage_area`, `bounding_box_fill`, `foreground_background_contrast`,
`self_occlusion`, `pose_readability`.

**Scope limit, stated not hidden**: the evaluated snapshot carries world
transforms but no artwork pixel extents, so each part rasterizes as a unit quad
(1×1 world unit) transformed by its matrix, and the covered region is that quad's
axis-aligned bounding box. The report carries `unit_quads: true` permanently, so
no reader can mistake these numbers for per-pixel artwork coverage. This measures
STAGED silhouette — which is what the readability/occlusion checks need — and
exact per-cel coverage is deferred to the cross-WP render integration, where
artwork extents arrive with the draw layers.

`pose_readability` is a plain mean of three of the measured quantities, not a
quality score, and is labelled as such.

### D18: The review report distinguishes authored / generated / inferred

`PhaseSource { Authored (3), Generated (2), Inferred (1) }` with `confidence()`.
`measure_phases` produces Generated legs from WP20 provenance; `infer_phases`
derives Anticipation/Contact/FollowThrough/Recovery buckets from an authored key
distribution and marks every one Inferred. `review_action` picks the
highest-confidence measurement per leg and, with `accept_inferred: false` (the
default), inferred data CANNOT satisfy a required phase — a missing phase reads
`Verdict::Missing` and emits a `missing_phase` warning.

`TimingReport` carries `document_digest` and `digest()`; its phase list is
canonically sorted so a report's digest is independent of the order the caller
supplied measurements in.

### D19: Export overlay isolation is verified against the renderer's own input

`anim_export::timing_isolation` computes `MediaInputs` per frame —
`snapshot_hash`, `events_hash`, and a digest of the extracted `RenderFrame` — for
the document as authored and for `strip_overlays(document)`, then asserts
equality while requiring the PROJECT digest to differ.

The draw digest covers the complete item payload: entity, draw index, layer
order, material pass, view depth, both transforms, alpha mode, opacity, tint and
velocity validity, plus the camera pair, cut flag, quality and revision.

**This decision was hardened by its own negative control.** An earlier version
hashed only identity and ordering; the "a real animation change must be caught"
test failed, exposing that a translating node produced an unchanged digest — i.e.
every positive isolation assertion was vacuous. The test
`the_fixture_actually_produces_draw_items_that_move` now runs first and fails
loudly if the fixture ever stops producing media-varying draw lists, so the
isolation proofs cannot silently degrade into comparing empty inputs.

### D20: The bundled Level 3 checklist is compiled in and pinned to the defaults

`assets/timing/checklists/level3_action.json` (version 1) ships the phase windows
plus seven review lines, one of which (`overlays_off_in_export`) is blocking.
`include_str!` makes it part of the build; `load_checklist` refuses an unknown
version rather than falling back to defaults; and
`ReviewRules::default() == load_checklist(LEVEL3_CHECKLIST_JSON)` is asserted in
test, so the human-readable asset and the compiled rules cannot drift apart.

### D21: Painter and panels stay pure data

`timing::painter::GridPaint` computes column/row geometry, key dots, block
rectangles and marker/annotation strips from (model, request, caller-resolved
annotation frames). No egui type appears anywhere in `anim_editor/src/timing/`.
Annotation strips are positioned only from frames the caller supplies — an empty
slice draws nothing rather than synthesizing positions. §43: "Panels never own
authoritative data."

---

## Deviations from the spec sketch

| §43 sketch | Delivered | Why |
|---|---|---|
| `ChannelRef { node, channel: ChannelId, role }` | `ChannelRef { owner: ChannelOwner, channel: u64, role }` | Face channels are scene-owned, not node-owned; a `NodeId` field could not represent them honestly. |
| `KeySlot { key, time: FramePos, origin, flags }` | `KeySlot { time: Rational, frame: FramePos, origin, flags, key }` | Commands must address exact times; two keys may share a frame. |
| `StableId` assumed to exist in `anim_core` | lives in `anim_project::schema::dialogue` | Reused rather than duplicated; anim_core cannot own it (dependency direction). |
| `ExposureMap.group: DrawableGroupId` | `DrawableGroupId(NodeId)` + added `base: FramePos` | No group identity exists upstream; a schedule needs its own start frame to be self-contained. |
| `PoseGhost.captured: Arc<PoseSample>` | `Vec<GhostChannelSample>` | The document must round-trip through serde; `Arc` of an unsuitable type cannot be project data. |
| `measure_spacing(keys, rate) -> Result<SpacingChart>` | `measure_spacing` (chart) + `try_measure_spacing` (Result) + `measure_row_spacing` | The spec form discards row identity; three entry points avoid a fake `row` field. |
| `review_action(shot: &SceneSnapshot, rules)` | `review_action(scene, document_digest, phases, rules)` | Phases and authored keys are document data; a snapshot carries neither mechanic instances nor property tracks. |
| `measure_arc` implies the crate owns screen projection | caller supplies `PlaneTransform` | Keeps one camera implementation in `anim_render` and out of the editor's dependency set. |
| §43 lists `timing/analysis.rs`, `painter.rs` etc. without semantics | analysis = read-only batch + cache; painter = layout data | Chosen to satisfy "batch analysis is read-only and produces artifacts beside the project" and "panels never own authoritative data". |
| File list omits `action.` prefix source | uses `anim_actions::types::ACTION_PROPERTY_PREFIX` | The prefix constant lives in `types.rs`, not `baker.rs` as first assumed. |

---

## Consequences

**Positive**

- One model drives the dope sheet, X-sheet, onion, painter and every measurement,
  so views cannot disagree.
- Views and reports are content-addressed: proof of determinism is a digest
  comparison, not a code read.
- Nothing in the package can write to the document except through a command, and
  every command has a tested exact inverse.
- §43's "500 read-only calls must not change the document digest" is enforced
  literally, at 500 iterations.
- Overlay data persists and survives save/load while being provably absent from
  the renderer's input — including the draw list the GPU would consume.
- Spacing/derivative measurement reuses EASING_V1 instead of shipping a second
  interpolator.
- No new external dependency: `anim_editor` gained only in-workspace crates
  (`anim_scene`, `anim_assets`).

**Negative / accepted**

- Face rows are display-only in the timing tools (D14); editing them stays with
  WP19 commands until the cross-WP integration pass.
- Silhouette metrics use unit-quad AABB coverage (D17); per-cel accuracy waits on
  the render integration that brings artwork extents.
- Arc screen-space projection is caller-supplied (D16); the engine does not
  verify that the transform the editor passes matches the render camera.
- `infer_phases` uses a largest-value-jump heuristic for the contact moment —
  adequate for a suggestion, not a semantic analysis, and always flagged Inferred.
- Selection is session state reconstructed from derived ids rather than stored
  ids; a moved key changes its id by design, so a stale selection refuses the
  operation instead of following the key.
- Onion/ghost display offsets are floored to whole frames for presentation, and
  the flooring is reported per ghost.

---

## Validation

| Suite | Tests | What it proves |
|---|---|---|
| `anim_editor/tests/timing_purity.rs` | 11 | 500 derives never change the document digest; identical model digests; row/role coverage (property, camera, action, face); `Generated` vs `Authored` provenance; subframe key flooring; block/key invariants; marker merge (Manual/Generated/Cut/Phase) and canonical order; dismissed-annotation config gating; role filters + digest sensitivity; stale revision refused; cache hit/miss, `Arc` identity, deterministic bounded eviction; X-sheet ↔ model agreement (change/hold cells, filters never alter surviving cells); selection live/stale split with dedup + cross-row id rejection |
| `anim_editor/tests/timing_undo.rs` | 28 | undo/redo exactness for every command family; occupied-time move refused with no history entry; whole-block self-overwrite move; reciprocal scale identity; zero-scale and zero-nudge refused; place/delete/restore payload exactness; partial-batch atomicity (no prefix commits); copy canonicity + order-independent digest; stale-selection refusal; face-row copy refusal; paste restore of keys AND selection; Refuse/Overwrite/Shift policies with exact shift arithmetic; deterministic multi-step shift walk; external clipboard version + unknown-field gating at both levels; hold-range easing restore; compaction redo + refusal on nothing to compact; exposure install/replace/clear round trip; marker/annotation/ghost lifecycles with dangling-reference refusal; preferences round trip; JSON dispatch losslessness across 10 variants; dry-run/apply agreement |
| `anim_editor/tests/timing_spacing.rs` | 26 | raw exact frame spacing (incl. 601/24-tick subframe gap), shuffle-invariance, insufficient-samples refusal, stepped-hold marking; velocity/acceleration as differences of adjacent samples with interval-end alignment, zero velocity across a hold, resumption after it, single-sample refusal, Bool channel gapped + reported once, face rows reported as non-evaluable; display-only normalization (raw preserved); ones→twos kept/dropped frames, threes, twos→ones needing approval, held-pose expansion, cadence range refusal; compaction proposals read-only; onion layers reuse the exposure schedule, out-of-window substitution disclosed, depth bound enforced; ghost capture canonical order + values equal to authored keys, exact and floored offsets, command persistence + reopen + undo |
| `anim_editor/tests/arc_silhouette_goldens.rs` | 25 | golden vectors: unit circle radius 1.0 with 20° turns, straight line all-degenerate yet clean, right-angle corner radius √2/2 with π/2 turn flagged sharp, 2-sample refusal, coincident/NaN gap handling, threshold validation, projection scales radius ×4 and translation is radius-invariant, nonfinite transform refused; silhouette coverage 0.01 / fill 1.0 / contrast 1.0 / readability 0.67 for one quad in a 100² buffer, stacked parts occlusion 1.0 + contrast 0.0, separated pair fill 2/3, resolution clamp disclosed, zero refused, bit-stability across 4 threads; marker lookup/snap/tally against the fixture; checklist↔default equality + version refusal; WP20 leg tiling golden (Setup 4+8, Contact 12+8, Settle 20+16); authored/generated/inferred separation and confidence precedence; painter geometry + annotation window filtering |
| `anim_export/tests/timing_isolation.rs` | 7 | **fixture self-check that draw lists actually vary** (the anti-vacuity guard); overlays change the project digest but never snapshot/event/draw digests; 16 toggle cycles media-stable; overlays survive save/reload; negative control proving a real draw-order edit IS caught; empty window and unknown scene refused; strip is idempotent and touches nothing but overlay fields |
| `anim_project/tests/persistence.rs` | +1 extended | migrated documents arrive at the current timing/annotations version with EMPTY contents ("invents nothing") |
| **Total new** | **97** | — |

Workspace gate (2026-11-14, RTX 3050 A present): **`wp00_gpu` pre-gate =
DiscreteGpu rank 0** → **fmt --all --check = 0 /
clippy --workspace --all-targets = 0 errors /
`cargo test --workspace --locked` = 0 failures — 1098 tests passing**, including
WP06 G5 goldens 8/8 and GPU smoke 2/2 live.

Environment note: C: reached 100% full during this package (the same failure mode
recorded on 2026-11-09). Resolved with user approval by deleting the rebuildable
`$CARGO_TARGET_DIR/debug/incremental` tree (6.3 GB); the gate was then run with
7.0 GB free. Disk remains tight — freeing space before the next large build is
advisable.
