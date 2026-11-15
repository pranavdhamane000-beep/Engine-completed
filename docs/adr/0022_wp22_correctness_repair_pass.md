# ADR-022: WP22 Tier 2 Correctness Repair Pass — Engine Semantics

**Date**: 2026-11-16
**Status**: Accepted
**Supersedes**: — (amends claims in ADR-0009/0010/0016/0017/0018/0019/0020; completes ADR-0021's "Tier 2 awaits approval" handoff)
**Related**: ADR-0021 (Tier 1, WP21 tools), ADR-0010 (G5 goldens / pinned post profile), ADR-0018 (WP14 VFX/post chain), ADR-0019 (WP20 mechanics/root motion)

---

## Context

ADR-0021 repaired the WP21 *tools*. The same audit produced a second list —
items 9–27 of the numbered defect ledger — covering **engine semantics**
across WP04–WP20: sim tick math, pose/IK/camera/combat/action/render
correctness, evaluation laundering, library panics, dead files, and render
path claims. A green suite at 1098 tests proved reproducibility of several
behaviors that were simply wrong: mixed units inside one document, easing
vocabularies that disagreed across pipelines, "features" (motion blur,
alpha-test, post requests) that no production frame ever fed, and panics
inside library code.

Discipline, identical to ADR-0021 and required by the defect doc:

* every repair ships **failing-test-first** — runtime-red with measured
  numbers where the behavior is observable at HEAD, compile-red (E0599/
  E0601/E0061 — new API required) where the defect is an ABSENCE, each
  red form labeled as such in its commit message;
* **no assertion was adjusted to accommodate a defect**; when a fix moved
  expected values, the new numbers were re-derived independently;
* anything left broken is recorded here as **named debt with a reason**;
* every claim in every commit message was re-verified by the full suite
  on the RTX 3050 (Vulkan), not asserted.

The user decided the five judgment forks through option dialogs (all
"Recommended" choices): typed-Unsupported for unwireable camera math;
implement real combat behavior where real data exists; exact-rational
root motion with a version bump; positional per-phase profile binding;
canonical-3 easing vocabulary with a mapping table; delete-then-guard
for the orphan crate directory.

## Repairs (26 commits, baseline 9feaac8 = Tier 1 close)

| Commit | Item(s) | What changed | Red form |
|---|---|---|---|
| 85fea7b | 9 | Event tick formula `ceil(t·rate)` (was dividing) | runtime |
| 953ee75 | 10 | Pose TRS rebuilt as explicit row-major math; rotation extraction returns the angle the geometry carries (glam Mat3 layout bug root-caused) | runtime |
| 3793152 | 11 | Five `todo!()` library exports → typed `Err(Unsupported)` + release-gate scan | compile |
| 40b9999 | T2.a | anim_actions honesty: fallible bake digests, provenance recorded, dead correction params wired or refused | mixed |
| 4588885 | 12–14 (b1) | Two-bone IK solves in the pose's own frame (parent-blind world-angle writes fixed); zero-length bone PANIC (f64 clamp min>max — stronger than reported, disclosed) fixed | runtime (error 1.4628 caught a first-draft formula miss) |
| 0984b30 | (b2) | FABRIK re-pins root, aims the segment LEAVING each bone, honest iteration reporting | runtime |
| e771a55 | (b3) | CCD rotates the ROOT chain joint; DLS per-component convergence + honest conflict pairs | runtime |
| bb25cf2 | (b4) | Finger solve becomes valid IK: three-link geometry, discarded y fixed | runtime |
| f3d460f | 15 (b5) | normalize_angle half-open range delivered; is_ok-only IK test grew a numeric bound | runtime |
| baaf497 | 16 (d1) | Projection degrees→radians, Cycle wrap `rem_euclid`, pan hold/tie/easing, framing tolerance, motion purity | mixed |
| 3a6446b | (d2) | Movement layers pure functions of canonical time (base-state capture); dolly became an honestly-documented STATIC bounds-checked dolly rather than a self-compounding fake | runtime (drift 14.573299 measured) |
| 5eaddbb | (d3) | Trauma reads authored intensity_scale, CameraCut reads segment.cut_at_start (was `seed % 97` on the UUID), collision/occlusion refuse typed | runtime |
| 7f336cc | (d4) | Shake = real Philox octave ladder + decay (was `% 1000` hash); explicit SECONDS/params plumbed (60 Hz assumes, 16/9+π/4 hardcodes); FOV domain OPEN (1,140) enforced — a 140 boundary param is REJECTED, not silently framed | mixed (grid test: 0/192 samples off-grid at baseline) |
| 9181551 | 17 (e) | Combat facades → real behavior or typed Unsupported: frame events from domain-hashed contact data, DFS cycle members, reaction kinds, root alignment A−D, capsule depth; public signature changes disclosed (ids alone could not carry the honest implementations) | runtime |
| 20ebeef | 21 (f1) | Out-of-range opacity and duplicate key times are REJECTED at evaluation (clamps and the fabricated u=0 laundered both) | compile (new variant) |
| daf75c4 | 22 (f2) | draw_order sorts numeric z (was `to_bits` — negatives ordered reversed); ONE particle-band constant, `ZOutOfRange` refusal | both |
| 719bd57 | 23 (f3) | Library panics → typed refusals (counter unwraps, world-origin fabrication, `unreachable!` on caller-chosen formats, expect/debug_assert); three hardening sites disclosed as no-repro defense-in-depth | runtime (catch_unwind measured the panic) |
| da81d68 | 24a (f4) | Ribbon vertices fabricated α=0 quads dropped (zip semantics); stylized tie-sort queue-order dependence fixed with (key, discriminant) | runtime (6 vs 2 vertices; order-flip mismatch) |
| 0ac49be | 11/21–24 (f5) | Root motion v2: frames→exact rational seconds at the stamp (v1 mixed units by 24×), positional profile binding with per-slot leg validation, typed refusals, honest 1-D; `ROOT_MOTION_ALGORITHM_VERSION` 1→2 so v1 documents are detectable+rebakeable | both |
| 5f3eb9b | 25 | Orphan `crates/anim_anim_core` (tracked in git, in NO workspace member, invisible to every gate) + `types.rs.bak` deleted; release-gate section 3c refuses orphan AND memberless crate dirs | negative controls: planted orphan + planted unlisted member both caught |
| b2f99b5 | 18 (c) | Easing: canonical 3 + mapping — camera `EaseInOut` IS canonical `Smooth` (was a piecewise quadratic: 0.125 vs 0.15625 at u=1/4, measured cross-pipeline); ONE `apply_easing` replaces six duplicated formula sites; mapping table documented and pinned; `ARC_PAN_VERSION`/`CRANE_VERSION` 1→2 | runtime cross-pipeline (camera 0.125 vs scene 0.15625) |
| 112dcee | 26 | LOW hygiene carry-over, ledger-corrected (see Corrections): Default-before-struct site found + moved; `safe_atan2`/`apply_limits` deleted (zero references anywhere incl. tests); `review_status` KEPT (defect text's "unused" claim false — the reapply/merge test suite exercises it) | n/a (hygiene) |
| 94baefe | 20 (g) | Alpha-kind table: Rust GENERATES the WGSL const block (`wgsl_consts`, prepended at module creation), scene.wgsl's wrong decode band [2.5,3.5) (ADDITIVE decoded straight) replaced by name-referenced `ALPHA_KIND_STRAIGHT` bounds; 4 cross-checks incl. CPU naga parse of header+source | runtime (band-center parse measured the HEAD band) |
| 9d04348 | 19 (g) | Post chain + quality now have a RENDER-TIME reader: `resolve_render_post_settings` runs chain validation on the render path (double-Transfer refuses typed before submission — GPU-proven), authored numeric parameters are refused `Unsupported` instead of silently dropped, §15.8 Export-no-downgrade is enforceable, and the scattered §15.7 numeric literals became one pinned `graph::PINNED_POST_PROFILE` (clears the T2.f4 named debt) | compile + lossy-mapper semantics recorded |
| 537254c | 18 (g) | Motion blur + alpha-test PROVEN pipeline-dead for production content via extract_frame-driven GPU golden: velocity target 0/3072 texels written for real frames, items still carry honest `velocity_valid=true` — pinned where a future wiring must flip it deliberately | verification item (negative control = the hand-crafted-MRT golden writes nonzero on the same readback) |
| 837c4d2 | 24b (g) | Motion-blur edge renorm: out-of-frame taps DROPPED with `floor()` bounds testing (truncation would fabricate a 0 tap for −0.4), weights renormalized; HEAD clamp smeared border color inward — pixel-measured 0.5000 (clamp) vs 0.6667 (renorm) on GPU | runtime, GPU |
| docs | — | This ADR + STATUS/HANDOVER close | — |

## The golden ledger

**Zero goldens moved in this pass.** Not "no golden was affected" as an
assumption — every commit re-ran the full workspace on the RTX 3050
(Vulkan, wp00_gpu pre-gate recorded before the final gate) and every G3
re-exec, G4 determinism, and G5 readback digest stayed byte-identical.
Three deliberate semantic changes were *candidates* for pixel movement
and were checked, not assumed:

1. **Easing EaseInOut (b2f99b5)** — no shipped fixture authors EaseInOut
   camera tracks or movement layers with nonzero amplitude; digests
   verified unmoved.
2. **Root motion v2 (0ac49be)** — no shipped fixture bakes root motion
   with a nonzero profile speed; bake_determinism digests verified
   unmoved; documents that DO author speed are now DETECTABLE via
   `BakeRecord.root_motion_version < 2` and should be rebaked.
3. **Motion-blur edge renorm (837c4d2)** — T2.f4 predicted this one WOULD
   move G5 goldens. It did not (see Corrections #3); verified by running
   the suite, which is exactly the reverification that was promised.

## Ledger corrections (claims this pass made earlier that evidence overturned)

Recorded because the pass's own doctrine is that a claim is worth only
what re-verification supports:

1. **T2.b5 (f3d460f) said "Default-before-struct unreproducible."**
   WRONG — the scan covered only anim_character. The site existed at
   `impl Default for CorrectionMask` before its struct in
   anim_actions/src/types.rs (~line 372). Found, moved after the struct,
   and disclosed in 112dcee.
2. **T2.b3 (e771a55) said the HEAD DLS "emitted 15 fabricated {0.0,0.0}
   pairs."** The RED run never reached a pair COUNT — it failed at the
   first pair assertion, where the first emitted pair was `{0.0, 0.0}`.
   The honest statement: the first pair was fabricated; the count claim
   was extrapolated and should not have been written.
3. **T2.f4 (da81d68) said the motion-blur edge fix "MOVES G5 GOLDENS."**
   Conservative prediction, FALSE against evidence: no shipped golden
   asserts post-motion pixels of a valid-velocity item (the velocity
   golden reads the velocity TARGET; pixel goldens run invalid-velocity
   identity paths). Zero digests moved; corrected in 837c4d2.
4. **Item 26 (defect text) called `merge::review_status` "re-exported,
   unused."** Production-unused, yes — but
   crates/anim_actions/tests/reapply_merge.rs exercises it as the
   bake-merge review API. Deleting it would delete coverage, so it was
   kept and the claim corrected rather than acted on blindly (112dcee).

## Named debt (left broken ON PURPOSE, with reasons)

1. **Motion blur is not a feature** (item 18, 537254c): production
   extraction writes zero velocity; the 4-tap pass identity-copies.
   Fixing this means writing velocity from the blended passes —
   an engine-semantics change (extra MRT attachments or a prepass),
   not a repair. The shader itself is now edge-honest (837c4d2) so the
   future wiring inherits correct math; `tests/extract_pipeline_truth.rs`
   fails loudly the day behavior changes, forcing a deliberate update.
2. **Alpha-test discard is unreachable from extracted content** (same
   proof; same reason — no production item routes to the MRT pass).
3. **Authored numeric post parameters are REFUSED, not consumed**
   (item 19, 9d04348): `PostEffectRequest.parameters` cannot flow into a
   booleans-only `PostSettings` with a §15.7-pinned numeric profile.
   The refusal is typed (`RenderError::Unsupported`) — per-request
   numeric authorship is a future versioned feature (it would re-pin the
   goldens through the ADR-0010 ritual).
4. **Preview == Export pixels in v1** (item 19): the Export no-downgrade
   guard is enforceable now; an actual preview downgrade is a deliberate
   feature landing at that branch point, never an unwiring accident.
5. **Post requests are transported by the CALLER** (`set_post_requests`):
   SceneSnapshot/RenderFrame do not carry them (adding a snapshot field
   would touch G3 digests for no pixel benefit today). The headless
   demo path and app are not yet render_scene consumers.
6. **`ARC_PAN_VERSION`/`CRANE_VERSION` bumped to 2 but written into NO
   baked record** (T2.c): unlike `ROOT_MOTION_ALGORITHM_VERSION`,
   pre-v2 authored EaseInOut movement is not auto-detectable from
   documents. Consumers belong to the same data path as item 19's
   reader; recorded so detection work has an address.
7. **Dolly layer is a static, bounds-checked dolly** (T2.d2): the engine
   never had an instance distance driver in its config, so the honest
   implementation refuses self-compounding motion. Authorable dolly
   distance is a feature decision above this pass.
8. **Trail dt floor 1.0/60.0** (T2.f4): at canonical 24 fps the floor
   masks zero spans only; full authorship needs the project frame rate
   plumbed into trail generation.
9. **`shake_offset` legacy signature kept** (T2.d4): routed through the
   new machinery but retained for existing callers; the live API is
   `ShakeSpec::offset_at`.
10. **FOV domain is OPEN (1,140)** (T2.d4): a 140° param is refused
    rather than silently framed — intentional strictness, revisit with
    real wide-angle demand.
11. **Three T2.f3 panic sites are no-repro hardening** (dangling camera
    min(), expect→typed, debug_assert→runtime): unreachable through
    public paths at HEAD, recorded as defense-in-depth, NOT claimed as
    behavior fixes.
12. **`settings_from_requests` remains a lossy kind→bool mapper** by
    design (item 19): it CANNOT report dropped parameters (returns a
    plain PostSettings); the boundary that consumes it on the render
    path is `resolve_render_post_settings`, and a test records the
    lossy semantics so a future refactor sees why direct use is banned.

## Decisions

**D1 — Tier 2 ran as 26 single-or-tightly-related commits, each with its
failing-test-first evidence in the message** (defect doc deliverable
rule); user dialogs decided five forks rather than letting the repairer
choose silently: typed refusals, real combat implementations, exact
rational root motion v2, positional profile binding, canonical-3
easing + mapping, delete + guard for the orphan dir.

**D2 — "Wire or document" resolves per evidence**: where real data
existed the facade was replaced with real behavior (combat events,
timing-link cycles, shake octaves, alpha table, post-chain validation);
where consuming data would fabricate semantics the path refuses typed
(collision/occlusion, weapon state machine, numeric post parameters);
where a CLAIM was unprovable the claim was proven with a pipeline-driven
test and the residual recorded as debt (motion blur).

**D3 — Version fields are the rebake-detection mechanism**: v1 output is
detectable via `ROOT_MOTION_ALGORITHM_VERSION=2` recorded in
BakeRecord (root motion), `EASING_ALGORITHM_VERSION` stays 1 (canonical
math unchanged), camera curve versions bumped without record
consumption (debt #6 — honest about the half-measure).

**D4 — Zero golden movement is a verified fact, not a default**: the
three candidate changes each ran the device suite; the one place a
prior prediction ("moves G5 goldens") proved false, the ledger was
corrected rather than the prediction quietly dropped.

**D5 — Single sources replaced restatements**: one `apply_easing`
(six sites), one alpha table generated into WGSL (four sites), one
`PINNED_POST_PROFILE` (eight literals), one `LAYER_QUANTUM/MAX_SCENE_Z`
derivation, one `CAMERA_PROPERTY_NAMES`-style pattern extended. The
tests pin the constants so drift fails a suite, not a user.

## Gate (final, this close)

`cargo run --bin wp00_gpu` → RTX 3050 A (Vulkan, NVIDIA 617.14),
DiscreteGpu selected_rank=0, rgba16f_attachment=true,
compute_readback_verified=true.
`cargo fmt --all -- --check` = 0 · `cargo clippy --workspace
--all-targets` = 0 errors · `cargo test --workspace` = **1206 passed,
0 failed** (1109 at Tier 1 close → +97 across Tier 2), G5 goldens 8/8
live, GPU smoke green.

Tier 3 (blind-spot closures: negative-control disciplines per area,
pipeline-driven goldens replacing hand-crafted where they hide gaps,
reachability check for unlinked crates, single-source-of-truth checks)
and ADR-0023 remain gated on user approval, per the original plan.
