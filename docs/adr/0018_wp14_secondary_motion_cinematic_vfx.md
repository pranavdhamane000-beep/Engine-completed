# ADR-0018: WP14 — Secondary Motion and Cinematic VFX

**Date**: 2026-11-13
**Status**: Accepted
**Supersedes**: —
**Related**: ADR-0009 (WP05 Philox/simulation), ADR-0010 (WP06 post pipeline), ADR-0007 (WP03 commands/undo), ADR-0008 (WP04 canonical snapshots)

---

## Context

WP14 (spec §29) requires spring-chain secondary motion (hair, cloth,
accessories) and the cinematic VFX pipeline: emitter particles, stylized
anime effects (impact flash, speed lines, sword trail, shockwave, smear),
stable draw packets, an ordered HDR post chain and a versioned preset
library. Everything must be deterministic — repeated runs yield identical
state and packet hashes, step-up scheduling must not alter output, and
post order must equal the canonical plan regardless of command insertion
order.

The spec's file list names files across `anim_vfx`, `anim_sim/secondary`,
`anim_commands`, `anim_render` and preset directories. The dependency
graph (§29 prerequisites) constrains the design: `anim_sim/secondary` must
not depend on `anim_vfx`, `anim_camera` or `anim_render`; `anim_vfx` reads
simulation state and emits POD packets but never allocates wgpu resources;
`anim_project` (which owns `SceneData`) cannot depend on `anim_scene`.

---

## Decisions

### D1: Component types live in `anim_project::schema`; `anim_scene` holds the scene view

`SceneData` is defined in `anim_project`, so every WP14 component type that
is saved project data (`SecondaryChainComponent`, `ChainParams`,
`ColliderShape` with sphere/capsule/plane/ellipsoid SDFs, `WarmupSpec`,
`FollowDriverComponent`, `EmitterSpec`, `StylizedEffectRequest`,
`PostEffectRequest`, `CinematicEffect`, `IntensityCurve`) lives in
`anim_project::schema::{secondary, vfx}` — `anim_project` cannot reference
`anim_scene` without a crate cycle. This mirrors the WP19 fix (ADR-0017 D2):
authored data in `anim_project`, solver-side views elsewhere.

`anim_scene::components::{secondary, vfx}` is the "scene view": resolution
helpers, the shared substep schedule, and the active-effect tables built
from the schema types. All new `SceneData` collections are
`#[serde(default)]` — additive fields, no schema-version bump.

### D2: `ChainId` lives in `anim_core`

`anim_scene` and `anim_commands` must reference chains without depending on
`anim_sim`, so the typed id is defined in `anim_core` (canonical `chain:N`
form) and re-exported by `anim_sim::secondary`.

### D3: The spring-chain solver stays in `anim_sim/secondary`

Topology, state, parameters, the `VfxState` container and the `vfx_step`
simulation stage live in `anim_sim` per the spec's dependency rule:
secondary motion is a simulation stage, `anim_vfx` consumes its state and
emits render packets without mutating project data.

### D4: The command set is twenty-one variants

The spec names the VFX commands but the WP03 contract requires an **exact
inverse** for every mutation. The set covers chains, colliders, emitters,
stylized requests, post requests, cinematic effects and intensity curves;
`ClearVfxAt`'s inverse is `RestoreVfx` carrying the removed requests
verbatim (the `RestoreSceneData` pattern). Empty intensity-curve keys mean
"no curve" — an authored absence, not an error. Every command validates,
mutates forward, returns its exact inverse, and leaves the document
unchanged on error; all dispatch through the JSON automation route.

### D5: The draw arena is deterministic and bucket-pinned

Render-side packing orders packets by `(bucket, sort_key)`, rejects
duplicate `(bucket, sort_key)` pairs, drops empty packets, and packs one
contiguous vertex arena. The bucket plan is pinned:

| Bucket | Content | Blend |
|---|---|---|
| 0 | particles | additive |
| 1 | chains / sword trails | over |
| 2 | stylized effects | per-effect |

