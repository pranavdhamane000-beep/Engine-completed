# ADR-0027 — Artwork reaches pixels: one padded atlas, one derived binding size, one golden set that did not move

Date: 2026-11-19
Status: accepted, and it is the substrate the remaining feature work sits on
Closes: the enabling gap behind task #14 and the first half of #29 (Slice E0).
Related: ADR-0010 (G5 goldens, instance layout), ADR-0022 items 18/19/20 (golden
honesty, generated alpha table), ADR-0023 §§6–9 (registers, oracle discipline),
ADR-0024/0025/0026 (the spine, the mixer, the readback tunables), spec §15.6–§15.8.

## Context

While planning Task 2 ("the draw integrations that make it an animation engine") the
render path was measured rather than assumed, and it turned out that **the renderer has
never sampled artwork.** Concretely, on `fa039fb`:

* the only `texture_2d` in the whole WGSL set were `post.wgsl` and `output.wgsl`, reading
  **render targets**;
* `scene.wgsl`, `ordered_2d.wgsl` and `transparent.wgsl` contained no sampler at all;
* `InstanceData` carried `current`, `previous`, `tint`, `flags` — no texture field,
  because there was nothing to point at;
* `anim_assets::image::decode_png_rgba8` had **zero callers outside `anim_assets`**
  (its only uses anywhere were three assertions in `anim_assets/tests/store.rs`);
* `node.asset` appeared in `draw_list::extract_frame` solely as a **visibility filter**
  (`if !node.visible || node.asset.is_none() { continue }`).

So every exported frame was a flat tint. The 1×1 white PNG the export fixture imports
proved that an asset could be *resolved*; nothing proved it could be *seen*. That is why
face cels, cel selection, Test B/C/E artwork content and "it draws your cartoon" are not
three integrations and a waiver — they are all downstream of one missing substrate.

## Decisions

### D1 — one padded atlas, one binding, declared for every scene pass

`anim_render::texture::pack_atlas` produces a single RGBA8 atlas plus a rectangle per
asset. The scene pipelines gained **group 2 = {texture, sampler}**, and it is declared for
`opaque`, `ordered_2d` and `transparent` together because all three share
`scene_layout`: a per-pass layout would make artwork a property of which pass a material
happens to land in, which is the kind of accident this project now refuses. `Renderer`
creates a 1×1 fully transparent atlas at init and binds it, so **"this project has no
artwork" is a data condition, not a second pipeline shape** — the fallback is written
through the queue like any other upload.

### D2 — the untextured path is bit-identical by construction, and that is what was tested

The fragment multiplies by the sample **only when `flags.w > 0.5`**, and an instance built
without an atlas hit keeps `flags.w = 0`. Where sampling does happen, the tint is
multiplied by the texel — and where it does not, the expression is never evaluated, so no
`* 1.0` reasoning is load-bearing. The consequence that mattered:
`golden 8/8`, `smoke 2/2`, `post_wiring 8`, `extract_pipeline_truth 4`,
`motion_edge_renorm 1` all passed **unchanged**, with zero digest or image movement. That
is the check on whether this slice was additive or whether it had silently rewritten the
compositor.

### D3 — `min_binding_size` is derived from the Rust struct, not written down

Adding `uv_rect` moved `InstanceData` from 160 to 176 bytes. The WGSL layout oracle
(`tests/wgsl_layout.rs`) caught the mirror divergence immediately and is why the shaders
and its own expectation tables were updated — and then `extract_pipeline_truth` failed
with a wgpu **validation error** that no CPU-side check could see:

> `Shader global ResourceBinding { group: 1, binding: 0 } is not available in the pipeline
> layout — Buffer structure size 176, added to one element of an unbound array, if it's
> the last field, ended up greater than the given min_binding_size, which is 160`

`bgl_instances` had a literal `160`. That oracle compares **struct member offsets**
between the Rust type and the shader mirror; neither of those mentions the binding
minimum, so a layout truth that was pinned in one place was still hand-copied in another.
Both storage-binding minimums now come from `size_of::<…>()` of the same Rust types the
generated WGSL is emitted from. Residual (named, not fixed): the oracle should assert
`min_binding_size == size_of::<InstanceData>()` directly, so the next field addition is
caught by a CPU test rather than by a GPU run at gate time.

### D4 — nearest sampling at an explicit level, with padding AND an inset

`textureSampleLevel(atlas, sampler, uv, 0.0)` with a `NonFiltering` sampler. The explicit
level keeps the result independent of the sampler's mipmap settings and of derivative
quads, which matters because the fallback is 1×1 and a `textureSample` there can behave
differently across backends than a level-exact fetch. Cells are separated by
`ATLAS_PADDING_TEXELS = 1` and each UV is inset by half a texel at every edge. The padding
without the inset (or the inset without the padding) is the classic atlas bleed, and
`padding_and_inset_keep_a_neighbour_out_of_a_sprite_edge` asserts both: the ring between
two sprites is transparent, both sprites keep their far-edge texels, and no inset
coordinate reaches into padding.

### D5 — atlas layout is a function of asset identity, not of caller order

Inputs are sorted by `AssetId` before packing, and the tests assert equality of the whole
atlas (bytes and rectangles) across two different input orders. The same rule already
governs `gpu_arena::pack_packets`. Without it, two runs of one project could upload the
same pixels to different texels, and no digest over the output would be reproducible —
the failure would arrive as "the goldens are flaky", which is how this project has
historically described a determinism bug.

