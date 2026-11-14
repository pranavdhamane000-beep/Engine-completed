# ADR-019: WP20 — Character Action Mechanics Library

**Date**: 2026-11-13
**Status**: Accepted
**Supersedes**: —
**Related**: ADR-0007 (WP03 commands/undo), ADR-0008 (WP04 scene snapshots), ADR-0009 (WP05 simulation), ADR-0016 (WP19 face), ADR-0018 (WP14 VFX)

---

## Context

WP20 (spec §42) delivers a curated, versioned library of 20 reusable Level 3
action mechanics: walk, run, sprint start/stop, turn, jump, fall,
light/heavy landing, dodge, dash, anticipation, attack windup, strike,
follow-through, block, hit, knockback, recovery and balance correction.

A mechanic is an **authoring accelerator**: it applies layered animation
clips, phase timing, root motion, IK/contact overrides and bounded
corrections to create **ordinary editable keyframe data**. It does NOT
render or simulate a hidden animation track, and it does NOT claim unique
artistic performance.

The spec's file list spans `anim_actions` (core crate), `anim_project`
(authored data), `anim_commands` (undoable mutations), `anim_scene`
(action events), `anim_sim` (action phase resolution), `anim_editor`
(browser/inspector/preview) and the benchmarks fixtures.

The dependency graph constrains the design:
- `anim_actions` depends only on `anim_core`, `anim_assets`, `anim_project` (no renderer, editor, audio)
- `anim_commands` cannot depend on `anim_actions` (crate cycle) → command payloads use types from `anim_project::schema::actions`
- `anim_sim` consumes `anim_actions` to resolve action phases; it NEVER re-bakes

---

## Decisions

### D1: Authored data lives in `anim_project::schema::actions`

`MechanicInstance` (pinned template + params + anchor + digest), `BakeRecord`
(the generated keys + provenance), `ChannelWrite` (one ordinary key),
`RootKey`, `ActionPhaseEvent`, `ActionPhaseLeg`, `ActionTick`,
`CorrectionKind`, `ConflictResolution`, `MechanicKeyValue`, `ParamValue`
— all are `#[serde(default)]` additive fields on `SceneData`. No
`PROJECT_SCHEMA_VERSION` bump.

This mirrors the WP14/WP19 pattern: `anim_project` owns the saved data;
`anim_actions` owns the algorithm; `anim_commands` references the
project types without depending on `anim_actions`.

### D2: The 20 mechanic kinds and their phase ratios

Each kind gets one built-in template with phases summing to **exactly 1**.
The rational allocator floors widths and distributes leftovers to the
canonical leg order (Setup → Anticipation → Windup → Strike →
FollowThrough → Contact → Settle → Recovery → Neutral). The test suite
verifies the invariant for totals 1..331 frames.

| Kind | Legs (ratio sum = 1) |
|---|---|
| Walk / Run / SprintStart / SprintStop | Setup / Contact / Settle (or Strike / Recovery) |
| Jump / Fall / LightLanding / HeavyLanding | Setup / Anticipation / Strike / Settle |
| Dodge / Dash | Setup / Anticipation / Strike / Recovery |
| Turn | Setup / Strike / Settle |
| Anticipation / AttackWindup / AttackStrike / AttackFollowThrough / Block | Anticipation / Windup / Strike / FollowThrough / Settle / Recovery |
| Hit / Knockback / Recovery / BalanceCorrection | Strike / FollowThrough / Recovery / Settle |

### D3: Parameter resolution clamps + quantizes + reports

`ParamsMap` (authored) → `ResolvedParams` (defaults filled, clamped to
`[min, max]`, floored to `quantum`). Every clamp/quantization emits a
`MechanicDiagnostic` (Warning) — the bake never silently changes a
value.

### D4: Bake pipeline is pure; provenance is recorded