Shader keys: 0 particle billboard, 1 ribbon/trail, 2 impact flash,
3 speed lines, 4 shockwave, 5 smear. `VfxVertex` is exactly 32 bytes
(position vec2 @0, color vec4 @8, size @24, pad @28), checked with
`offset_of!` against the WGSL layout. The arena never allocates wgpu
resources.

### D6: WP14 post requests map onto the WP06-owned pipeline

Authored `PostEffectRequest`s resolve by the fixed `(order, id)` order and
ENABLE the matching WP06 post passes; they never disable a WP06 effect
(`PostSettings::default()` already enables motion blur — tests assert
deltas against the defaults). The tone map stays mandatory and runs
exactly once; two or more `Transfer` requests are `InvalidGraph`.

### D7: The preset registry is versioned and bundled

`VfxRegistry.registry_version` starts at 1; an unknown version aborts load
with `VfxError::UnknownPresetVersion { found, supported }` (spec §29 error
handling). The bundled library is `presets/particles/presets.json` loaded
via `include_str!` (path relative to the .rs file) — preset content is
snapshotted into a project's export bundle so later cache or file changes
never alter a stored project.

### D8: Shaders live in `anim_render/src/shaders/` (deviation)

The spec lists `crates/anim_render/shaders/`; the existing WP06 convention
is `src/shaders/` (alongside the code that `include_str!`s them), so the
four WP14 shaders (`chain_ribbon`, `particle_billboard`, `speed_lines`,
`shockwave`) follow it. Recorded here as the accepted deviation.

### D9: The render side is pure CPU pass plans — GPU upload is deferred

`anim_render` consumes `anim_vfx` + `anim_project` (no cycle) and hosts the
CPU-side pass plans (`passes/{particles, secondary, stylized, post_chain}`)
plus the arena packer and `bake_vfx_plan`. Uploading the arena to GPU
buffers, pipeline creation and the actual draws are deferred to the
combined cross-WP integration effort (same deferral as the WP12–WP19 face
draw layers).

### D10: Presets are single versioned JSON files (deviation)

The spec implies per-preset directories; the implementation ships two
versioned files (`presets/particles/presets.json` — which also carries the
stylized presets — and `presets/stylized/presets.json`). One JSON document
per family keeps the registry round-trip exact.

---

## Lessons recorded by the determinism suite

- A burst emits exactly its count ON TOP of the rate contribution; a
  dt=0 step isolates the burst (the test that asserted otherwise was
  wrong, not the emitter).
- The sword-trail width quantizes by floor to the nearest 0.25
  (10.3 → 10.25) — quantization is part of the stable-output contract.
- `ParticlePacket::count()` counts only LIVE particles.
- Particle motion order is gravity → wind → drag → integrate.
- PowerShell `.Replace()` with backtick escapes corrupts files — multi-line
  edits go through the edit tool; STATUS.md's glued gate-log row
  (WP19-integration + WP06-chunk-1 on one line) was repaired during this
  session's bookkeeping.

---

## Consequences

**Positive**

- The full §29 validation set is executable: 15 determinism tests
  (`anim_vfx/tests/determinism.rs`), 7 render post-chain tests
  (`anim_render/tests/post_chain.rs`), 12 command tests
  (`anim_commands/tests/vfx_commands.rs`).
- Repeated runs, substep-schedule sharing (capped at 16), burst exactness,
  stream-label independence and stable removal are all proven.
- The post chain is canonical regardless of insertion order and cannot
  produce a second tone map or transfer.

**Negative / accepted**

- GPU upload of the VFX arena is deferred to the cross-WP integration
  backlog (with the face draw layers).
- Component types live in `anim_project` rather than `anim_scene` as the
  spec's file list implies — required by the dependency graph.
- `anim_render` gained dependencies on `anim_vfx` and `anim_project`
  (consumed read-only; no cycle).
