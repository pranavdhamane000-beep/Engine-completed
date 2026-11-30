# Character Asset Specification

- **Revision:** 2.13
- **Date:** 2026-11-29
- **Engine baseline:** `964068a`
- **Scope:** Character-pack authoring, validation and export for `animation_engine`. Engine features marked **Missing** or **Partial** in §9 are requirements, not current capabilities.

The key words **MUST**, **MUST NOT**, **SHOULD** and **MAY** are normative.

---

## 1. Directory and Asset-Pack Structure

Each character is a self-contained pack. A pack-level manifest catalogs the rigs; every rig owns its own canvas, hierarchy, pivots, swaps and key cels because different views may use different dimensions and part breakdowns.

```text
character_name/
├── pack.json                       # Character id, default rig, rig catalog, mirror policy
├── reference/
│   ├── turnaround_sheet.png        # Front / 3-4 / side / rear proportions and colors
│   ├── expression_sheet.png        # Neutral, blink, glare and dialogue expressions
│   └── pivot_guide.png             # Every joint dot and bone chain for each rig
│
├── rigs/
│   ├── side_combat/                # PRIMARY fighting, running, jumping and kicking rig
│   │   ├── master_spec.json        # Rig canvas, root, ground, hierarchy, z-stack, limits
│   │   ├── parts/                  # Base articulated RGBA PNGs
│   │   ├── cloth_hair/             # Cloak, vest flaps, ponytail and headband tails
│   │   ├── swaps/
│   │   │   ├── hands_near/         # relaxed, fist, open_palm, weapon_grip, sign_a, sign_b
│   │   │   ├── hands_far/
│   │   │   ├── feet_near/          # flat, heel_contact, toe_off, air_pointed
│   │   │   ├── feet_far/
│   │   │   ├── eyes/               # neutral, blink_half, closed, glare, sharingan
│   │   │   └── mouths/             # neutral, clenched, talk_a, talk_e, talk_o
│   │   ├── key_cels/               # Extreme foreshortened limb or whole-pose replacements
│   │   └── trim_table.json         # Alpha bounds and master-canvas registration
│   │
│   ├── front_walk/                 # Walking toward or away from camera
│   ├── rear_3q/                    # 3/4 rear running and over-shoulder shots
│   └── closeup_bust/               # Native high-resolution head, neck, shoulders and collar
│
└── exports/                        # Generated project documents and manifests; never hand-edited
```

### 1.1 `pack.json`

| Field | Rule |
|---|---|
| `schema_version` | Integer; currently `2`. Unknown fields are rejected. |
| `character_id` | Stable string or UUID; never a display name. |
| `default_rig` | Must name an entry in `rigs`. |
| `rigs` | Unique `rig_id`, relative path, view name and facing direction. |
| `mirror_policy` | `mirror_ok`, `require_left_variant`, or `require_right_variant`. |
| `alpha_mode` | MUST be `straight`; the validator rejects premultiplied declarations. |
| `reference` | `turnaround` and `expression` paths relative to the pack root. |

### 1.2 Per-rig `master_spec.json`

| Field | Rule |
|---|---|
| `schema_version` | Integer; currently `2`. |
| `rig_id` | Must agree with `pack.json`. |
| `canvas` | `[width, height]` in master pixels; shared by every part in this rig. |
| `root_origin_px` | Canvas anchor used for whole-character travel. |
| `ground_y_px` | Sole baseline in the neutral pose; not necessarily `root_origin_px[1]`. |
| `rotation_sign` | `+1` or `-1`; converts artist-handed rotation into scene rotation. |
| `reference_viewport` | `[width, height]` used by the framing gate; must match the trim table. |
| `reference_clip_scale` | Positive whole-character scale for the reference shot. |
| `reference_ground_offset_px` | Signed screen-pixel distance from viewport center to the ground line. |
| `reference_jump_lift_screen_px` | Non-negative apex lift used by the 5% clearance gate. |
| `parts` | Unique part name, required `parent` (`character_root` for top-level art), `pivot_px`, explicit `length_px`, ascending `z`, optional swap group, `neutral`, `articulated`, and `persistent`. |
| `joint_limits` | `min_deg`/`max_deg` per part, within `[-180, 180]`, used by the bend QA sweep. |
| `key_cels` | `target`, `asset`, `start_frame` and `end_frame`; half-open `[start, end)` ranges. |

The pack manifest and rig manifests are authoring-side contracts. The pure importer consumes their shared Rust DTOs and returns a validated `ProjectDocument` plus content-addressed asset objects. `import_character_pack` imports one selected rig; `import_character_pack_rigs` imports the complete catalog onto one shared actor, with the manifest default in `SceneData.characters` and the remaining bindings in `SceneData.character_variants`. Both paths import the neutral member of each swap group and dimension-compatible key cels. They do not persist raw pack metadata, map face swaps, invent IK/contact spans, or write files.

