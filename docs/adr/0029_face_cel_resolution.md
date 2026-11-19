**2026-11-20 E1a-2c update:** Full-face Replace with ALL mask now substitutes the resolved image on the existing drawable and is verified through published pixels with an override-free control. Partial layers, cross-fades, other masks, and absent drawable targets refuse; deformed face rendering and solver-derived L0 selection remain open.

**2026-11-20 update — E1a-2b:** Production export invokes publication at each rendered scene position. Resolution failures retain their typed scene error under `ExportError::FaceCel`. A resolved override is also refused as `FaceCelDrawingUnavailable`: drawing is still E1a-2c, and accepting the export would silently omit authored artwork. Frames outside override ranges remain exportable. The CLI integration test covers a later-frame missing cel, an out-of-range successful export, a resolved but undrawable cel, and preservation of an existing destination after both refusals. This is not the solver-derived L0 key check or face rendering.

# ADR-0029 — A close-up cel resolves in the scene layer, by range and priority, and refuses instead of guessing

Date: 2026-11-19
Status: accepted, wiring half done — see D6
Closes: the resolution part of #29's face→render clause (Slice E1a-2a part 1).
Related: ADR-0017 (WP19 integration layer; the deferral this lands), ADR-0028 (the
record this reads), ADR-0027 (the atlas the resolved asset must already be in),
spec §41 / WP19, §18.4.

## Context

ADR-0017 closed WP19's persistence and command layers and listed what it left
open: "`anim_scene` face state/cel overrides, the `anim_sim` face solve and
cel-select stages and the `anim_render` face draw + WGSL shader remain deferred."
Slice E1a-1 (ADR-0028) made the authored record survivable. This ADR covers the
first step of actually using it — turning a record into "draw this asset on that
node for this frame" — and the constraints that decided where it could live.

