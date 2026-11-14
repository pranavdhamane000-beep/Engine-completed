# ADR-0017: WP19 Integration Layer — Face Persistence, Commands and the Solver Bridge

**Date**: 2026-11-13
**Status**: Accepted
**Supersedes**: —
**Related**: ADR-0016 (WP19 face solver), ADR-0007 (WP03 commands/undo/persistence), ADR-0005 (WP01 canonical time)

---

## Context

WP19 (spec §41) delivered the face solver, the face schemas and the dialogue
importers (ADR-0016). Two gaps remained against the spec:

1. **The face data was not persisted.** The schemas existed in `anim_project`,
   but `ProjectDocument` did not carry them — so an imported viseme cue list
   was NOT saved project data, and the spec's validation *"Save/load,
   migration and undo/redo preserve timelines exactly"* was unmet.
2. **There was no command route.** Spec §41 lists thirteen face commands
   (AddFaceKey, RemoveFaceKeys, ApplyExpression, SetActingLane, AddBlink,
   RegenerateBlinks, AddGazeFixation, AddVisemeCue, ReplaceVisemeCues,
   AttachDialogue, AddFaceCelOverride, RemoveFaceCelOverride,
   SetFaceAmplitude) and requires that *"Regeneration/import commands store
   the resulting cue list as part of the transaction. Redo must not silently
   rerun an external parser or generator."*

The dependency graph constrains the design: `anim_character` depends on
`anim_commands` and `anim_sim`, so **`anim_commands` can never depend on
`anim_character`** — the crate cycle is forbidden. Any face type used in a
command payload must therefore live in `anim_core`, `anim_project` or
`anim_scene`.

---

## Decisions

### D1: The face data lives in `ProjectDocument` — schema version 1 → 2

`ProjectDocument` gains `#[serde(default)] pub face: FaceData`. The container
(`anim_project/src/schema/face_data.rs`) holds the rig, the expression
library, the face timeline, the cel library, the dialogue script, the baseline
expression, the global amplitude, the blink profile, the generated blink
schedule and the gaze fixations.

`PROJECT_SCHEMA_VERSION` is bumped to **2** and a `migrate_v1_to_v2` step
adds an EMPTY face. The migration invents nothing — no rig, no presets, no
cues. A v1 document that already carries face data keeps it.

Every field is `#[serde(default)]`, so a pre-WP19 document loads without the
migration path too.

### D2: The AUTHORED face data moved to `anim_project`; the SOLVER types stayed in `anim_character`

`BlinkProfile`, `BlinkKind`, `BlinkEvent`, `GazeTarget` and `GazeFixation` are
authored data — they are saved with the project and referenced by the
command layer — so they moved to `anim_project::schema::{face_blink,
face_gaze}`. `anim_character::face` re-exports them, so the solver API is
unchanged.

The derived solver types (`BlinkState`, `GazeState`, `Saccade`,
`HeadLookRequest`) stay in `anim_character` — they are computed, never saved.

`GazeTarget.local` is `[f64; 3]` rather than `glam::DVec3`: `anim_project`
has no `glam` dependency and stays a plain-data crate.

### D3: The blink GENERATOR moved to `anim_project` as well

The command layer must be able to store a generated schedule without
re-running the generator on redo. Putting the pure, versioned generator
(`regenerate_blinks`, `blink_event`, `interval_frames`, `blink_key`) next to
the data it produces lets `anim_commands` validate and store the result.

`RegenerateBlinks { profile, blinks }` therefore CARRIES the generated list:
the caller generates it (with the pure generator), the command validates and
stores it, and a redo replays the stored list verbatim.

### D4: The command set is twenty-two variants

The spec names thirteen commands. Nine more exist because the WP03 contract
requires an **exact inverse** for every mutation:

| Spec command | Inverse-support commands added |
|---|---|
| `AddFaceKey` | `RemoveFaceKeys`, `RestoreFaceKeys` |
| `ApplyExpression` | `RestoreFaceData` |
| `SetActingLane` | `RemoveActingLane`, `RestoreFaceTimeline` |
| `AddBlink` / `RegenerateBlinks` | `RemoveBlink` |
| `AddGazeFixation` | `RemoveGazeFixation` |
| `AddVisemeCue` / `ReplaceVisemeCues` | `RemoveVisemeCue` |
| `AttachDialogue` | `RemoveDialogueLine` |
| `AddFaceCelOverride` | `RemoveFaceCelOverride` |

This mirrors the pre-existing `RestoreSceneData` / `RestoreNodeData` pattern.
Every command validates against the current state, mutates forward, returns
the exact inverse, and leaves the document **unchanged** on error.

### D5: `FaceKey` and `ExpressionPresetId` serialize as canonical STRINGS

Both are `BTreeMap` keys, and JSON object keys must be strings. `FaceKey`
uses the canonical form `expression:intensity:viseme:camera_side:lid:jaw:effects`
with `255` meaning "no viseme"; `ExpressionPresetId` uses its decimal id.
Both round-trip exactly.

### D6: `FaceData` has a hand-written `Default`

The derived `Default` produced `amplitude: 0.0` and `baseline_intensity: 0.0`
— which **silently muted every face**. The hand-written default sets both to
`1.0` (neutral, full amplitude) and gives the embedded libraries their
current schema versions.

This bug was found by the end-to-end pipeline test, not by a unit test: the
solver happily multiplied by zero.

### D7: The solver is driven from the document through `FaceContext::from_face_data`

The context is DERIVED from the saved face data rather than assembled
separately, so the document stays the single source of truth. The
end-to-end test proves the loop closes:

`command → document → FaceContext::from_face_data → eval_face → published solution`

---

## Consequences

**Positive**

- The face is real saved project data: save → reopen → the timeline, the
  expression library, the cel library and the imported cue lists are
  identical, and the document hash is stable across the round trip.
- Undo/redo restores the face **exactly** — the evaluation result is
  restored, not just the data.
- Redo never re-runs the blink generator or a dialogue importer.
- The project schema version is now 2, with a tested v1 → v2 migration.

**Negative / accepted**

- `PROJECT_SCHEMA_VERSION` moved from 1 to 2; every hard-coded version
  assertion in the persistence tests was updated. The migration chain is
  exercised by the test suite.
- `GazeTarget.local` is an array, not a `DVec3` — a small ergonomic cost
  bought by keeping `anim_project` free of `glam`.

**Still deferred (unchanged by this ADR)**

`anim_scene` face state/cel overrides, the `anim_sim` face solve and
cel-select stages and the `anim_render` face draw + WGSL shader remain
deferred, exactly as the equivalent layers for WP12–WP18 are.