---

## 2. Canvas, Resolution and Alpha Standards

* **One canvas per rig:** Every master in a rig MUST use that rig's virtual canvas. `closeup_bust` MAY use a different native size, such as `1024 × 1024`, without changing the side-combat canvas.
* **Alpha trimming:** Keep untrimmed masters for editing, then alpha-trim into `trim_table.json` before atlas packing. Each deterministic atlas page is limited to `4096 × 4096`; projects larger than one page are packed and rendered across multiple pages.
* **Ground and root:** Place the neutral soles on `ground_y_px`. Store `root_origin_px` separately and derive the root-to-ground offset during import; never assume the two are identical.
* **Format:** `8-bit RGBA PNG`, sRGB color, **straight alpha only**. Premultiplied PNGs are rejected until the importer can unpremultiply them losslessly enough for the renderer contract.
* **Alpha hygiene:** No white/gray matte fringe, color contamination under zero-alpha pixels, baked ground shadows or ground lines. Contact shadow is a separate `contact_shadow` node.
* **Line weight:** Keep a consistent master-pixel outline, typically `3–4 px` at `1024 × 1536`. Record intentional exceptions for close-ups or weapons.
* **Filtering:** The current atlas sampler is nearest-neighbour. Author close-ups at their intended native scale or accept visible pixel stepping; do not assume higher resolution alone smooths zoomed edges.

---

## 3. Neutral Rest Pose Rules

Do not author a stiff front-facing hands-at-sides pose for `side_combat`.

1. **Separated limbs:** Arms angle outward about `25°–35°` with elbows softly bent about `10°–15°`. Legs use a `15°–20°` V-stance with knees bent about `5°–10°`. Limbs MUST NOT cross or touch each other, except for the intentional joint-cap overlap required by §5.
2. **Combat view:** Torso and head use a readable 3/4-to-side profile facing `+X`. Mirroring with `scale_x = -1` is allowed only when `mirror_policy` permits it. Scars, eye covers, asymmetric equipment and handed accessories require an explicit opposite-facing variant.
3. **Hands and feet:** Author a neutral relaxed hand and flat foot. Fists, weapon grips, signs, heel contacts, toe-offs and pointed-air feet are aligned swap cels, not finger or foot deformation.
4. **Weight and silhouette:** The rest pose must read at 25% preview scale. Avoid equal-width arms and legs merged into one silhouette; leave negative space between torso, limbs and cloth.

---

## 4. Part Breakdown and Z-Order Stack

Split each rig into rigid core parts plus layered cloth, hair and face parts. Render order is bottom-to-top with ascending `z`.

| Order | Part name | Parent joint | Drawing rule |
|---:|---|---|---|
| 0 | `contact_shadow` | `character_root` | Separate soft contact shadow; never baked into body art. |
| 1 | `outer_cloak_far` / `jacket_tail_far` | `upper_torso` | Far cloak behind far arm and legs. |
| 2 | `hand_far` | `forearm_far` | Swappable hand cel. |
| 3 | `forearm_far` | `upper_arm_far` | Rounded elbow cap. |
| 4 | `upper_arm_far` | `upper_torso` | Rounded shoulder cap behind torso. |
| 5 | `foot_far` | `shin_far` | Swappable foot cel. |
| 6 | `shin_far` | `thigh_far` | Rounded knee cap and bandages. |
| 7 | `thigh_far` | `pelvis` | Rounded hip cap under pelvis. |
| 8 | `pelvis` | `upper_torso` | Complete hips, waistband and crotch behind thighs. |
| 9 | `upper_torso` | `character_root` | Chest, vest and ribs; no shoulders, sleeves or lower pants. |
| 10 | `head_base` | `head_neck` | Neck, skull, jaw, ears and headband; no swappable eyes or mouth. |
| 11 | `hair_back` / `ponytail` | `head_neck` | Separate follow-through layer. |
| 12 | `eyes` / `brows` / `mouth` | `head_base` | Aligned face swaps. |
| 13 | `collar` / `vest_flap_front` | `upper_torso` | In front of the neck base so the head tucks into the collar. |
| 14 | `foot_near` | `shin_near` | Swappable foot cel. |
| 15 | `shin_near` | `thigh_near` | Rounded knee cap and bandages. |
| 16 | `thigh_near` | `pelvis` | Rounded hip cap, pouch and straps. |
| 17 | `outer_cloak_near` | `upper_torso` | Front cloak over pelvis and near thigh. |
| 18 | `hand_near` | `forearm_near` | Swappable hand cel. |
| 19 | `forearm_near` | `upper_arm_near` | Rounded elbow cap and sleeve cuff. |
| 20 | `upper_arm_near` | `upper_torso` | Rounded shoulder cap and sleeve. |

If a costume requires the near cloak between the legs and torso, author a separate named z-preset in `master_spec.json`. Do not leave its order optional at import time.

---