The constraint is directional, not stylistic. `anim_character` depends on
`anim_commands` and `anim_sim`, so **`anim_commands` can never depend on
`anim_character`** (ADR-0017's opening), and spec §18.4 enumerates
`anim_export`'s dependencies as core/project/asset/scene/simulation/render/audio —
`anim_character` is not in that set. So the code that decides which close-up draws
**cannot call the solver**, even though the solver is what computes the cel key.

## Decisions

**D1 — resolution lives in `anim_scene`, in the spec's own two files.**
`crates/anim_scene/src/face_cel_override.rs` (range/priority) and
`crates/anim_scene/src/face_state.rs` (cel name → asset, published form). The spec
named both; `anim_scene` already depends on `anim_project` (authored data) and
`anim_assets` (manifest + kinds), so neither needs a new edge, and `anim_render`
already depends on `anim_scene` — which is how the next layer will read this one
without importing the solver.

**D2 — `CelRef` resolves through `display_name`, and a collision refuses.**
`CelRef(pub String)` is the spec's cel identity and `AssetId` is the engine's, so a
mapping has to exist somewhere. `AssetManifestEntry::display_name` is the only
authored string on the asset side, and the asset layer documents it as "Display
metadata only — NEVER used for storage paths", which forbids using it as a path but
says nothing about lookup — and the alternative to using it is not a better key, it
is no key. What makes this safe is that a name matching two assets is
`CelOverrideError::CelNameCollision { cel, ids }`, refusing and naming both, rather
than taking the lowest `AssetId`. The manifest is a `BTreeMap` keyed by `AssetId`, so
that list is ascending for free and the refusal is deterministic.

**D3 — selection is range + priority only, and a tie is reported, never broken.**
Highest `priority` wins; both range ends are inclusive (`covers`). If two records tie
at the top for the same frame the result is `Ambiguous { at, ids }` — **not** the
lower id. Priority is the only discriminator available without the solved `FaceKey`,
so a tie genuinely has no answer here, and silently choosing would draw one
artist's close-up and lose another's with no trace. Spec WP19 asks for exactly this
verb ("then reports").

**D4 — `FaceData.target_node: Option<NodeId>` is the missing link, and it is byte-neutral.**
Nothing connected a face to a drawable node: `FaceData` is project-level, an
override's `layer` names a face part (Brow/Mouth/…) and not a node, and
`anim_scene::components` — checked, because a component model would have been the
right home — declares no types at all. So the field is added rather than a parallel
model invented. `#[serde(default, skip_serializing_if = "Option::is_none")]`, same
rule and for the same reason as ADR-0028 D3: saved bytes are what the acceptance
digests hash, and `the_pinned_digest…` at
[crates/anim_headless/tests/determinism.rs:386](../crates/anim_headless/tests/determinism.rs)
still passes with document `56b867728e31809b…` unchanged. No schema bump.

**D5 — the published form carries the cull mask even though nothing can honour it yet.**
`PublishedCelOverride` includes `cull_mask`, `layer` and `blend`. There is no
consumer: the spec's own file for the thing a mask would cull,
`crates/anim_render/src/draw_bones.rs`, does not exist, and no deformed face part is
drawn anywhere in the product today. Dropping the mask at this layer would repeat
the exact defect ADR-0028 was written about, so it is published whole and the absence
of a consumer is written here instead.

**D6 — this ADR ships resolution WITHOUT production consumption, and the register is
the proof.** `export` does not call `publish_face_cel` yet. Measured rather than
claimed: the dead-surface scan moved **declared 2576 → 2584 and internal-only
1376 → 1384 with consumed-cross-crate unchanged at 1106** — all eight new items are
named only by `anim_scene`'s own tests. "Internal-only" is this repo's honest label
for shipped-but-not-wired, and the next increment is required to move that number up
or it has not happened. E1a-2b is the export calling it (and refusing an unresolvable
cel); E1a-2c is `face_draw.rs` drawing the resolved asset into the atlas path E0
built. Until 2b, no exported pixel and no refused export depends on any of this.

## Measured

Red first: `crates/anim_scene/tests/face_cel_select.rs` failed as
`error[E0432]: unresolved import anim_scene::face_cel_override` / `…face_state`.
Compile errors then caught two invented assumptions: `FramePos` has no `Display`
(so `Ambiguous`'s message uses `{:?}`), and thiserror treats a field named `source`
as an error source — the payload is `record` throughout. Green: **12 new tests**
(11 in `face_cel_select.rs`, 1 in-module), covering both range ends inclusive,
priority winner, the tie refusal naming both ids and excluding the lower-priority
record, the four publication refusals, and `Ok(None)` as the ordinary path for every
existing fixture. Gates: fmt clean, **clippy 47 == ceiling** (two findings of this
slice's own making — `kind.clone()` on a `Copy` type and `assert!(x == None)` — fixed
at the source, ceiling not raised), **workspace 1342 passed / 0 failed / 2 ignored**
across 110 suites (= 1330 from the certified E1a-1 row + 12). No golden, digest or
artifact movement: this is additive data resolution, and the suite that would notice
pixels is the one that does not call `extract_frame` at all.

## Update — 2026-11-20 (D6 discharged for the export path, by audit rather than by claim)

D6 required one thing of the next increment: **move consumed-cross-crate up from 1106 or
the wiring is not real.** It moved to **1116**, and the dead-surface header that recorded
2586 / 1115 was itself one item stale against the live scan (2587 / 1116 / 1377 / 94) —
the register's identity being `declared = cross + internal + orphans`, which an earlier
block in `tools/orphan_exports.txt` stated incorrectly and which is corrected there.

`export` now calls `publish_face_cel` per rendered frame and propagates the refusal
typed, and `anim_render::face_draw::apply_face_cel` puts the resolved asset on the frame.
Both halves were **planted before being believed**: swallowing the `?` into
`unwrap_or(None)` and reducing `apply_face_cel` to an early `Ok(())` made
`export_checks_face_cels_at_each_rendered_frame` and
`full_face_override_reaches_exported_pixels` fail at `export_pipeline.rs:70` and `:999`
respectively; both files were restored byte-for-byte and both tests pass.

Still true from D5 and D6: **`cull_mask` has no consumer.** What landed is persistence
(`FaceData.parts`) plus a refusal — a test asserts `partial face drawing is not
implemented` — so partial, cull-masked replacement is representable and blocked, not
drawn. One defect found by reading the diff and deliberately left unfixed inside the
audit: a CPU failure from `apply_face_cel` is mapped to
`ExportError::GpuRenderFailed`, misattributing it to the GPU.