`bake_mechanic(template, params, context) → BakeResult`:
1. validate template (ratios = 1, unique slots/names)
2. resolve params
3. preflight: required bones/clips exist
4. allocate phase frames (rational, exact)
5. sample layers in fixed slot order, blend with versioned pose mixer
6. resample to project grid (held outside range, never extrapolate)
7. integrate root motion (naive ordered f64 accumulation, version 1)
8. generate IK/contact proposals, apply bounded corrections (cap clamp + report)
9. produce `ChannelWrite` (ordinary keys with `action.` prefix + instance provenance)
10. return `BakeResult` (keys, IK, contacts, root, phases, diagnostics)

`apply_bake` writes the keys into the scene's property tracks and stores
a `BakeRecord` (digest + generated keys + root motion) so reapply can
compare base/new/current WITHOUT re-baking the base.

### D5: Three-way reapply merge preserves animator work

`reapply_instance(instance, document, context, library) → MergeResult`:

For every key in the union of base and new bake:
- If document ≠ base → **animator-touched**: preserve document, conflict if new ≠ base
- If document = base → new bake wins (replace/remove)

`MergeResult` reports `preserved`, `replaced`, `removed` counts and the
`conflicts` requiring an explicit `ResolveMergeConflict` command.

### D6: Command set is 13 variants with exact inverses

| Spec command | Inverse-support added |
|---|---|
| `ApplyMechanic` | `DeleteMechanic` |
| `UpdateMechanicParams` | `RestoreMechanicKeys` |
| `ReapplyMechanic` | `RestoreMechanicKeys` |
| `SetMechanicEnabled` | (self-inverse) |
| `DetachMechanic` | `RestoreMechanic` |
| `ToggleCorrection` | (self-inverse) |
| `ReparentMechanicAnchor` | (self-inverse) |
| `ResolveMergeConflict` | `RestoreMechanicKeys` |

All dispatch through the JSON automation route; payloads use the project
types from `anim_project::schema::actions`.

### D7: The simulation stage is lightweight

`ActionPhaseStage::step(tick)` resolves which leg of an **already baked**
action is active at a tick and publishes canonical `ActionPhaseEvent`
markers. It NEVER re-bakes, NEVER reads template files. The G4/G5
simulation frame hash stays exactly as it was.

### D8: Editor UI is pure data

`MechanicBrowser` (catalogue list), `MechanicInspector` (one instance:
params, phases, diagnostics, review status), `MechanicPreview` (sampled
frame bands + root motion). All consume `anim_actions` types; none
mutate.

### D9: Built-in clip library is deterministic

38 procedural clips (swing curves) keyed by name; the same name always
yields the same curve across processes. A project may bind its own clips
instead.

### D10: `serde_json` float round-trip is 1-ULP lossy

The migration test asserts **exact times and properties** and **1-ULP**
tolerance on float values — a pre-existing engine property, not a WP20
regression.

---

## Consequences

**Positive**

- 20 mechanics, each with a golden bake; repeated bakes are byte-identical
- Phase allocation exact for any frame count; leftover ticks deterministic
- Bounded corrections clamp and report; never silent full correction
- Animator-touched keys preserved by merge; conflicts visible and explicit
- Full undo/redo restores keys, provenance, template pins
- Pre-WP20 documents load unchanged (additive fields, no schema bump)
- Runtime phase resolution is O(instances) with zero bake cost

**Negative / accepted**

- `anim_commands` command payloads carry project types (no `anim_actions` dep)
- Naive f64 root-motion accumulation; changing it is an algorithm version bump
- Float round-trip is 1-ULP; documented in migration test
- Built-in clips are procedural, not artist-authored; projects supply their own

---

## Validation

| Suite | Tests | What it proves |
|---|---|---|
| `bake_determinism.rs` | 9 | repeated bakes identical, phase ratios sum to total, leftover order, missing-bone preflight, phase-event log deterministic |
| `correction_bounds.rs` | 7 | clamp magnitude, cap respect, report, contact locks within cap |
| `reapply_merge.rs` | 4 | animator-touched preserved, under_authored flag, deterministic merge, provenance round-trip |
| `migration.rs` | 3 | pre-WP20 loads, full round-trip, orphan bake record rejected |
| **Total** | **23** | — |

Workspace gate: **fmt=0 / clippy --workspace --all-targets=0 errors / test --workspace --locked=0 failures** (971+ tests, 0 failures).