## 5. Joint Overlap and Ball-and-Socket Painting

For every neck, shoulder, elbow, wrist, hip, knee and ankle joint:

1. **Pivot:** Place `pivot_px` at the anatomical rotation center.
2. **Overlap:** Extend both parent and child past the pivot by at least `0.5 × limb_thickness` in a rounded dome centered on the pivot. For unequal limb widths, use the narrower width for the minimum cap radius.
3. **Bend range:** Artwork must remain filled through the authored joint limits, up to `135°` where the joint permits it. The QA sweep in §8 tests those limits, not an arbitrary ±120° range.
4. **Outline:** Keep the dark outline on the outer arc. Taper or tuck the inner-crease outline under the parent so a straight limb does not show a dark seam.
5. **Underpaint:** Paint the chest, pelvis, neck and other areas behind a limb completely. Never leave holes to be filled by the moving arm or leg.

**Measured joint gate:** Composite parent and child at their authored `z`, sample every `5°` and both limits, and require zero transparent pixels inside the inner 80% of the pivot disk. No transparent hole larger than one pixel or unintended silhouette notch deeper than one pixel is allowed. The validator refuses a joint that exceeds 16,384 disk samples or 2,000,000 total sweep checks instead of silently weakening the test.

---

## 6. Pivot, Offset and Export Data Contract

### 6.1 Coordinate system

Authoring coordinates use a top-left origin, `+X` right and `+Y` down. Pivots, trim rectangles and contact points are master-canvas pixels. Runtime translations, socket offsets and contact pins are world units.

For reference viewport height `H`, view height `VIEW_HEIGHT_WORLD`, shot scale `CLIP_SCALE` and quad extent `2.0`:

```text
UNITS_PER_PIXEL = VIEW_HEIGHT_WORLD / H

joint_translation = (child_pivot - parent_pivot)
                     * UNITS_PER_PIXEL * CLIP_SCALE

trim_center = [trim_x + trim_w / 2, trim_y + trim_h / 2]
art_translation = (trim_center - pivot)
                   * UNITS_PER_PIXEL * CLIP_SCALE

art_scale = [trim_w, trim_h] * UNITS_PER_PIXEL * CLIP_SCALE / 2.0

contact_local = (contact_px - pivot_px)
                * UNITS_PER_PIXEL * CLIP_SCALE
```

Apply `rotation_sign` when converting authored joint rotation. A negative `scale_x` mirrors art and its registration together.

### 6.2 Required part data

Every `trim_table.json` MUST declare `schema_version`, `rig_id`, `canvas`, `viewport`, `view_height_world`, `units_per_pixel` and `parts`. Paths are relative to the pack root and may not contain parent-directory escapes.

Every row MUST contain:

* `part`: unique within the rig.
* `source`: untrimmed master path.
* `asset`: trimmed sRGB RGBA8 export path.
* `canvas`: master dimensions.
* `trim`: `[x, y, width, height]` alpha bounds.
* `pivot`: master-canvas rotation center.
* `opaque_pixels`: count of pixels with nonzero alpha.
* `offset_px`: `trim_center - pivot`; verified, not trusted blindly.
* `scale_units`: pixel-to-world size before shot scale and quad-extent correction.

Every `master_spec.json` part MUST also contain `parent`, `length_px`, `z`, optional `swap_group`, `neutral`, `articulated`, and `persistent`. Articulated parts require positive `length_px`; decorative parts may use zero. `neutral` selects the base artwork used by the framing gate; `persistent` parts such as contact shadows remain visible through whole-character key cels.

### 6.3 Engine mapping

| Authoring data | Engine destination |
|---|---|
| Character and rig ids | `CharacterBinding.rig_id`, owner/root nodes and rig catalog |
| Parent, pivot and joint limits | Scene hierarchy, `CharacterBone`, IK chains |
| Trim, offset and scale | Artwork `NodeData` transform tracks |
| Image asset | Asset manifest and `NodeData.asset` |
| `z` | Painter layer order only |
| Optional `physical_depth` | Inherited perspective depth; independent of `z` |
| Heel/toe contact pixels | `SocketSpec.local` and `ContactSpan.pin` in world units |
| Close-up face overrides | Existing `FaceData` cel library and overrides |
| Simple eyes/brows/mouth art swaps | General `SceneData.cel_tables` on the face-part art node |
| Body swaps | `SceneData.cel_tables` with one selected asset and local transform delta |
| Timed key cels | Mutually exclusive visible sibling nodes with half-open ranges |
| Morph/FFD channels | `SceneData.skin_deformations`, resolved before weighted skinning |

**Depth contract:** `z` controls painter order only. An optional finite Float `physical_depth` controls perspective depth and is inherited from the nearest ancestor that authors it; nodes without the property keep `None` in the snapshot and retain legacy depth behavior. Toward/away locomotion MUST animate `physical_depth`, not `z`, so limb layering remains stable.

