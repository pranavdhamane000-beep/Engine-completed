# ADR-0028 — An authored face cel override keeps the six fields it was given

Date: 2026-11-19
Status: accepted
Closes: task #34 (E1a-1), the first increment of #29's face→render clause.
Related: ADR-0027 (the atlas the cel would be drawn from), ADR-0023 §6 (registers
count items, not fields — the blind spot that let this survive), spec WP19/§41.

## Context

Spec WP19 says, about close-up cels:

> Close-up cel overrides publish cull masks so the renderer knows exactly which
> deformed face parts to omit. Export reproduces those masks.
> … Ambiguous override resolves by priority and stable ID, then reports.
> Missing L0 cel key blocks strict export.

The record the authoring command accepts is the eight-field
`FaceCelOverride { id, range, key, cel, layer, blend, cull_mask, priority }`
(`crates/anim_project/src/schema/face_override.rs:185`), and `Command::AddFaceCelOverride`
existed, dispatched, and undid exactly. But the storing line was
([crates/anim_commands/src/commands/face.rs:444](../crates/anim_commands/src/commands/face.rs)):

```rust
txn.face.cels.insert(record.key, record.cel.clone());
```

`FaceCelLibrary` is a `BTreeMap<FaceKey, CelRef>`. So the document kept the **name** and
discarded `id`, `range`, `layer`, `blend`, `cull_mask` and `priority` — five of the seven
things the author supplied, including the one the spec makes load-bearing for the renderer.
There was no field anywhere in `FaceData` that could have held them.

The suite could not see it. `adding_a_cel_override_is_undone_exactly`
([crates/anim_commands/tests/face_commands.rs:375](../crates/anim_commands/tests/face_commands.rs))
asserts `proc.document().face.cels.get(&key).is_some()` — the name is reachable — and then
asserts the undo restores `face`. Both hold, because the record never entered `face` in the
first place: an undo of a container that was never modified is byte-exact. This is the
ADR-0023 defect class one level up from the weak-assertion register: not a variant checked
instead of a value, but a **value that was never stored being round-tripped successfully**.
The orphan register could not catch it either, because it counts declared items rather than
struct fields, and a dropped field produces no unreachable item.

## Decisions

**D1 — a second home, not a wider library.** `FaceData` gains
`overrides: Vec<FaceCelOverride>` and keeps `cels: FaceCelLibrary`. Collapsing them into one
collection was the obvious alternative and is wrong twice over: the solver indexes by
`FaceKey` (`select_face_cel(&key, library)`), while the record's identity is `OverrideId`, so
either choice breaks the other's lookup; and `cels` is the *result* of selection while
`overrides` is the *authoring act*, which is the pair the spec keeps mentioning separately
("Choose cel override" vs "publish cull masks").

**D2 — stored in ascending `id` order, by construction and by check.** `insert_override`
binary-searches on `id` and replaces-or-inserts, so two command histories that author the
same set produce the same document. `validate` re-checks the order (and rejects a duplicate
`id`) because serde populates the Vec directly and bypasses the helper — the same reason the
file already re-checks the timeline's key order and the lanes' priority order. A duplicate id
is refused rather than resolved: the spec's own tie-break is "by priority and stable ID", and
two records answering to one id make that undefined.

**D3 — `skip_serializing_if`, and no schema-version bump.** `#[serde(default,
skip_serializing_if = "Vec::is_empty")]`. This is not tidiness: the frozen acceptance
documents and the §20.7 runner hash **saved bytes**, so writing `"overrides": []` into every
face would have moved document `56b867728e31809b…` and every digest downstream of it, for a
field no scene uses yet. Measured, not assumed — `crates/anim_headless/tests/determinism.rs:386`
pins that digest and the suite passes unmodified; `an_unused_override_field_costs_no_serialized_byte`
asserts the key is absent when empty and that a used record round-trips **with its mask**.
Because an unused field is invisible on disk and a present one is defaulted on read,
`PROJECT_SCHEMA_VERSION` stays at 2.

**D4 — a record must be backed by the library.** `validate` refuses any override whose `key`
is absent from `cels` or maps to a different `CelRef`. Without this the two halves can drift —
the solver would select one name while the record describes another — and the drift is exactly
the split this ADR is closing, so it is refused at the boundary instead of resolved at draw time.

**D5 — removal removes both halves.** `remove_face_cel_override(key)` now drops the library
entry *and* every record authored for that key; leaving the record behind would make the very
next `validate` fail under D4.

**D6 — this increment stops at storage, and that is stated.** `FaceCelOverride::covers(at)`
is now reachable data (it was previously unreachable: a record with a range was never kept),
but **nothing selects by range, priority or LOD yet, and no renderer path reads `cull_mask`.**
The spec's requirement is still unmet; the slice that meets it is E1a-2 — a selection function
in the scene layer plus `crates/anim_render/src/face_draw.rs` (the spec-named file, still
absent) consuming the chosen mask, with "missing L0 cel key blocks strict export" as its
refusal. Recording the boundary here is deliberate: the register that would normally flag
inert public surface does not look at fields, so a passing 1330-test suite is not evidence
that the mask reaches a pixel.

## Measured

Red first: the new test failed to compile with `error[E0609]: no field 'overrides' on type
'FaceData'` — the absence, stated by the compiler. Green after:
`anim_commands --test face_commands` 19/19; `anim_project --lib face_data` 11/11 (5 new).
Plant: deleting `txn.face.insert_override(record.clone())` from the command makes
`an_authored_cel_override_survives_with_the_mask_and_priority_it_was_given` fail with
`the authored override OverrideId(77) is not in the document: face.overrides holds []`; the
line was restored and the suite re-run. Gates: `cargo fmt --all --check` clean, `clippy
--workspace --all-targets --message-format=short` counted with the gate's own pattern =
**47 == ceiling**, `cargo test --workspace --locked --no-fail-fast` = **1330 passed / 0 failed
/ 2 ignored** across 109 suites, reconciling as 1325 (Slice E0 certified) + 1 command test +
4 schema tests. No golden, digest or artifact moved.

**The gate then failed this slice on its own register**, which is the evidence that D6's
blind spot is real and bounded at the same time: `tools/orphan_exports.txt` recorded
2574 / 1102 / 1378 while the scan measured **2576 / 1106 / 1376**. The +2 declared is exactly
the two new `FaceData` methods — `overrides` is a `pub` struct field and did **not** join the
count, which is the third independent measurement of the fields-are-not-items rule and
therefore direct support for D6 rather than an assumption in it. Orphans stayed at 94, so
nothing published here is inert; that also shows the limit of the guard, because "the mask is
inert" is a claim about a field's consumer and no count in that register can express it. Two of
the four cross-crate gains are the new methods; the other two were internal-only at Slice E0 and
are now named from another crate, and they are **not individually attributed** — `-DeadSurfaceReport`
lists orphans and comment-only items but not internal/cross membership, so a diff of those two
sets needs a second scan against the previous tree. Recorded in `tools/orphan_exports.txt` as a
tooling gap rather than smoothed into the arithmetic.