### D6 — decoding stays in the asset layer; `anim_render` receives bytes

`execution.rs` enumerates the document's `Image` assets, resolves and decodes them through
the pinned decoder (`decode::dispatch`), and hands `anim_render::Rgba8Image` byte buffers
to the packer. `anim_render` still does not know what an asset store, a manifest or a
decoder is — the layering rule survived the feature. A manifest entry declared `Image`
that decodes as audio is refused by name rather than drawn with whichever
interpretation happened to be first.

`DrawItem` gained `asset: Option<AssetId>` (ADR-0010-style additive field, documented at
the struct). Particles and sim-derived bodies pass `None`: the simulation invents
geometry, it does not own artwork.

### D7 — the PNG test fixture is generated and validated against the decoder it feeds

There is no `.png` file anywhere in this repository, and a 1×1 sprite cannot distinguish
sampling from a flat tint. `anim_test_support::png` writes an 8-bit RGBA PNG with filter
byte 0 and a STORED deflate block — no compressor involved, so the bytes are exact — and
`round_trips_through_the_pinned_decoder` asserts `decode_png_rgba8` reads back the same
pixels, dimensions and `has_alpha`. That assertion exists because a broken fixture
otherwise shows up as a rendering bug: the failure gets diagnosed in the wrong layer, and
the fix then "repairs" code that was never wrong. It caught a real bug immediately (the
CRC polynomial literal was mistyped as 7 hex digits), in the CPU test, before any GPU run.

## Contract changes

| Change | Kind | Consumers updated here |
|---|---|---|
| `InstanceData.uv_rect` (160 → 176 bytes) | GPU layout | generated WGSL block, three shader mirrors, `tests/wgsl_layout.rs` expectation tables (both sites), every `InstanceData`/`DrawItem` literal |
| `DrawItem.asset: Option<AssetId>` | public struct field | `extract_frame`, `golden.rs`, `smoke.rs` (3 sites), `motion_edge_renorm.rs` |
| scene pipelines bind group 2 | pipeline layout | `passes/mod.rs`, `opaque.rs`, `ordered_2d.rs`, `transparent.rs`, `device.rs` |
| `min_binding_size` now derived | behaviour (was a literal) | instances + camera bindings |
| new public module `anim_render::texture` | new API | `anim_export::execution`, tests |
| `anim_test_support::png` | new test-support API | `export_pipeline.rs`, own round-trip test |

## Evidence

* **Goldens did not move**: `golden 8 passed / 0 failed`, `smoke 2`, `post_wiring 8`,
  `extract_pipeline_truth 4`, `motion_edge_renorm 1` on the RTX 3050 A after the change.
* **The artwork assertion has teeth.** With the sampling line removed (plant), the same
  test reports `CardCount { distinct: 3, red: 0, green: 0, blue: 0, pixels: 6144 }` and
  fails; with the code intact it reports all three saturated quadrants present. The
  negative control in the same test — the 1×1 white-PNG fixture, which draws through the
  same path with nothing to sample — is asserted to produce **none** of the card's
  colours, so the test cannot pass on a decoder or encoder accident.
* `AtlasError` is displayed per variant and names the asset or the bound it hit, because
  "atlas failed" tells nobody which artwork to change.
* The oracle's own controls still fire: `wgsl_layout` 11/11 (including
  `control_a_size_mismatch_is_caught`, `control_a_field_reorder_is_caught_at_the_same_size`,
  `control_the_parser_reports_offsets_from_the_source`, `line_endings_cannot_change_a_
  layout_verdict`) and `alpha_table` 9/9.

## Residuals

1. **Closed by deterministic paging (2026-11-28).** Every uploaded atlas page is registered
   with the §16 memory manager as a locked CPU-shadowed current-frame resource. Budget
   preflight applies when telemetry or a synthetic budget exists; without telemetry the
   page remains accounted and real allocation errors stay authoritative.
2. **Only `ordered_2d` samples.** `scene.wgsl` (opaque MRT) and `transparent.wgsl`
   (particles) declare the layout and receive the binding but ignore `flags.w`. Nothing
   authored reaches those passes with an asset today, so this is scope, not a gap — but it
   is the sentence to check before assuming "artwork works everywhere".
3. **One atlas set per renderer, rebuilt when set.** Multiple pages are supported, but
   there is still no cross-frame cache keyed by content hash and no eviction; export
   uploads once before its frame loop, which is correct for a single scene and unmeasured
   for many.
4. **Alpha semantics for textured items.** The straight-alpha decode now multiplies the
   *combined* colour by the *combined* alpha; that is coherent for straight-alpha artwork
   over a straight-alpha tint, and it is untested against premultiplied artwork. The
   artwork pipeline needs a decision about which alpha convention authored sprites use,
   and it should be an ADR line rather than an inference from a passing test.
5. **Face cels and VFX still not drawn.** This substrate is what they need; neither is
   wired yet. #14 (B/C/E acceptance content) is still blocked on art systems as well as
   on this.
6. **`min_binding_size` should be asserted in the CPU oracle** (D3) so the next layout
   addition cannot require a GPU run to discover.