### 6.4 Import validation

The importer MUST reject unknown schema fields, duplicate names, missing parents, non-finite values, zero/negative trim dimensions, pivots outside the master canvas, missing swap assets, duplicate swap membership, contradictory key-cel ranges, hierarchies deeper than 128 parts, and non-positive or underflowed units-per-pixel. Save/reopen MUST preserve stable asset and node identities.

### 6.5 Pure importer boundary

`anim_project::import_character_pack` accepts the parsed manifest, one rig, master spec, trim table, asset-byte map and explicit project/scene/frame-rate options. `anim_project::import_character_pack_rigs` accepts the complete manifest catalog and requires exactly those rigs. Both return `CharacterPackBuild` containing the validated document, deduplicated asset objects, document hash, owner/root node ids and imported rig names. Swap-group variants become entries in the neutral art node's cel table.

The importer uses deterministic semantic ids, preserves authored `z`, converts degrees/radians with `rotation_sign`, creates a synthetic fixed root plus one joint per canonical part, and authors `Step` visibility tracks for key cels. Whole-character key cels use the master canvas; part key cels must match the exact named target variant's trim dimensions and are registered with that variant's pivot. Multi-rig import keeps one owner transform, aligns each variant root to its own ground metric, and authors the default `character_rig` Text selector. The `import-character-pack` CLI imports every rig when `--rig` is omitted and one rig when it is supplied. `--asset-root` must be the output document's parent. The CLI validates a temporary mirror of one byte snapshot covering every rig, packs the imported manifest with its real deterministic asset ids, commits and verifies immutable asset objects, then publishes the document with atomic no-replace semantics unless `--overwrite` was explicitly supplied.

---

## 7. Swap Cels, Timing and Extreme Poses

### 7.1 Hybrid motion target

Aim for roughly **80% rigged motion and 20% replacement cels per shot**, measured as replacement frames divided by shot frames. This is a production target, not a pass/fail gate.

* Rigged: walking, running, idle breathing, subtle turns, blocking, transitions and ordinary impacts.
* Replacement: swappable hands/feet/faces and poses whose foreshortening cannot be sold by rigid parts.

### 7.2 Swap registration

* Hand and foot swaps use the same wrist/ankle pivot as their base cel.
* Close-up face overrides align to the same face anchors and use the existing face-cel path; simple eye/brow/mouth art swaps may use general cel tables.
* Every swap group resolves to exactly one selected cel at any evaluated frame. General body swaps use integer `cel` keys with `Step` easing; timed whole/part key cels use complementary half-open ranges `[start, end)`.
* A swap that changes dimensions carries its own trim-derived translation and scale delta; swapping only the texture is not sufficient.

### 7.3 Extreme pose cels

Use a limb or whole-character replacement only when the rig cannot produce a readable silhouette. The replacement record MUST name its target, asset and exact range. Normal parts are hidden only for that range; contact shadow, physics-owned cloth and required simulation contacts continue unless the shot explicitly disables them.

Avoid whole-pose translation as a substitute for articulation. Keep cutouts separate and preserve the character's root, ground relationship and screen direction across the handoff.

### 7.4 Anime timing guidance at 24 fps

| Beat | Typical duration |
|---|---:|
| Anticipation | 3–6 frames |
| Snap into impact | 1–2 frames |
| Impact hold | 2–4 frames |
| Settle and recovery | 4–8 frames |
| Cloth/hair follow-through | 2–4 frames behind the body |
| Blink closed hold | 2–3 frames, optionally one half-blink frame |

Use `Step` for holds and hard snaps. Use `Smooth` for arcs and settles. Bezier easing is optional shaping, not a prerequisite for snappy timing.

---

## 8. Pre-Export Asset QA Checklist

| # | Check | Pass condition | Owner |
|---:|---|---|---|
| 1 | Alpha and edge | Straight-alpha PNGs; magenta and navy composites show no gray/white fringe or zero-alpha color contamination. | Character artist |
| 2 | Overlap and bleed | Torso and pelvis contain no sleeve, hand or thigh pixels; underpainted regions are complete. | Character artist |
| 3 | Joint sweep | Every `5°` plus both authored limits; 135° where allowed; inner pivot disk remains filled; no hole/notch over one pixel. | Technical animator |
| 4 | Hierarchy and registration | Offsets equal the formulas in §6; zero translation is allowed only for documented coincident pivots; identity pose matches the master composite. | Technical animator |
| 5 | Atlas capacity | Run the real `pack_atlas_pages` over every image in the export/project set, including inactive angles, swaps and key cels. Every page MUST be ≤4096 per edge; multi-page projects must resolve every active asset to a valid page/UV. | Render engineer |
| 6 | Framing | Measure neutral and apex alpha bounds. Standing headroom ≥10% of viewport height; jump-apex clearance ≥5%. Low-angle crops require shot approval. | Technical animator |
| 7 | Swap exclusivity | Exactly one member per swap group per frame; all ranges are complementary; no missing asset or double-visible frame. | Character artist + technical animator |
| 8 | Import round-trip | Save/reopen preserves ids, pivots, trims, contacts and asset references; repeated builds are byte-identical. | Tools/render engineer |
| 9 | Visual review | Named reviewer approves turnaround, neutral, five key action poses, joint bends, expressions and close-up at 100% and 200%. | Art director or producer |
| 10 | Rig switch | Shared actor transform is unchanged within `1e-6`; only the selected rig's art draws; cold and sought evaluation agree; contacts reacquire at each active interval. | Technical animator + render engineer |
| 11 | Depth separation | Changing `physical_depth` changes perspective scale without changing painter `z` order; inherited depth survives save/reopen. | Render engineer |
| 12 | Deformation | Morph/FFD channels resolve at exact times; UVs stay registered; previous geometry matches the displayed frame; `90°`/`135°` joint width remains within ±10% for approved shapes. | Technical animator + render engineer |

