# ADR-0031 — The face-deform draw packet: solver-side numbers, render-side discipline

**Date**: 2026-11-21
**Status**: accepted
**Related**: ADR-0030 (the oracle seam this widens), ADR-0029/0028 (cel records),
spec §41 lines 2461/2395, §15 (draw_bones), §47 (render consumes, never solves).

## Context

Spec §41 line 2461: *"Close-up cel overrides publish cull masks so the renderer
knows exactly which deformed face parts to omit. Export reproduces those masks."*
Before this slice the mask omitted ORDINARY authored quads — nothing rendered was
actually deformed (`draw_bones.rs` and `shaders/face.wgsl` absent, ADR-0030 R4),
and the spec's non-strict clause "falls back to deform only" (line 2361) had no
product meaning. #29-a had already put the SOLVER in the production loop behind
the oracle, but its output was squeezed into a two-bool verdict.

## Decisions

**D1 — the packet rides the existing oracle, default mode included.**
`FaceOracle::solve_at` now returns `FaceSolveOutput { verdict, deform }`, and
`anim_headless` builds the oracle for ANY face-bearing document, `--strict` or
not: the solver is production, not a strict-mode appendix. What stays invariant
from #29-a is the claim its tests actually pinned — face-LESS documents are
byte-identical with or without the flag (the empty-face byte-identity test is
that guarantee restated, and it still covers every certified fixture). A
face-bearing document WITHOUT a rig now fails DEFAULT export too: spec §41
aborts a face evaluation with a missing rig, and evaluation now happens on
every frame; the three pre-R4 face tests were given a jaw-channel rig for
exactly that reason (zero weights → identity packet → their pixel expectations
stand unchanged, 19/19 green proved it before this was committed).

**D2 — the zone→offset table is authored art data, and it is versioned, pinned,
and located beside the solver.** The spec names the rule but no numbers, and
licenses the placeholder itself: "stylized projection modes use authored
simplifications" (§41). `face::deform::zone_deform_vector` is the whole art
contract for v1 — thirteen zones, one (dx, dy, scale-delta) each per unit of
summed zone weight — unit-pinned by exact values like the post-pass p-values.
The magnitudes were chosen by MEASUREMENT, not taste: v1.0 drafted jaw at -0.25
world units, the pixel test measured a centroid shift of exactly 1.0 px
(4.8 px/unit), which is too thin to certify, and it also caught my sign guess
for the row direction backwards — the table is now -0.5 (≈2.4 px) and the test
asserts the direction it MEASURED, comment included. `FacePartBinding` gained
the `zone` that makes "which channels move this part" answerable at all
(`serde(default)` + parts' existing empty-skip: saved bytes and every pinned
digest of face-less documents are unmoved — ADR-0029 D4's discipline, reused).

**D3 — render applies; it does not decide.** Spec §47: render consumes packets
and is prohibited from solving faces, so the plan (weights → zone sums → table →
per-node `PartDeform`) is computed in `anim_character`, crosses as plain data
(`anim_scene::face_deform`, the same directional trick ADR-0029 D1 used for
publication), and `anim_render/src/draw_bones.rs` — the spec's own file name —
does only draw-list discipline: skip absent, REFUSE duplicated (`two items for
one bound node cannot be resolved by order`), skip identity, and the empty/
identity packet is asserted a byte-identical no-op, which is the property that
keeps every existing golden valid while the call rides the production loop.
Both sides of the transform pair receive the deform: moving only `current`
would inject a frame's worth of fake velocity; moving both means velocity
carries node motion but not deform motion — a named simplification, invisible
to today's pixels because extracted items never reach the velocity pass
(pinned by `production_extraction_never_feeds_the_mrt_or_alpha_test_paths`).

**D4 — the proof is a centroid, not a total.** `solved_jaw_weight_moves_the_
bound_part_in_pixels` compares phase A (weight 0) and phase B (authored key,
weight 1) on the cyan part's mean row: the count persists (perimeter bleed
budget) while the centroid moves about -2.4 rows. A colour total alone cannot
tell "moved" from "shrank, dimmed, or got culled" — the pair can. Plant: the
draw_bones call disabled in the loop made exactly that assertion red with
`+0.00 rows`; restored, green; the earlier gate-plant lesson (a check that
cannot fail) is why nothing here shipped on first-green.

## Residuals, named

- `shaders/face.wgsl` REMAINS absent. With cel substitution, culling and CPU
  deform all riding existing textured-quad passes, there is no GPU behaviour
  today that a face shader would own; adding one to name-check the spec list
  would be the decorative-file pattern ADR-0022 exists to refuse. Its real
  purpose is the cross-fade blend (`face_draw` still refuses non-Replace
  blends) — the shader lands with that slice, or with per-part masks, not before.
- BODY skinning: `draw_bones.rs` is spec-named by WP12 for bone-driven drawing;
  this slice implements its FACE subset. Skeleton-driven body deformation
  (`Bone { deform: bool }`, WP12 `character_step`) remains absent — the file's
  existence must not be read as that claim, hence this sentence.
- ADR-0030 R1-R3 all survive unchanged (LOD inputs placeholder, blink epoch
  uncheckpointed, `applies_cels` still a registered orphan).
- The deform table's numbers are placeholders until an artist replaces them;
  bump `FACE_DEFORM_PACKET_VERSION` (and the pinned unit test) when they change,
  because digest-bearing exports of face-bearing scenes will one day depend
  on which v1 meant.