Technical QA does not certify anime-quality. The visual review in check 9 is mandatory before production approval.

### 8.1 Read-only validator usage

```powershell
cargo run -p anim_headless --bin anim_headless -- validate-character-pack --pack .\path\to\character_pack
cargo run -p anim_headless --bin anim_headless -- validate-character-pack --trim-table .\benchmarks\scenes\level3_walk_jump_landing\trim_table.json --root .
cargo run -p anim_headless --bin anim_headless -- import-character-pack --pack .\path\to\character_pack --output .\imported\project.anim.json --asset-root .\imported
```

The first command performs full pack validation. The second is a migration check for existing trim tables and certifies asset integrity only; hierarchy, joint, swap, key-cel, reference and framing checks are reported as skipped. The third validates and imports every catalog rig onto one shared actor, writes content-addressed assets, verifies them, and only then atomically saves the project; pass `--rig <id>` to import only that rig, and `--overwrite` to replace an existing document. Semantic validation failures print deterministic JSON; malformed JSON, unreadable files and escaping paths exit with a typed CLI error instead. Validation writes no files.

---

## 9. Engine Status and Required Upgrades

### 9.0 Verified status at the engine baseline

| Capability | Status |
|---|---|
| Textured artwork atlas | Implemented; deterministic `4096 × 4096` pages with per-draw bind-group switching and memory accounting |
| Character-pack importer | Implemented as pure single-rig and all-rig builders plus `import-character-pack` persistence CLI |
| General `PROPERTY_CEL` consumer | Implemented; scene cel tables resolve asset and local transform deltas into `EvaluatedNode`/`DrawItem` |
| Face-cel replacement and culling | Implemented as a dedicated project-level face path |
| Property easing | `Linear`, `Step`, `Smooth`; no Bezier payload |
| Character skinning | Weighted 2D linear-blend plus rest-space morph targets and FFD lattices implemented |
| Perspective projection and depth | Implemented; optional inherited `physical_depth` is independent of painter `z` |
| Multi-angle rig switching | Implemented; default plus variant bindings, Step/cut selection, active-only simulation and render topology invalidation |
| Multi-rig combat mapping | Implemented with global combat timing and active-rig grip sockets, reaction bones and contact-capsule targets |

### 9.1 General per-part cel swapping — Implemented

`SceneData.cel_tables` maps an art `NodeId` to stable integer entries. Index 0 MUST match the node's base asset with an identity delta. Other entries carry an image `AssetId`, optional unique name, and finite local translation/rotation/scale delta. The node's integer `cel` property selects the entry; distinct cel keys require `Step` easing.

Evaluation composes the selected delta in parameter space before hierarchy/world composition, then writes the resolved asset and transform into the existing `EvaluatedNode` fields. `DrawItem` therefore receives one selected artwork item without sibling duplication. Face cels run later and may replace the asset while retaining the general cel transform.

Validation refuses missing nodes/assets, missing index 0, negative/unknown indices, non-image assets, duplicate names, nonfinite/zero-scale deltas, non-Integer/non-Step selection, and table-backed skinned art. Timed key cels remain visible sibling nodes in this slice. Simulation-body/prop transforms still replace scene transforms, so cel deltas on those driven nodes are not supported. Draw history records the submitted asset per draw identity and the resolved cel selector per node: a general cel selector or asset change invalidates velocity and resets the previous transform for that frame, then reacquires history on the next frame, even when two cels share the same asset. Face-cel endpoint replacement applies the same invalidation without moving the part.

**Acceptance:** Exact rational Step keys swap both asset and differently sized transform; parent rotation/scale composes correctly; one item draws; missing indices fail; table-free documents keep their previous bytes and snapshot digests; existing face-cel and visible-sibling fixtures remain unchanged.

### 9.2 Atlas capacity — Implemented

`pack_atlas_pages` first preserves the exact legacy `pack_atlas` result whenever the project fits one page. Only an aggregate capacity refusal starts deterministic additional pages, sorted globally by `AssetId` and packed with the same padding and half-texel UV inset. A single cell that cannot fit with padding is still refused.

`AtlasSet` maps every asset to a page and page-local UV. Export and desktop preview load the complete set once; the renderer keeps one bind group per page and switches group 2 only when an item's page changes, while iterating the existing painter order. The 176-byte `InstanceData` ABI, WGSL, pass order, project schema and export schema are unchanged. Untextured items and atlas misses use page 0 with the existing flat-quad path.

Each uploaded page is registered with the §16 memory manager as a locked CPU-shadowed current-frame resource. Budget preflight applies when telemetry or a synthetic budget is available; without telemetry the page is still accounted and real GPU allocation errors remain authoritative instead of inventing a zero-byte OOM. Replacement waits for outstanding submissions, stages every new page before swapping, and retires old records only after completion.

**Acceptance covered by regression tests:** exact one-page equality; shuffled-input determinism; complete asset/page/UV coverage; impossible padded-cell refusal; interleaved page-0/page-1 drawing in painter order; cross-page face and two-shot blends; atomic invalid-set refusal; replacement/clear memory accounting; and a real CLI export whose root artwork resides on page 1. Inactive assets are still packed because export loads the complete verified project manifest; per-shot paging remains a future memory optimization, not a claim of this upgrade.

### 9.3 Bezier/custom easing — Optional enhancement

`Step` already performs anticipation holds and hard snaps. Add Bezier only if authored curves need more shaping.

If implemented, define finite handles, `0 ≤ x1,x2 ≤ 1`, an overshoot policy, deterministic cubic solving after exact rational interval math, serialization/versioning and property-specific range validation.

**Acceptance:** Endpoints are exact, repeated evaluation is deterministic, invalid handles fail validation, and existing `Linear`/`Step`/`Smooth` outputs remain byte-identical.

### 9.4 Bend-preserving deformation and morphs — Implemented

`SceneData.skin_deformations` maps a weighted artwork node to a versioned `SkinDeformationV1`. Empty maps are omitted from canonical JSON, so legacy documents keep their bytes. The validator requires a live skin binding, matching morph delta counts, finite data, unique channel names, and bounded channel counts.

* **Morph targets:** named art-local per-vertex deltas with a Float `PropertyTrack` weight in `[0,1]`. Active targets are combined as a normalized weighted average; all-zero weights are the exact neutral pose.
* **FFD lattices:** explicit art-local bounds, a `2..=16` grid per axis, and row-major control offsets. Each control X/Y channel is a Float `PropertyTrack`; offsets are bilinearly interpolated and clamped at the lattice boundary.
* **Evaluation:** exact rational property time resolves morph weights and FFD offsets into `EvaluatedNode.deformation`. Snapshot hash extension `0xD3` is emitted only when deformation is present.
* **Render:** CPU geometry applies morph targets first, then FFD lattices, to rest bind positions before the existing weighted skinning solve. UVs, triangle indices, depth weighting, the 176-byte `MeshVertex`/instance ABI and all WGSL remain unchanged. Animated deformation reuses valid mesh history, so `previous` positions match the last displayed topology.
* **Authoring:** `set_skin_deformation` validates, mutates and generates an exact undo/redo inverse. Removing a weighted binding while deformation still references it is refused.

Limits are 64 morph targets and 16 FFD lattices per art node. The implementation provides the deformation mechanism; it does not by itself certify anime-quality bend shapes.

**Acceptance covered by regression tests:** schema/refusal and canonical persistence; exact Step/Linear subframe resolution; gated snapshot hashes; normalized morph movement; bilinear FFD control; unchanged UVs; exact previous-frame geometry; command undo/redo and dependency refusal; and a real GPU pixel/history proof against a same-tick neutral reference. The `90°`/`135°` ±10% joint-width criterion still requires authored lattice/morph shapes and visual/numeric art review.

### 9.5 Multi-angle rig switching — Implemented

`SceneData.characters` retains the default `CharacterBinding`. `SceneData.character_variants` maps the same owner to additional rig UUIDs and bindings. Every variant root MUST be a direct child of the shared actor, and pivot/art ownership MUST be unique across the catalog. The optional owner property `character_rig` is a Text UUID track with `Step` easing. Cut markers and shot-board entries may carry `rig_override`; the latest event wins and an override wins a same-time tie with a Step key. Crossfade/wipe boundaries may not switch rigs.

Evaluation resolves one pure active-rig map, keeps every pivot available for simulation, and culls inactive rig-root subtrees. The actor node and its world transform are never replaced. Simulation compiles every binding but solves one rig per owner, clips contact spans to active-rig intervals, and reacquires pins at each interval start. `CharacterFrame.rig_id` and the `0xF4` checkpoint extension are present only for multi-rig actors, preserving legacy checkpoint bytes.

Rendering compares active rig identities with the previous successful submission and publishes `topology_changed`. A switch disables velocity and previous-mesh history for that frame; the next frame starts from the newly submitted topology. Rigid and skinned attachments use only the active binding. Optional `physical_depth` is inherited separately from painter `z`; snapshot hash extensions `0xD1`/`0xD2` are omitted when unused, preserving legacy snapshot hashes.

Multi-rig combat participants use the complete logical-to-rig mapping catalog in §9.8. The all-rig importer resolves every asset before publication, so the incoming rig has no lazy asset-load gap; explicit pack-side face metadata remains a separate extension.

**Acceptance covered by regression tests:** exact Step/cut/shot selection; shared actor transform preservation; inactive-art culling; active-only solve; contact clip/reacquisition; gated checkpoint identity; topology/velocity invalidation; active variant attachment; inherited perspective depth independent of painter order; deterministic all-rig import and persistence. A synthetic headless export test compares a two-rig Step switch with a standalone render of the same variant and requires exact pixel equality; forcing the selector to stay on the first rig fails that assertion. The real-art two-screen-pixel standalone comparison remains a visual acceptance task, not a claim made by these technical tests.

### 9.6 Desktop authoring controls — Implemented in memory

The `anim_app` Character authoring window lists character owners, rig choices and weighted artwork. It keys the selected rig at the exact rational playhead with `Step` easing, drafts morph targets and `2×2` FFD lattices locally, validates them against the selected skin, and submits Apply/Clear as one undoable command transaction. Undo/redo and preview revision invalidation use the existing editor session. The panel does not save or reopen documents; persistence remains the command/CLI path.

### 9.7 Per-rig face binding — Implemented

Each `CharacterBinding` MAY carry an omitted-when-unused `CharacterFaceBindingV1` with its own close-up `target_node` and deform/cull `parts`. Face performance, timeline, cel library and override records remain document-level. If any rig of a multi-rig actor declares a face binding, every rig MUST declare one; `Some(empty)` explicitly means that angle has no face nodes. Target and part nodes MUST be bound artwork on that same rig, mask bits/nodes are unique within one rig, and the same bit MAY map to different nodes on different rigs. Only one character face owner is allowed per document, and global `FaceData.target_node`/`parts` cannot be mixed with per-rig bindings.

The active rig selects its target, parts and cel assets together for camera framing, deformation, cel publication and culling. The face oracle and blink stream continue across A→B→A switches. `SetCharacterFaceBinding` supports default and variant rigs with exact undo and redo, and catalog-wide edits are submitted atomically.

Each face binding can map logical `CelRef` names to manifest image IDs in `cel_assets`. For example, the front and rear rigs can both map `smile` to their own image while using the same authored face key, timing, layer, fade and cull mask. Display names may match across those images because the configured map resolves by ID. The document validator requires a drawable target and a manifest image for every entry. Once a rig has entries, a selected cel missing from that map produces an error. Bindings with an empty map retain the legacy manifest display-name lookup and collision check, and omit `cel_assets` from saved JSON.

**Acceptance covered by regression tests:** legacy binding JSON omits `face`; per-rig round-trip and source-exclusivity refusals; complete-catalog and wrong-rig checks; one-owner enforcement; atomic default/variant command undo; playback target/part switching on one stream; strict missing-oracle and missing-rig refusals; and a real exported-pixel switched-face/standalone-reference comparison. Forcing the default face mapping on every frame makes the switched-frame test fail.

### 9.8 Multi-rig combat mapping — Implemented

Combat action timing, participant identity, contact occurrence IDs, trails and reaction state remain global. For a participant bound to more than one rig, `CombatData.rig_bindings` MUST contain one `CombatRigBindingV1` for every rig in that actor's configured catalog. Each entry carries `version: 1`, its matching `rig_id`, a `hand_sockets` map from each logical grip-hand UUID to one actual rig socket UUID, and a `bones` map from each logical contact/reaction `NodeId` to one actual bone node on that rig. Logical IDs are participant-scoped, so two participants MAY reuse a logical hand or bone UUID with different actual targets. Single-rig participants omit `rig_bindings`; an explicit catalog for them is refused. Empty inner and outer maps are omitted from canonical JSON. Characters that are not combat participants remain ordinary simulated characters and require no combat mapping.

Validation requires every configured rig and every authored logical grip/contact/reaction bone to resolve exactly once. Actual sockets and bones MUST exist in the named rig's artwork-bound skeleton, and an actual socket or bone MUST NOT serve as the target of another logical mapping on that rig. Weapon transform ownership, body capsules and participant bone ownership are checked against default and variant bindings rather than only the default rig. An incomplete or wrong-rig catalog fails whole-document validation; it is never repaired by silently falling back to the default rig.

The active rig map resolves logical IDs on every simulation tick before grip attachment, dominant/off-hand IK, reaction rotation and contact-capsule penetration. Swapping the selected socket or bone does not create a new action, contact, trail or participant. Existing checkpoint state therefore continues through A→B→A without a new simulation-state field or checkpoint marker. `SetCombatRigBindings` replaces one participant's complete catalog atomically and returns the exact previous catalog as its undo inverse.

**Acceptance covered by regression tests:** canonical omission/round-trip; missing-rig, missing-hand and missing-bone refusals; wrong-rig and ambiguous-target refusals; atomic command undo/redo; default/switched grip attachment; switched reaction and contact-capsule behavior; participant-scoped reuse of logical hand IDs; ordinary non-participant characters; stable action/contact IDs; seek, checkpoint, save/reopen and fresh-run parity; and a real exported-pixel switched-combat/standalone-reference comparison. Bypassing active-rig socket resolution fails grip compilation with a missing-input error. Rig-qualified close-up cel identity remains separate from combat mapping.

### Recommended implementation order

1. **Complete:** read-only validator, pure one-rig importer, persistence CLI, straight-alpha enforcement and the §8 QA gates.
2. **Complete:** general cel swapping with shared face-cel ordering and deterministic transform deltas.
3. **Complete:** multi-angle rig switching and layer/depth separation.
4. **Complete:** deterministic atlas paging with multiple bindings.
5. **Complete:** rest-space FFD/morph deformation; optional Bezier shaping remains.
6. **Complete:** per-rig face target, parts and close-up cel assets on one face stream, plus global combat timing with active-rig socket and bone mappings.
7. **Complete in memory:** native rig/deformation authoring controls; project Save/reopen remains outside the panel.

---

## Revision History

* **v1:** Initial character-pack and engine-upgrade draft.
* **v2 (2026-11-27):** Added per-rig manifests and importer mapping; made alpha and coordinate contracts explicit; corrected face-cel, skinning and perspective status; replaced approximate QA with measured gates; added timing, visual-review and deterministic acceptance criteria.
* **v2.1 (2026-11-27):** Added the read-only `validate-character-pack` CLI, exact manifest fields, sRGB export requirements, legacy trim-table mode and measured Itachi atlas evidence.
* **v2.2 (2026-11-27):** Added shared pack DTOs and the pure deterministic one-rig importer with assets, joints, art, binding, neutral swap selection and key-cel visibility tracks. Bumped pack/master schema to v2 for explicit bone lengths and persistent-part semantics.
* **v2.3 (2026-11-27):** Added the `import-character-pack` persistence CLI with deterministic ids, asset-first transactional writes, verification, overwrite protection and atomic project save.
* **v2.4 (2026-11-27):** Implemented general scene cel tables, Step-only asset/transform resolution, importer swap-group tables, validation, and face-cel coexistence.
* **v2.5 (2026-11-28):** Implemented all-rig import, deterministic Step/cut/shot rig selection, inactive-art culling, active-only simulation with contact reacquisition, gated checkpoint identity, render topology invalidation, and inherited physical depth independent of painter order.
* **v2.6 (2026-11-28):** Added submitted-asset draw history so general cel and face-cel endpoint switches invalidate stale velocity for one frame and reacquire clean history afterward.
* **v2.7 (2026-11-28):** Removed the single-atlas ceiling with deterministic pages, per-draw bind-group switching, unchanged instance/WGSL ABI, accounted GPU pages, and multi-page renderer/export proofs.
* **v2.8 (2026-11-28):** Added persistent morph targets and FFD lattices, exact-time snapshot resolution, pre-skinning CPU/GPU deformation, unchanged UVs/ABI, mesh-history continuity, and undoable authoring commands.
* **v2.9 (2026-11-29):** Rebased the engine-status header on `964068a` and aligned remaining production evidence with the committed multi-rig, atlas and FFD/morph implementation. No schema or runtime contract changed in this documentation revision.
* **v2.10 (2026-11-29):** Recorded the synthetic switched-rig standalone pixel-parity test and its no-switch negative control while keeping real-angle art approval explicitly open.
* **v2.11 (2026-11-29):** Documented the native in-memory Character authoring window, its exact-playhead rig keys and morph/FFD draft/Apply flow, and the unchanged command/undo/export boundaries.
* **v2.12 (2026-11-29):** Added per-rig face node bindings, active-target/part resolution on one face stream, atomic authoring commands, validation rules, and playback/export pixel acceptance. Multi-rig combat and rig-qualified close-up cel identity remain open.
* **v2.13 (2026-11-29):** Added complete per-rig combat socket/bone catalogs, participant-scoped logical IDs, non-participant character safety, active-rig attachment/reaction/contact resolution, atomic exact undo, stable global combat identity across switches, and schema/simulation/export acceptance. Rig-qualified close-up cel identity remains open.
* **v2.14 (2026-11-30):** Added optional per-rig close-up cel maps so one authored face override can use angle-specific manifest images.
