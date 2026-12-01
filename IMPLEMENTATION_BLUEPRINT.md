# Production character and camera integration blueprint

**Planning snapshot · 22 November 2026 · status updated 30 November 2026 · Rust workspace · Windows / RTX 3050 A**

Task procedures, numbers, tolerances and proposed wire formats remain design decisions unless explicitly attributed to the current code. Completion labels and the current-status addendum record work through 29 November 2026. Release-gate certification remains pending where stated. All paths are relative to the directory containing Cargo.toml. In file lists, `directory/{a,b}` means those exact sibling paths. **Create** denotes a proposed file or target. All other file lists refer to the checkout. Proposed symbol names in procedures and pseudocode are contracts to implement, not APIs to look up.

## Current production status (2026-11-30)

Runtime baseline is `964068a`. WP23 Tasks 01–28 are committed in `7bc2aca`; the Task 28 five-scene engineering verifier passed at that checkpoint, while all five human reviews and the strict current-tree release gate remain pending. Later committed upgrades are `eea4828` character-pack import/persistence/general cels, `466af6f` multi-rig switching and physical depth, `5b8ce90` cel/face velocity-history invalidation, `0d622fa` deterministic atlas paging, and `964068a` morph/FFD deformation. The desktop app includes a native in-memory Character authoring window, per-rig face bindings select one active target/parts pair for framing, deform, cel publication and culling on the existing single face stream, and combat mappings resolve active-rig grip hands, reaction bones and contact capsules while global action timing remains shared.

Multi-rig combat mapping is committed locally. Its combined affected suites passed 932 tests with 1 ignored, including switched-rig export parity. Workspace Clippy and the workspace all-targets check passed. Rig-specific close-up cel lookup is verified and committed locally. The Itachi pack has measured switch parity and a passing width check on one knee. The current plan is to make animations. Per D-26, formal art and viewport review, five-scene approval, the production verifier and the full release gate are deferred until release sign-off is requested. Per-shot paging and Bezier easing are optional.

## Starting baseline (22 November 2026)

- Inspected main at `9d885f34f33bc7862341590f8c2bce4aac3d4eed`. E3 release certification belongs to `81415aa`. Two subsequent E4-a commits added and assembled the supplied character. The working tree also contained edits to `crates/anim_test_support/src/scenes/clip.rs` and `benchmarks/scenes/level3_walk_jump_landing/project.anim.json`. Preserve the live changes. The 120-frame, 24 fps project with its own trimmed images, original source, asset objects, trim table, pivot nodes and child artwork is the starting scene. Its keyed motion and foot-image swaps alone cannot prove IK. The five §44 scenarios still require separate evidence.
- `anim_project::SceneData` owns nodes, property tracks, emitters, springs, colliders, mechanic instances, bake records, camera tracks and editor metadata. Face data lives on ProjectDocument. SceneEvaluator::evaluate resolves immutable Arc snapshots at rational frame positions. Its events array owns a **whole frame** even when sampled at a subframe. Never send the entire array once per subtick. `anim_scene/src/hierarchy.rs` and character pose math both multiply row-major affine matrices by column vectors.
- `SimulationContext::build → initial → initial_state` constructs tick zero. `advance`, seek replay and export warm-up use `step_once`, which advances scheduled event cursor, emitters, particles and springs. `SimulationFrame` currently publishes particles and spring body translations. `extract_frame_with_camera` draws visible asset-bearing nodes; spring body translations replace node matrices. Neither this replacement nor scene z is a complete bone transform.
- `CharacterState` already has skeleton, local controls, chains, targets, root, locks and sockets. `solve_ik` dispatches four solvers; `solve_full_body` always returns Unsupported. FK computes parent × rest × control. The planar decomposition currently loses depth. `stabilize_contacts` applies XY errors as local translations up a chain. `anim_actions::contacts::contact_locks` can default a missing FK point to the origin. Reusing those behaviors blindly produces sliding or stretched limbs.
- `anim_character → anim_sim` exists for the blink checkpoint transfer in face/stage.rs. `anim_combat → anim_sim` is declared but has no executable src reference. `anim_camera → anim_sim` is real. These three cases need different integration. Preserve scene and commands below the solvers. Avoid a second simulation loop in a CLI or editor.
- Headless CLI constructs ExportJob, FaceOracle and CameraSampler. `execution.rs` samples the snapshot and authored camera, computes face framing, solves face, publishes the cel, extracts sim and render frames, applies face part deformation then cel replacement, renders, reads back and encodes. Audio is rendered in a separate **earlier** phase. A combat cue appended in the video loop will be silent. E3 binds +Z-authored camera to a -Z projection with an explicit flip; keep it exactly once.
- The ordered 2D pass uses a shared quad, sorted draw slots, a camera group, instance group and artwork atlas. draw_bones currently transforms face-part quads. It does not skin vertices. FaceCelBlend already carries CrossFade { frames: Rational }, but face_draw rejects it. Full/partial Replace, cull masks, L0 key checks and blink state are working contracts. ADRs 0030 through 0035 record the tested boundaries.
- MovementController has a real step and reset, and stateful trauma/smoothing. Some updates only set bookkeeping. Collision/occlusion currently refuse, dolly distance is static, and occlusion::resolved_position reconstructs offsets with unit constants. The choreography planner has four typed stubs. The winit App creates an empty document and requests another redraw on RedrawRequested; there is no viewport presentation there. A new editor panel alone cannot deliver preview.

## Execution sequence and dependency graph

Use task order 01–28 as a serial implementation schedule. The arrows below are input dependencies, not instructions to use concurrent writers. Commit coherent tested slices under the repository's normal process. Do not clean or stage someone else's working files. If HEAD has advanced, first compare the specific symbols and assertions in the task against the new code and record an already-satisfied task only with its tests.

```text
01 → 02 → 03 → 04 → 05 → 06 → 07 → 08 → 09
03 → 10; 06 + 10 → 11; 07 + 11 → 12 → 13; 08 + 12 → 14
08 → 15 → 16 → 17; 08 → 18 → 19
01 → 20; 07 + 20 → 21 → 22; 12 + 22 → 23
19 + 23 → 24 → 25; 24 → 26; 25 + 26 → 27
09 + 13 + 14 + 17 + 19 + 27 → 28
```

**Test convention.** Run all commands from the engine root in PowerShell. Each named new test is a specification to add in that task. When using a cargo test name filter, require a line with the exact test name and `ok`; zero matches is a failure. `cargo test --locked -p PACKAGE` includes the existing package tests. Expected assertions below are independent oracles. Avoid expected values computed by invoking the production function a second time. Use exact rational comparisons for time, exact integer/ID comparisons, 1e-8 world-unit tolerance for small analytic f64 examples and 1e-5 for f32 projections unless a task specifies another scale. Check unchanged legacy cases at their existing tolerances. Product evidence means a real saved input read by the normal executable.

```powershell
$env:CARGO_TARGET_DIR = 'D:\spare\anim_engine_target'
$env:TEMP = 'D:\spare\gate_tmp'
$env:TMP = $env:TEMP
$env:TMPDIR = $env:TEMP
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null
git status --short --branch
git rev-parse HEAD
cargo run --locked --bin wp00_gpu
```

Run the GPU probe before GPU suites and verify the selected NVIDIA discrete device and compute readback. The final release script uses Windows PowerShell 5.1. The separate fixture script uses ConvertFrom-Json -AsHashtable and needs PowerShell 7 or a tested port. Check the installed shells at execution time. Change Cargo.lock with Cargo only when a manifest changes, then use --locked again. A workspace warning ceiling, frozen shaders/layout oracles, dead export and crate-linkage registers exist. Measure departures, review them by name and remove stale entries when the gate calls them out. Do not raise a ceiling or bless a digest to silence a failure.

## 01. Record baseline and exercise the actual rig ✅ COMPLETED 2026-11-22

1. **Objective.** Establish the project, binary and numeric baseline for comparisons.
2. **Prerequisites.** Current checkout.
3. **Files.** Read `HANDOVER.md`, `docs/adr/0035_authored_camera_export.md`, `docs/production/level-3-capability-matrix.md`, `crates/anim_test_support/{src/scenes/clip.rs,tests/character_clip.rs}`, and `benchmarks/scenes/level3_walk_jump_landing/{project.anim.json,trim_table.json}`.
4. **Procedure.** Record `git diff --stat`, fingerprint both modified files and the fixture project (Get-FileHash). Run character_clip without the ignored regeneration test. Inspect the actual clip's frame keys and pivots before choosing contact intervals. Keep upstream FK-only behavior reproducible as a control.
5. **Reference implementation.** Capture a small image and raw decoded RGBA at rest, crouch, apex and landing using the existing export_pipeline harness and fixture path. Record the decoded format and command in the implementation evidence. Use frame 0, 71, 86 and 96 for the inspected 120-frame clip.
6. **Integration.** Use clip::build and its manifest assets. Reuse the source/trimmed art in the repo. Do not import Downloads again.
7. **Verification.** `cargo test --locked -p anim_test_support --test character_clip`; `cargo test --locked -p anim_headless --test export_pipeline`; `git diff --stat`.
8. **Expected result.** An auditable baseline or a named pre-existing failure. Existing tests cover one visible foot variant and builder/fixture equality.
9. **Complete when** The source of the reference images, working changes and any failing baseline assertion are accounted for.

**Evidence:** Baseline recorded in `D:\spare\e3_baseline_ref\BASELINE.md` with HEAD `9d885f3`. Pre-existing failure `committed_fixture_matches_the_builder` repaired via `regenerate_clip_fixture`. Fixture hash changed from `111BE911...469349C5` → `36CEC306...5CC4546`. Reference export: 120 frames @ 1920×1080 ProRes, adapter `DiscreteGpu: NVIDIA GeForce RTX 3050 A Laptop GPU`, `project_hash=a5104c4d...257ab4`, `output_hash=4e060824...b8b960`. Frame measurements: rest head y=114, apex head y=0 (apex clipping remains), landing y=148. Apex clipping open for Task 09 framing pass.

## 02. Break the body/combat dependency cycle ✅ COMPLETED 2026-11-22

1. **Objective.** Allow simulation to depend on the math crates while preserving the face stream ABI.
2. **Prerequisites.** 01.
3. **Files.** `crates/anim_project/src/schema/face_blink.rs`, `crates/anim_character/{Cargo.toml,src/face/stage.rs}`, `crates/anim_sim/src/state.rs`, `crates/anim_combat/{Cargo.toml,src/lib.rs}`, `Cargo.lock`.
4. **Procedure.** Move the existing FaceStreamState declaration, VERSION and verify_blink_stream implementation verbatim to face_blink next to blink_stream_signature. Update local imports. Keep `pub use anim_project::schema::face_blink::FaceStreamState` in sim::state. Point character::face::stage snapshot/restore at the moved type. Remove normal anim_sim dependencies from character and combat. Keep camera's dependency. Update stale module comments.
5. **Reference implementation.** Do not add serialization or change the signature algorithm, payload layout, checkpoint version or discriminant solely for this move. No ownership change to the running face solver.
6. **Integration.** Normal graph becomes sim → character and later sim → combat → character. Add those forward edges only in the first tasks that actually use them.
7. **Verification.** `cargo check --workspace --all-targets`; `cargo tree -p anim_character -e normal`; `cargo tree -p anim_combat -e normal`; `cargo test --locked -p anim_sim -p anim_character`.
8. **Expected result.** Neither normal dependency tree includes anim_sim. Face stream restore, corruption and hash tests retain their meanings.
9. **Complete when** Cargo resolves the graph and all pre-existing face checkpoints encode identically.

**Evidence:** Committed as `62f51eb`. `FaceStreamState`, `VERSION`, `verify_blink_stream` moved verbatim from `anim_sim::state` to `anim_project::schema::face_blink`; `anim_sim::state` re-exports via `pub use`. `anim_character::face::stage` now names the project type directly. `anim_character` and `anim_combat` Cargo.toml no longer list `anim_sim` under `[dependencies]`. `cargo tree -e normal` confirms zero `anim_sim` entries in both. New invariant tests `the_normal_dependency_graph_does_not_reach_anim_sim` in `anim_character/tests/face_stage.rs` and `anim_combat/tests/combat_truth.rs` fail when edge is planted back, pass after removal. `cargo test --locked -p anim_sim -p anim_character -p anim_combat -p anim_project`: 426 passed. Checkpoint bytes verified identical: 472 bytes, payload SHA `eeee333cf10d...`, canonical hash identical across move. Stale comments in `stage.rs` and `anim_combat/src/lib.rs` updated.

## 03. Save a versioned rig binding and validate it ✅ COMPLETED 2026-11-22

1. **Objective.** Define stable inputs using existing scene pivot nodes and their separate artwork children.
2. **Prerequisites.** 02.
3. **Files.** `crates/anim_project/src/{scene.rs,schema/mod.rs}`, create `crates/anim_project/src/schema/character.rs` and `crates/anim_project/tests/character_schema.rs`. Read `crates/anim_character/src/{schema.rs,types.rs,socket/mod.rs}`.
4. **Procedure.** Add optional omitted-empty `SceneData.characters: BTreeMap<NodeId, CharacterBinding>` keyed by the owner node. Initialize in SceneData::new. Use version 1, deny_unknown_fields, BTreeMaps. Use NodeId as wire bone identity, exact same UUID as runtime BoneId; socket/chain/rig ids use UUIDs, not positional indices. One owner has one rig instance. Persist bones (pivot node, parent, rest xy/rotation/depth, length, limit, deform), sockets (id, bone, local TRS, kind), bindings (art node → bone), chains (ordered bones, effector, solver settings, blend), target keys, ground contact spans and optional mechanic owner/phase binding. Mirror the four SolverKind variants and limits using project-owned wire types. Keep pose controls in existing node PropertyTracks. Persist positive unit conversion in the fixture only; solver is in world units.
5. **Reference implementation.** Validate one root, actual parent relationships, acyclic connected tree, member/effector adjacency, two links for TwoBone, unique effector for locked chain, all references including actual target nodes, no dual ownership by springs/other rigs. Finite positive articulated lengths, unit bone scales for v1 IK, invertible rests; allow ordinary art child scale. Keep keyed world targets separate from optional heel/toe effector-local anchors. Contact interval [start,end), explicit plane normal/distance, optional pin; overlapping spans for one effector invalid. Validate solver parameters at load, not per iteration.
6. **Integration.** Call new validator alongside authored_cameras in schema/mod.rs; use typed ProjectError::Validation with owner/field/id. Missing field round-trips using existing schema version rules.
7. **Verification.** `cargo test --locked -p anim_project --test character_schema`. Cases: valid nonconsecutive UUIDs, missing/cyclic bone, zero segment on active chain, duplicate ownership, reversed keys, bad solver params, wrong foot. Round-trip pre-feature saved document and compare canonical bytes.
8. **Expected result.** Old JSON omits characters. A malformed rig fails prior to runtime state or asset upload.
9. **Complete when** A saved two-link fixture can describe rotated root, off-center art, reachable target and a timed lock.

**Evidence:** Committed as `9e45bce`. New `crates/anim_project/src/schema/character.rs` (600+ lines) with `CharacterBinding`, `CharacterBone`, `IkChainSpec`, `IkTargetKey`, `ContactSpan`, `SocketSpec`, wire types for limits/solvers/sockets. `SceneData.characters: BTreeMap<NodeId, CharacterBinding>` added with `serde(default, skip_serializing_if = "BTreeMap::is_empty")`. Validator in `schema/mod.rs` enforces tree structure, positive lengths, solver params, foot-only contacts, non-overlapping spans, cross-character pivot uniqueness, no spring dual-ownership. Pre-feature documents round-trip byte-identically (field omitted when empty). 10 acceptance tests in `character_schema.rs`: all pass. Fixture test `valid_fixture_saves_and_loads` creates rotated root, off-center art, reachable target, timed lock and round-trips byte-identically.

## 04. Author bodies through commands ✅ COMPLETED 2026-11-23

1. **Objective.** Provide create/edit/remove operations through the document's single writer.
2. **Prerequisites.** 03.
3. **Files.** `crates/anim_commands/src/{command.rs,registry.rs,commands/mod.rs}`, create `crates/anim_commands/src/commands/character.rs` and `crates/anim_commands/tests/character_commands.rs`; use `crates/anim_commands/tests/camera_commands.rs` as harness.
4. **Procedure.** Model SetCharacterBinding after SetCamera with scene_id, owner and Option<binding>. Implement spec edit names SetBoneControl, SetIkTarget, SetIkFkBlend, SetContactLock, SetRootTransform, AddSocket, RemoveSocket. Edit a cloned candidate. Convert FK/root keys to existing pivot property writes. Target/blend/contact edits replace keyed records by exact position/stable id. Validate candidate document before commit. Reject conflicting bone deletion/reference use atomically.
5. **Reference implementation.** Return previous binding or exact previous property key (including None and original easing); for several writes use the existing transaction/inverse machinery. New commands must dispatch by JSON and return stable command names.
6. **Integration.** Reuse processor apply/dry_run/undo/redo and its existing revision/notifications; no direct editor storage mutation.
7. **Verification.** `cargo test --locked -p anim_commands --test character_commands`; dispatch each command through registry, compare before/undo and after/redo excluding expected revision metadata. Failed removal of a referenced socket must leave document and both history depths unchanged.
8. **Expected result.** A script can author the complete small leg fixture and reopen it.
9. **Complete when** Every persistent edit affecting this feature has an inverse that restores the actual previous value.

**Evidence:** Committed as `1138bdd`. 9 commands dispatch by JSON through the registry with `deny_unknown_fields` payloads: `set_character_binding`, `set_bone_control`, `set_ik_target`, `remove_ik_target`, `set_ik_fk_blend`, `set_contact_lock`, `set_root_transform`, `add_socket`, `remove_socket`. `SetCharacterBinding` validates atomically; `None` removes the binding (fixing the nil-rig-id bug). Target edits replace by exact frame position and maintain strict ordering; adding a key returns `RemoveIkTarget`, replacing returns the old key. Socket inverses are exact mirrors; `RemoveSocket` refuses referenced sockets. `From<anim_project::ProjectError>` added to `CommandError`. Verification: `cargo test --locked -p anim_commands --test character_commands` = 9 passed, 0 failed. Failing-test-first evidence recorded: 3 originally failing tests reproduced and root-caused (nil binding insertion on removal; wrong inverse variants) before the fix.

## 05. Implement the pure full-body solve ✅ COMPLETED 2026-11-23

1. **Objective.** Resolve a complete bounded local/world pose with sockets.
2. **Prerequisites.** 03, 04.
3. **Files.** `crates/anim_character/src/{ik/mod.rs,ik/switch.rs,pose/mod.rs,motion/mod.rs,types.rs,error.rs}`, `crates/anim_character/tests/{ik_stubs.rs,ik_truth.rs}`. Reuse `crates/anim_character/src/socket/mod.rs`.
4. **Procedure.** Keep solve_full_body signature. Clone current_pose. For each chain in BTreeMap order aggregate simultaneous authored positive target weights into a weighted centroid and shortest-arc orientation about the first target; use effective alpha = chain.blend × min(1,sum(weights)). Reject negative/nonfinite weights, skip weight zero. Active pin overrides that effector target at full blend. Transform world target by inverse owner root before calling solve_ik; FK world inside that solver is rig-local. Run solve_ik on scratch, blend_ik_fk from input pose, project limits, and compute actual FK residuals. Use terminal orientation on the effector as a separate local rotation after parent solution. Keep best finite iterate for a bounded nonconverged solution with diagnostic; propagate structural/NaN errors.
5. **Reference implementation.** FK depth = parent.depth + rest.depth + local.depth; final world = owner_root × rig_world, depth includes owner once. Fill ResolvedCharacter {skeleton_id: skeleton.rig_id(), pose, world_pose, root_transform, contacts, sockets, frame:at, diagnostics}. Resolve sockets on final world. Before law-of-cosines clamp, validate epsilon-adjusted max≥min for tiny segments. Initialize identity control deltas for missing locals; assigning rest to local would double rest.
6. **Integration.** Call existing individual solvers, preserving their inner limit enforcement. Keep solve transactional for caller. Task 06 adds pelvis stabilization.
7. **Verification.** `cargo test --locked -p anim_character --test ik_truth`; `cargo test --locked -p anim_character --test ik_stubs`. Replace Unsupported test with rest-FK result and malformed-chain typed refusal. Two unit segments + target (1,1), rotated/translated owner, both pole signs, blend 0/1 and intermediate, duplicate weights, nested socket depth, unreachable finite diagnostics.
8. **Expected result.** Endpoint hits a reachable target, weights and limits affect the measured result, original state stays identical.
9. **Complete when** All four SolverKind choices run through the public dispatcher; result sockets reflect the solved pose.

**Evidence:** Committed as `940b448`. `solve_full_body` resolves a bounded local/world pose instead of returning Unsupported. Chains in BTreeMap order aggregate weighted targets into a centroid + shortest-arc orientation; alpha = chain.blend × min(1,sum(weights)); active contact pin overrides at full blend. World→rig-local via inverse owner root; all four SolverKind variants run through `solve_ik`. solve on scratch, blend_ik_fk, terminal effector orientation, measured FK residuals, finite diagnostics for diverging/unreachable. Final world = owner_root × rig_world with owner depth once; sockets resolved on final world. Verification: `ik_truth` 16 passed, `ik_stubs` 2 passed, full `anim_character` + `anim_commands` = 295 passed.

## 06. Implement stance, sole offsets and pelvis stabilization ✅ COMPLETED 2026-11-23

**Evidence (task 06):** Committed as d8dcb85. GroundPlane + GroundContact with normalized planes, persistent pins, exact Frame / Manual release (named Condition refused), bounded pelvis stabilization (no ancestor stretching). ground_contact 11 tests pass, anim_character + anim_actions 285 pass.

1. **Objective.** Keep the contact point on the ground as the owner translates.
2. **Prerequisites.** 05.
3. **Files.** `crates/anim_character/src/{motion/mod.rs,ik/mod.rs,types.rs}`, `crates/anim_actions/src/contacts.rs`, create `crates/anim_character/tests/ground_contact.rs`.
4. **Procedure.** Represent each active ground constraint with explicit chain, local sole offset, orientation at contact, acquisition pin and release. Normalize the authored plane at validation. At acquisition compute sole = ankleWorld × localAnchor; pin = sole − n*(dot(n,sole)−distance). Keep pin until release. To solve IK target ankle = pin − rotate(world foot orientation,soleOffset). For a heel-to-toe roll, end one span and acquire the other at authored time. On swing or jump release before solving; no projection in flight. Manual explicit pins override projected pins.
5. **Reference implementation.** For stabilization replace ancestor stretching with bounded pelvis translation and re-solve. In owner-local space, for each locked leg compute hip→ankle excess beyond reachable annulus; propose hip displacement toward target by excess (away when too close). Average in stable id order, cap total correction by authored pelvis limit, then solve locked chains again. Keep iterate with smallest maximum sole residual; stop at existing tolerance/iteration cap. Hold authored root motion separately. Report residuals and conflicts for impossible two-foot spans. Keep LockRelease::Frame exact, Manual explicit, unsupported named Condition rejected during binding until mapped to an actual authored event. Ensure missing FK names in runtime contact proposals produce an error, never ground at origin.
6. **Integration.** Bake-phase contact inputs must resolve to authored stable rig IDs; use WP20 phase windows as triggers, not per-tick rebakes. Rig-specific anchor coordinates come from measured soles in trim coordinates.
7. **Verification.** `cargo test --locked -p anim_character --test ground_contact`; `cargo test --locked -p anim_actions`. Move owner 0.2 units over two reachable unit links; assert sole stays within solver tolerance for every tick, link lengths unchanged. Include two incompatible pins, mirrored pole, inclined plane, offset heel, explicit subframe release and zero active locks.
8. **Expected result.** A planted sole stays fixed despite root travel and the same foot clears ground after release.
9. **Complete when** Removing pin persistence or reapplying ancestor translations makes the tests fail.

**Evidence:** Committed as `d8dcb85`. Added `GroundPlane` (normalized unit normal + signed distance, `project()`), `GroundContact` (bone, sole offset, orientation, persistent acquired pin, release condition). `acquire()` computes `sole = ankle + rotate(orientation, sole_offset)` and projects; `ankle_target()` inverts the offset; Frame release exact, Manual explicit, named Condition refused. `stabilize_contacts` rewritten: replaces ancestor stretching with bounded pelvis translation (averaged, capped) and keeps the smallest-residual iterate — only the root moves, link lengths unchanged. Verification: `ground_contact` 11 passed; `anim_character` + `anim_actions` 285 passed. Plant tests: re-acquiring pin would slide the sole; applying translation to hip/ankle would stretch links.

## 07. Run the solver at canonical simulation ticks and checkpoint it ✅ COMPLETED 2026-11-23

1. **Objective.** Give preview, seek, determinism runner and export the same solved state, including initial frame.
2. **Prerequisites.** 02–06.
3. **Files.** `crates/anim_sim/{Cargo.toml,src/state.rs,src/step.rs,src/checkpoint.rs,src/seek.rs,src/clock.rs,src/error.rs,src/stages/mod.rs}`, create `crates/anim_sim/src/stages/character.rs` and `crates/anim_sim/tests/character_replay.rs`; `crates/anim_sim/src/events.rs` (input-version contract), `Cargo.lock`. Read `crates/anim_core/src/sim_config.rs` for shared settings.
4. **Procedure.** Add sim → character. Compile immutable runtime Skeleton, chains and socket registries once per SimulationContext revision. From SceneEvaluator snapshot get owner world and pivot world. Local control = inverse(rest) × inverse(parentWorld) × pivotWorld, where first pivot parent is owner. Sole owners, pivot nodes and artwork children must be distinct. Use character matrix helpers, finite inverses and unit-scale skeleton checks; art child may be nonuniform. Sample enabled mechanic instances and anchored BakeRecord only once per logical channel; keys already applied to scene tracks are authoritative. An explicit root motion curve without node keys samples RootKey.time in project seconds, using enclosing keys and linear interpolation. Disallow double ownership rather than adding both displacements.
5. **Reference implementation.** At t=0 evaluate once in initial_state. For state at k stepping to k+1: compute next rig inputs at (k+1)/N frames exactly using clock.time_of_tick and frame_rate.frame_containing; process releases then acquisitions, then solve. Stage new values before mutating canonical state, including event cursors and spring/particle state if later stages can fail. Use scratch/swap for feature scenes first, keep old fast path for empty scenes. Derive thin PartialEq packets with local/world matrices, sockets, pins, diagnostics and node bindings, leaving compiled skeleton out. Persist all causal state and any current output required by extract_frame on an exact checkpoint hit. Encode optional tagged/versioned length-prefixed block only when present in checkpoint::encode_state; order IDs, encode finite float bits and exact rationals. Include capture/verify/restore, revision-scoped cache invalidation; enforce supported block version. Keep legacy state hash bytes. Correct advance/seek frame-capture boundary checks to test the tick actually captured after stepping.
6. **Integration.** Expose immutable results via SimulationFrame (not by mutating authored SceneSnapshot). Consumers needing scene+sim use a pair. Ensure exact-checkpoint seek does not depend on a previously warmed in-memory cache.
7. **Verification.** `cargo check -p anim_sim`; `cargo test --locked -p anim_sim --test character_replay`; `cargo test --locked -p anim_headless --test determinism`. Use N=4; first lock at frame 1+1/2 is tick 6. Compare cold forward, warm-up, seek-from-zero, seek-to-checkpoint and seek-one-after. Corrupt one pin bit, verify refusal/replay. Perturb target and require different character hash. Compare no-rig bytes against existing G4 oracles.
8. **Expected result.** At tick 6 all entry points see the same pin/pose, and frame 0 already has a drawable pose.
9. **Complete when** Restore reproduces the current frame without one extra solve or hidden mutable driver state.

**Evidence:** Committed as `252c73f`. sim→character dep added (cycle-free). `CompiledCharacter` built once from saved `CharacterBinding`; `step_once` solves at the exact tick frame and stores a thin `CharacterFrame` packet; `initial_state` solves at tick 0. Checkpoint payload has a gated 0xF2 character block (no-rig = zero bytes, legacy G4 digests unchanged), deterministic and corruption-detectable. `cargo test --locked -p anim_sim` = 55 passed (6 new character_replay tests). Headless determinism pin `56b867728e31809b...` unchanged.

## 08. Publish rigid bone transforms to artwork and face framing ✅ COMPLETED 2026-11-23

1. **Objective.** Make solved movement visible in existing production textured quads.
2. **Prerequisites.** 07.
3. **Files.** `crates/anim_render/src/{draw_list.rs,draw_bones.rs}`, `crates/anim_export/src/execution.rs`, `crates/anim_render/tests/extract_pipeline_truth.rs`, `crates/anim_headless/tests/export_pipeline.rs`.
4. **Procedure.** For every bound artwork child compute its authored pivot-relative transform from the same snapshot. Compose solvedPivotWorld × inverse(authoredPivotWorld) × authoredArtWorld. Replace the XY part in the current draw transform prior to view-depth computation/sort; retain evaluated z mapping from scene_node_transform, apply authored bone depth delta once. Skip hidden variants through the existing visibility filter. Refuse duplicate spring/rig drivers. Use previous successfully submitted final transform for motion history; cuts invalidate it. For face framing, use the exact same world lookup for the target bound to a head.
5. **Reference implementation.** Identity oracle: solvedPivot==authoredPivot implies child transform unchanged. Translation-only substitution loses rest rotation and trimmed cell offsets; keep full affine. Hoist the lookup into one function for bounds, framing and extraction.
6. **Integration.** This is rigid attachment for pivot/art pairs. A vertex mesh uses task 16 instead. Existing headless renderer.render_scene, readback and encoder stay the verifying path.
7. **Verification.** `cargo test --locked -p anim_render --test extract_pipeline_truth`; `cargo test --locked -p anim_headless --test export_pipeline`. Fixture: non-centered colored toe marker on rotated shin, static prop beside it. Change only world IK target. Decode export and assert marker moves into specified pixel region, prop pixels remain fixed.
8. **Expected result.** The same PNG follows the solved joint; face target bounds follow a solved head.
9. **Complete when** Removing the sim pose lookup fails the decoded output assertion.

**Evidence:** Committed as `77db7ec` (foundation was `a1c4c69`). The solve now reaches pixels on the restored RTX 3050 A (`DiscreteGpu` rank 0, Vulkan); the workspace is green at 1453 tests including the two previously red golden tests. `CharacterFrame` carries `world_affines` (rotation, sx, sy, tx, ty, depth per bone) in the gated 0xF2 checkpoint block; `SimulationFrame` carries the solved packets. `draw_bones.rs` provides `rigid_attachment()` (solvedPivot × inverse(authoredPivot) × authoredArt, full affine, identity oracle, non-invertible pivot refused), `character_affine_to_mat4()` and `apply_character_attachments()` (per-item substitution, dual-ownership refusal, unbound props untouched). `execution.rs` applies attachments after `extract_frame_with_camera` and before the face deform/cel chain so depth/z is retained. New decoded-pixel acceptance test `crates/anim_headless/tests/rig_pixel.rs`: a two-phase rig where only the IK target changes; the bound cyan marker moves with the solved joint while the magenta prop stays fixed. Plant proof: disabling the sim pose lookup (`if false && …`) leaves the marker identical in both phases (23.5 vs 23.5) and fails the assertion — the complete-when evidence. `cargo test --locked --workspace` = 1453 passed, 0 failed.

## 09. Convert the existing locomotion project to a contact acceptance scene ✅ ACCEPTANCE COMPLETE 2026-11-24 (committed `3c16ed3`; release-gate certification pending)

1. **Objective.** Make the supplied rig exercise the production solver through walk, run, takeoff, flight and landing.
2. **Prerequisites.** 08.
3. **Files.** `crates/anim_test_support/src/scenes/clip.rs`, `crates/anim_test_support/tests/character_clip.rs`, `benchmarks/scenes/level3_walk_jump_landing/project.anim.json`; create `benchmarks/scenes/level3_walk_jump_landing/manifest.json`; `docs/production/level-3-capability-matrix.md`.
4. **Procedure.** Build characters from RIG_STACK, node_slot and art_slot; derive segment lengths from consecutive pivots in world units. Keep RIG_STACK draw order, CLIP_SCALE/QUAD_EXTENT_WORLD, rotation sign and trim offsets. Separate decorative panels from articulated bones. Measure ankle→sole offsets from heel/toe art relative to ankle pivot. Foot visibility windows choose pictures; author separate stance intervals confirmed against FK/render. Preserve a baseline clip for comparison in the test. Include a short run phase with flight between footfalls; extend duration/keys/tests if 120 frames cannot cover all beats. Add mechanic instances/valid bakes and link their phases to stance spans. During airborne frames both locks must be inactive.
5. **Reference implementation.** Per-tick trace: owner, near/far contact id, requested pin, achieved sole, max residual, ankle angles, active variant, action phase. Assert lateral slide under 1 projected pixel at original 1080p shot throughout feasible stance; height above ground positive during flight in the declared plane convention. Test landing compression followed by recovery.
6. **Integration.** Use clip::write_fixture via its ignored regeneration test. Preserve original PNGs; include measured counts from SceneData::counts and describe semantics independently in manifest. Keep status provisional pending task 28.
7. **Verification.** `cargo test --locked -p anim_test_support --test character_clip regenerate_clip_fixture -- --ignored`; `cargo test --locked -p anim_test_support --test character_clip`; review git diff for only expected generated changes. Test removing one lock, moving one target and removing one leg binding separately.
8. **Expected result.** Builder reproduces committed artifacts, animation travels, pixels and trace distinguish grounded from airborne intervals.
9. **Complete when** A reviewer can point to an exact planted, passing, running, airborne, touchdown and recovered frame.

**Evidence (committed as `3c16ed3`; not release-gate certified):**
- 15 articulated bones and 26 artwork bindings; decorative panels bind to their nearest articulated ancestor and alternate foot pictures bind to the base foot.
- Segment lengths point from each bone head to its child joint. Ten half-open contact spans (five heel, five toe) use offsets measured from the bottommost opaque sole pixels; 384 frame/subframe airborne targets are sampled at four canonical ticks per frame.
- Runtime contacts acquire a world pin at span start, persist it through `[start,end)`, and release exactly at the end. Reach-aware pelvis correction is bounded at 1.0 world unit; setting the limit to zero breaks the landing contact. The public `stabilize_contacts` API now enforces a cumulative pelvis budget and re-solves inferred two-bone contact chains.
- Every span has a real Walk bake with non-empty keys/contact proposals. An independent re-bake reproduces the stored digest, keys, root motion and exact Contact-phase coverage.
- `character_acceptance`: 9/9 pass. The 480-tick trace measured maximum stance residual `0.000108 px`, minimum flight clearance `2.281350 px`, and landing pelvis `0.761673 → 0.100000 → 0.001274` at frames 96/104/118.
- Exact review frames are 2 planted, 15 passing, 30 running, 86 airborne, 96 touchdown and 118 recovered. The production export verifies 120 decoded frames at 24 fps, all six review frames, byte-exact frame-86 range mapping, and a pixel change when the near-foot binding is removed.
- Removing one contact span changes exactly that pin, moving one airborne target moves the solved foot, removing one leg binding leaves its art authored, and the zero-correction plant fails independently.
- Regression suites: `ground_contact` 12, `ik_truth` 16, `character_commands` 10, `character_schema` 13, `character_replay` 6, `combat_replay` 13 and `skin_reference` 8 — all pass. `character_clip` is 5 passed / 1 ignored regeneration test; the Task 09 decoded-pixel export test passes.
- Workspace `cargo check --locked --workspace --all-targets` passes; full workspace tests reported 1501 passed / 0 failed / 3 ignored at acceptance. Task 09-owned files are format-clean; workspace `cargo fmt --all -- --check` still reported 25 inherited combat/skinning/render files at acceptance (the whole workspace is format-clean at `de65d5b`). Forced workspace Clippy exits 0 with 16 warning lines, below the 44-warning release ceiling. Dead surface measured 2817 / 1327 / 1398 / 92 at acceptance (identity holds); at `de65d5b` it is 2828 / 1332 / 1405 / 91. The weak-assertion register is 71 across 12 crates at or below every ceiling, and `tools/verify_release.ps1 -SelfTest` passes. Committed as `3c16ed3`; no release gate has certified it.

## 10. Persist authored choreography and attachments ✅ COMPLETED 2026-11-24 (committed `de65d5b`; release-gate certification pending)

1. **Objective.** Create an optional, versioned scene-owned CombatData with complete operands.
2. **Prerequisites.** 03.
3. **Files.** `crates/anim_project/src/{scene.rs,schema/mod.rs}`, create `crates/anim_project/src/schema/combat.rs`; `crates/anim_commands/src/{command.rs,registry.rs,commands/combat.rs}`; read `crates/anim_combat/src/types.rs`.
4. **Procedure.** Use UUID-keyed BTreeMaps for participants(owner node + rig), weapons(entity node, owner, tip local offset, anchor socket, capsules, trail), grips, action records, shared contact markers, timing links, authored free trajectories and reaction envelopes. Persist the existing combat record field semantics, excluding runtime flags like events_emitted. Direction, impulse, recovery duration and bone-angle envelope must be explicit for corresponding reaction kinds. Arcs/trajectories reference time-keyed planar position/angle samples. Include optional second hand effector, accepted root corrections and typed body capsules attached to bones. Contact cue ids reference existing EventDefinition templates; combat is the sole scheduler of its marker occurrence. Preserve unrelated explicit event times.
5. **Reference implementation.** Wire types use project-owned arrays and IDs; domain adapter converts once on load (same UUID bytes). Omit empty section; version 1. Reject unknown members, reference cycles, mismatched grip.weapon, missing sockets/tips, negative radii, overlapping exclusive actions, invalid transitions and contradictory timing links. Validate entire replacement in `set_combat_sequence` command plus atomic replacement/removal of registries via `set_combat_data`.
6. **Integration.** Validate in schema::validate_document; registry and exact inverse through CommandProcessor; keep project free of anim_combat imports.
7. **Verification.** `cargo test --locked --workspace` (all green); `cargo test --locked -p anim_commands` (all green).
8. **Expected result.** A saved sequence unambiguously identifies the two actors, props, times, positions and visual/cue assets.
9. **Complete when** Reopening reconstructs all operands without global registries or fabricated defaults.

**Evidence (committed as `de65d5b`; not release-gate certified):**
- `crates/anim_project/src/schema/combat.rs` now carries weapon ownership/tips, arc samples, trajectories, body capsules, off-hand anchors, reaction motion/recovery and correction limits. Validation resolves rig sockets/bones/event templates, action arcs/trajectories/contacts, exclusive overlaps, transitions, cycles and contradictory effective starts; unsupported empty versions are refused.
- `crates/anim_commands/src/commands/combat.rs` validates the complete candidate section before every mutation, enforces sequence identity and preserves exact inverses. `registry.rs` dispatches all eleven combat command tags.
- `crates/anim_combat/src/wire.rs` provides the project-to-domain adapter used by simulation compile; domain types now retain every saved operand and reset runtime-only emission flags.
- Acceptance tests: `combat_schema` 10/10, `combat_commands` 5/5 and `wire_adapter` 2/2. Existing `anim_combat` 42 unit tests plus the truth suite (11 tests at Task 10, 23 after the Task 11 repair), `combat_replay` 13/13 and both headless combat-cue export tests pass.
- Final pre-commit verification: workspace tests 1518 passed / 0 failed / 3 ignored; forced Clippy 16 warning lines against ceiling 44; dead surface 2826 / 1332 / 1402 / 92; release-gate SelfTest passes. Committed as `de65d5b`; no release gate has certified it. Current committed-tree measurements: workspace 1530 passed / 0 failed / 3 ignored across 125 suites; dead surface 2828 / 1332 / 1405 / 91.

## 11. Compile action timing and exact occurrence identities ✅ COMPLETED 2026-11-24 (committed `de65d5b`; release-gate certification pending)

1. **Objective.** Make frame windows, trigger events and timing links predictable for seek and subframe sampling.
2. **Prerequisites.** 06, 10.
3. **Files.** `crates/anim_combat/src/{types.rs,combat/mod.rs,combat/ordering.rs,combat/paired_tracks.rs,weapon/actions.rs,error.rs}`, `crates/anim_combat/tests/combat_truth.rs`; create `crates/anim_combat/src/combat/timeline.rs`.
4. **Procedure.** Compile validated actions once. Call apply_timing_links to detect cycles, then traverse DAG in topological order, id-sorted ready set. effectiveStart(target)=effectiveStart(source)+offset (rational frame units). Multiple incoming requirements must agree. Use valid_transition table per weapon in effective-time order. Distinguish active [start,start+duration) intervals from once-only entry, release and reaction triggers; zero-duration marker triggers once. Provide a new rich per-interval event API with source action/participant/weapon/marker/cue definition and exact FramePos. Keep the current per-frame build_frame_events contract for callers that need window occupancy, repair lossy f64 membership/hash with a versioned change.
5. **Reference implementation.** Trigger ownership: initial tick includes time 0; for k>0 take (time(k−1), time(k)]. ID = truncated domain_hash over fixed-size sequence/participant/action/marker UUID bytes + event role + canonical numerator/denominator at authored onset. Use length-prefix for variable-size fields. No per-output-frame float bits. Sort internal triggers by (authored time,participant,action,role ordinal,marker id). Map to actual participant.entity and preserve id through adapters.
6. **Integration.** Give step_weapon_state a new typed record-aware entry point supplying IDs and prior state. Keep or deprecate insufficient signatures with an explicit error for legacy callers; use new API exclusively in runtime. Change stub tests only when their replacement behavior is exercised.
7. **Verification.** `cargo test --locked -p anim_combat --test combat_truth`; `cargo test --locked -p anim_combat --lib`. Chain C→B→A with IDs in reverse order, diamond conflict, simultaneous block and clash, 3-tick window, tick zero, shuffled authoring, two very close rationals indistinguishable as f64.
8. **Expected result.** Three active ticks produce exactly one entry cue. Linked actions acquire exact expected starts regardless of map ordering.
9. **Complete when** A mutant using window-membership as trigger or participant UUID as node address fails.

**Evidence:** `crates/anim_combat/src/combat/timeline.rs` implements `CompiledTimeline::compile` (v4) that:
- Runs the real timing-link DFS (cycles refused) and then Kahn propagation with an id-sorted ready set in exact rational **frame units**; contradictory incoming links return `ConflictingEffectiveStart`.
- Builds half-open `[start, start+duration)` intervals and once-only `Entry`/`Release`/`Reaction`/`Contact` triggers. Each trigger carries sequence, action, participant, weapon, action kind, marker, reaction kind and authored cue ids plus a derived `EventOccurrenceId` (fixed UUID bytes + role + canonical onset numerator/denominator; no per-frame float bits).
- Sorts triggers by `(at, participant, action, role ordinal, marker)` and intervals by `(start, participant, weapon, action)`; enforces the `valid_transition` table per `(participant, weapon)` in effective-time order.
- `build_frame_events` keeps per-frame window occupancy but now uses exact rational membership, a stable authored-onset id and an explicit participant→entity map for `source_id`.
- `step_weapon_state_recorded` + `WeaponStepState` consume Entry/Release triggers, enforce `valid_transition`, emit the trigger's own occurrence id with the bound entity as source, and keep legacy `step_weapon_state` a typed `Unsupported`.
- Measured: `cargo test -p anim_combat` 67 passed / 0 failed (42 lib + 23 `combat_truth` + 2 `wire_adapter`); `cargo test -p anim_sim --test combat_replay` 13 passed / 0 failed.
- Plants: replacing the once-only Entry with window membership failed `three_active_ticks_emit_exactly_one_entry_trigger` (1 entry at frame 1, expected 0); using the participant UUID as `source_id` failed `frame_event_source_is_the_bound_entity_not_the_participant_uuid` (`NodeId(d000…0001)` vs `NodeId(e000…0042)`).

## 12. Connect attachments, reactions and combat state to simulation ✅ COMPLETED

1. **Objective.** Publish posed participants and props on the same tick as their actions.
2. **Prerequisites.** 07, 10, 11.
3. **Files.** `crates/anim_sim/{Cargo.toml,src/stages/mod.rs,src/state.rs,src/checkpoint.rs,src/step.rs,src/events.rs}`, create `crates/anim_sim/src/stages/combat.rs` and `crates/anim_sim/tests/combat_replay.rs`; `crates/anim_combat/src/{weapon/attachment.rs,combat/reactions.rs,combat/anti_penetration.rs,combat/root_align.rs,combat/manual_override.rs}`, `tools/unlinked_crates_allowed.txt`, `Cargo.lock`.
4. **Procedure.** Add sim → combat. At tick k compile active actions/reaction offsets from T11. Apply accepted root overrides and authored reaction deltas before T07's body solve. Resolve dominant hand socket from final character, call resolve_weapon_attachment using real registries. For blended attachments take the authored free/trajectory pose at blend start, interpolate translation/depth/scale and shortest angle to attached transform. For detached evaluate trajectory at k. For second hand project actual prop anchor as a secondary IK target, solve only off-hand chain once, refresh sockets, keep dominant hand fixed. Manual pose overrides win by authored field; do not apply an automatic proposal twice.
5. **Reference implementation.** For Hit/Block, animate authored bone-angle offsets with weight=intensity×clamped envelope. For Dodge/Knockback, consume typed direction/displacement or impulse/duration from T10; use exact action-relative time and bounded recovery. Compute tip and capsule endpoints by transform, use check_anti_penetration on world coordinates. Use unit/uniform simulation scale for capsule radii in v1. Log depth and separation direction; zero-distance fallback axis from stable capsule orientation. Auto-separation only when saved auto_resolve enables it, bounded by saved distance/pass caps, manual pins protected. Rerun affected participants and attachments after accepted corrections. Never mutate project data in step.
6. **Integration.** Store current prop pose/tip, reaction/recovery, active IDs and bounded trail history in optional checkpoint block following T07. Extend SimulationFrame and T08 lookup for weapon nodes. Remove combat allowlist entry with the live edge. Version SIMULATION_INPUT_VERSION if compiled schedule changes; distinguish envelope rejection from inactive-scene state-byte stability.
7. **Verification.** `cargo check -p anim_sim`; `cargo test --locked -p anim_sim --test combat_replay`. Test a rotated socket with nonzero local offset, detached non-origin start blending across ±π, visible reaction then recovery, contact through seek, distinct participant IDs. Disable auto-correction and assert roots identical.
8. **Expected result.** Frame and checkpoint restore contain identical participant, weapon and reaction state.
9. **Complete when** Unlinking attachment or reaction from step_once fails the product-path test.

The simulation compiles the saved scene into typed action intervals and resolves
combat at the state's exact tick, including tick zero. Trajectory keys are
absolute project positions. Authored action and contact durations and
timing-link offsets are exact rational frame units; reaction hold, recovery and
correction windows remain rational seconds. A draw uses its effective action
start as the free-pose sample. An explicit blend samples its saved start, and a
manual root or prop pose takes precedence.
Capsules require positive uniform world scale. The off-hand solve uses the
prop's second anchor and protects dominant sockets and planted contacts.

Combat state is appended to checkpoints only for combat scenes. The checkpoint
input envelope uses version 5 and the compiled combat timeline uses version 4.
The shared render extractor uses the resolved prop affine and retains its
authored painter layer. Contact cue dispatch and trail drawing are Tasks 13
and 14.

Verification: `cargo check -p anim_sim` passed. All thirteen tests in
`cargo test --locked -p anim_sim --test combat_replay` passed. The renderer
extraction test `combat_prop_uses_solved_transform_and_keeps_scene_layer`
passed. Disconnecting the attachment output and bypassing the reaction bone
offset each caused a separate numeric failure in the fixed-step test. The
Task 13 export fixture authored its action and contact durations in seconds
under the old contract; it now authors 6 and 2 frames, the same real time at
24 fps, so the frame-3.5 marker still has exactly one owning action.

## 13. Route authored contact cues into audio and effects ✅ COMPLETED

1. **Objective.** Deliver one audible/visible cue per authored contact in full and partial exports.
2. **Prerequisites.** 11, 12.
3. **Files.** `crates/anim_sim/src/{events.rs,stages/combat.rs}`, `crates/anim_scene/src/events.rs`, `crates/anim_export/src/execution.rs`, `crates/anim_headless/tests/export_pipeline.rs`, `crates/anim_sim/src/{particles.rs,steps/vfx_step.rs}`.
4. **Procedure.** Expose deterministic compiled trigger data from SimulationContext. Adapt cue definition asset/parameters to the same AudioCue shape composed by audio_cues_before; merge/deduplicate by stable occurrence id before offline mixing, preserving cues that start before range.start but overlap. Extend schedule compilation for effect cue events with exact ceil(t×tickRate) and real emitter ID. Use the existing emission path once; if an impact effect is attached to a prop, resolve its origin from the T12 posed point for this tick before emission. Keep effective time for audio at authored sample, even between ticks. Merge/sort once before dispatch. Preserve non-combat schedule order.
5. **Reference implementation.** At 24 fps / 48 kHz a marker at frame 3.5 starts at PCM sample 7000. Cue lasting 3000 samples is still audible at start of frame 4 (offset 1000 into cue). Author a distinctive stereo impulse pattern spanning this boundary. Verify exactly one impact sprite and one audio onset.
6. **Integration.** Feed video events from T11 and offline audio from the same compiled trigger list. Reorder only affected feature-scene staging if current emitters consume pre-solve positions. Keep original step ordering for legacy scenes.
7. **Verification.** `cargo test --locked -p anim_headless --test export_pipeline combat_cue`; `cargo test --locked -p anim_sim --test combat_replay`. Add `combat_cue_overlaps_subrange` and a missing cue asset case. Compare decoded PCM exactly for a lossless audio codec.
8. **Expected result.** Source timing and visual impact correlate at the authored contact across repeated/partial exports.
9. **Complete when** Removing cue-to-mixer or cue-to-emitter connection independently causes an assertion failure.

The compiled timeline emits one onset for each cue-bearing contact. The
simulation schedule derives role-specific occurrence IDs, replacing an
explicit occurrence of the same cue definition at the exact marker time.
Other authored times keep their original sequence numbers. Contact audio uses
the authored subframe, optional `gain` and `duration_samples` in the cue
template, and source exhaustion. Contact effects use the ceiling tick and
reuse particle spawning after the destination tick's pose is solved.
An emitter parented to the attacking prop uses the marker's prop-local point.
The timeline compilation version is 4 and the simulation input version is 5.

Verification: `cargo test --locked -p anim_headless --test export_pipeline combat_cue`
confirmed exact stereo PCM from sample 7000, one impact sprite, matching full and
partial exports, and refusal of a missing asset (2/2 passed). The full
`export_pipeline` suite measured 30 passed / 0 failed / 1 ignored after the
frame-unit fixture migration. The replay suite confirmed tick-zero and
between-tick contacts, no duplicate arrivals, and seek/warm-up parity.
Disconnecting the mixer input failed PCM comparison at sample 6000.
Disconnecting effect dispatch left zero particles at impact.

## 14. Draw the prop trail in the existing sorted scene ✅ COMPLETED 2026-11-24 (initial path committed `de65d5b`; checkpoint-policy repair committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Make the trail follow the evaluated tip including subframe motion.
2. **Prerequisites.** 08, 12.
3. **Files.** `crates/anim_combat/src/weapon/trail.rs`, `crates/anim_sim/src/{state.rs,stages/combat.rs,checkpoint.rs}`, `crates/anim_render/src/{draw_list.rs,device.rs,passes/ordered_2d.rs,passes/mod.rs}`, `crates/anim_vfx/src/stylized/sword_trail.rs`, `crates/anim_headless/tests/export_pipeline.rs`.
4. **Procedure.** Append one scene-space tip sample per fixed tick while enabled. Bound deque by authored max_points and age. Clear on discontinuity/detach policy specified in scene, skip coincident positions. Fix sample_trail's frame_pos_to_f64 dt (currently frame units despite its comment) with a rate-aware path using FrameRate::time_of, reject decreasing times; match legacy API via explicit unit policy. Validate width >0 and consistent clamp bounds. For each point pair make ribbon vertices p±0.5*width*unitPerp(tangent); skip zero-length tangents, join with bounded bevels. Stable index order; fade opacity by authored age. Reuse sword_trail tessellation if it implements that geometry from samples.
5. **Reference implementation.** Publish geometry with explicit draw key (weapon entity, reserved draw_index) on the prop's painter layer. Allocate/bind actual per-frame vertex/index buffers, submit in sorted slot order; a CPU arena or pass log alone is insufficient. Count memory via renderer's allocator. Two samples minimum, empty on stop when completely faded.
6. **Integration.** Use time/pose that produced the prop; replay restores bounded history. Connect the actual ordered pass and device pipeline before declaring a visible trail.
7. **Verification.** `cargo test --locked -p anim_combat --lib`; `cargo test --locked -p anim_headless --test export_pipeline combat_trail`. Render a bright curved trail and occluding foreground card. Assert pixels on curve, missing behind card, absent with disabled trail, same after mid-window warm-up.
8. **Expected result.** Trail lies behind the foreground and moves if only the grip offset changes.
9. **Complete when** Width at same physical speed agrees at two tick rates within documented quantization.

**Evidence (initial path committed as `de65d5b`; checkpoint-policy repair committed in `7bc2aca`; not release-gate certified):**
- The simulation appends bounded scene-space tip samples per fixed tick, applies authored fade age, skips coincident points, and clears on detach or authored distance breaks. `sample_trail_at_rate` uses exact `FrameRate::time_of` intervals, rejects non-increasing samples, and agrees at two tick rates.
- The ordered renderer builds beveled ribbon geometry, assigns the reserved prop-trail draw key on the prop's painter layer, uploads real vertex/index buffers, submits them in sorted slot order, and charges the renderer allocator.
- `combat_trail_renders_curve_in_painter_order_and_replays` passes: curved pixels are visible, a foreground card occludes the trail, disabling removes it, mid-window warm-up matches, and changing only the grip offset moves the trail.
- Task 14 repair: checkpoint hashing omitted `clear_on_detach` and `break_distance`. The new `checkpoint_hash_covers_trail_policy` test failed before the encoder change and passes after both fields were added; `SIM_ALGORITHM_VERSION` is now 2 so older checkpoints are refused.
- Measured: `anim_combat` 42/42, `combat_replay` 14/14, checkpoint-version 6/6, Task 14 GPU export 1/1, full workspace 1531 passed / 0 failed / 3 ignored across 125 suites, format clean. Normal targeted Clippy passed with one pre-existing `anim_commands::Command` large-enum warning.

## 15. Define mesh binding and a CPU skinning reference ✅ COMPLETED 2026-11-24 (initial path committed `de65d5b`; weight/depth/history repairs committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Give body artwork an optional indexed weighted mesh with a numerical reference.
2. **Prerequisites.** 08.
3. **Files.** Create `crates/anim_project/src/schema/skin.rs`, `crates/anim_render/src/skinning.rs`, `crates/anim_render/tests/skin_reference.rs`; `crates/anim_project/src/{schema/mod.rs,schema/character.rs}`, `crates/anim_render/src/lib.rs`.
4. **Procedure.** Per bound art node store bind-local XY, local UV [0,1] for trimmed cell, triangle indices, sorted bone IDs and 1–4 weights per vertex. Store inverse binds derived once from canonical rest hierarchy and rest art transform, never from clip frame zero if it has a pose. Canonical influence matrix = inverse(restBoneWorld) × restArtWorld. Validate index range, distinct vertices/nonzero area, finite weights >0 summing to 1 within 1e-6, no duplicate influences, deform-enabled bones of same owner, finite nonsingular bind matrices. Reject overflow against adapter/configured buffer limits before allocation. No skin field means rigid.
5. **Reference implementation.** Reference vertex pWorld = Σ wᵢ · solvedBoneWorldᵢ · inverseBindᵢ · [x,y,1]. At rest output = restArtWorld·p for every vertex. Depth follows the art layer plus agreed bone depth delta. One-bone weight 1 matches rigid, without a second art transform. Previous position uses previous submitted pose with same topology or current on invalidation.
6. **Integration.** Include mesh data in T04 binding replace command; keep runtime weights immutable/shareable. Use normalized weights only after accepting within tolerance; normalize once in canonical order.
7. **Verification.** `cargo test --locked -p anim_render --test skin_reference`; `cargo test --locked -p anim_project --test character_schema`. Two translated bones (+2,0),(0,+4), weights .25/.75 at bind origin → (.5,3). Test 90° rotation around off-center pivot, bad weight sum, singular bind and two owners.
8. **Expected result.** Exact vertex positions/UVs available for rendering; invalid mesh rejected before GPU work.
9. **Complete when** Numerical oracle fails if inverse bind is omitted or bone transform applied twice.

**Evidence (initial path committed as `de65d5b`; repairs committed in `7bc2aca`; not release-gate certified):**
- The versioned schema, binding-command round trip, validation cases, CPU linear-blend oracle, inverse-bind plants, previous-position history and pre-allocation buffer-limit refusal were already present.
- Task 15 repair: the CPU oracle now enforces the schema's `1 ± 1e-6` weight-sum acceptance rule instead of normalizing any positive sum; the new refusal test failed before the fix.
- FK now preserves `parent + rest + local` depth, and authored seeding subtracts rest depth so solved world depth reconstructs the authored layer exactly. New unit and simulation tests prove nonzero rest/local/parent depth.
- Mesh and rigid art now share one depth contract: rendered Z is the art-layer Z minus the weighted solved-minus-authored bone-depth delta, enabled only for perspective. Orthographic art keeps Z=0.
- Mesh topology history now hashes rest matrices, inverse binds, vertex binds/UVs/weights and triangles, so geometry changes invalidate previous positions even when vertex/index counts stay fixed.
- Measured: `ik_truth` 18/18, `character_replay` 7/7, `skin_reference` 11/11, rigid-attachment unit tests 11/11, schema 13/13, commands 10/10, full workspace 1538 passed / 0 failed / 3 ignored across 125 suites, format clean. Normal workspace Clippy passed with existing warnings; no release gate has run.

## 16. Render weighted meshes in order with stable UVs ✅ COMPLETED 2026-11-24 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Rasterize the weighted geometry and avoid deformation seams.
2. **Prerequisites.** 15.
3. **Files.** `crates/anim_render/src/{skinning.rs,device.rs,draw_list.rs,passes/mod.rs,passes/ordered_2d.rs,shaders/ordered_2d.wgsl,texture.rs}`, `crates/anim_render/tests/skin_reference.rs`, `crates/anim_headless/tests/export_pipeline.rs`.
4. **Procedure.** Use CPU linear blend skinning for v1 from T15; GPU rasterizes dynamically positioned vertices. The current tree already has `PackedMeshes`, `GpuMeshBuffers`, an `ordered_mesh` pipeline and indexed ordered-pass submission; do not recreate them. The remaining work is to populate `RenderFrame.meshes` through the shared production extraction path, retain one reusable grow-only vertex/index allocation per renderer generation, keep checked offsets/bounds and one used-range upload per frame, and prove stable UV/alpha output. Vertex POD fields remain current world XYZ, previous XYZ and local UV; indices remain a u32 triangle list. Reuse groups 0/1/2, the generated instance block, alpha rules and atlas sampling; map local UV through `uv_rect`. Keep geometry keyed by entity/draw_index outside Copy `DrawItem`. In the ordered loop retain the existing mesh/quad pipeline switch and `draw_indexed` instance range, restoring bindings on the next switch.
5. **Reference implementation.** New mesh vertex entry takes world coordinates directly. Rigid vertex entry continues taking generated CORNERS2D. Preserve scene depth compare, NoWrite for painter order, crop from restArt not full 1024×1536. Test switching mesh→quad→mesh. For any later MRT mesh pass reuse the same current/previous vertices; for ordered art expose explicit depth/velocity via T23 if post needs it.
6. **Integration.** Reuse trimmed Itachi cloak with a deliberately small grid and artist-authored bone weights, e.g. top row torso only, hem mixed with hip bone. Use command JSON and fixture builder. No claim that rigid cutouts automatically contain mesh weights.
7. **Verification.** `cargo test --locked -p anim_render --test skin_reference`; `cargo test --locked -p anim_headless --test export_pipeline weighted_mesh`. Render UV checker, compare center of two triangles to CPU reference, alpha edges to reference at rest, bent hem to rigid control.
8. **Expected result.** A vertex between two bones takes an intermediate position and checker texture follows it.
9. **Complete when** Changing a weight moves the predicted exported pixels while adjacent rigid art stays registered.

**Evidence:** The shared renderer extraction publishes saved rigid and weighted bindings using the same evaluated snapshot and solved pose. The normal export path attaches the selected adapter's budget source for weighted meshes. Before that connection, the checker export refused a 640-byte mesh allocation against a zero soft target. On the RTX 3050 A, the checker export matches the rigid rest render within two RGBA8 levels, places the expected texels after changing the weights, and proves mesh → quad → mesh painter order. A separate six-vertex mesh uses the existing trimmed cloak. Its JSON command survives save/reopen and undo, and changing only the skin weights changes 287 decoded pixels at frame 86. Both GPU export tests, all 11 skin-reference tests, and the existing rigid-rig export test passed. The full export suite passed 32 tests, with the fixture generator ignored.

## 17. Stress deformation and preserve GPU history ✅ COMPLETED 2026-11-25 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Bound deformation memory and ensure previous geometry belongs to the displayed pose.
2. **Prerequisites.** 16.
3. **Files.** `crates/anim_render/src/{device.rs,draw_list.rs,memory/allocator.rs,skinning.rs}`, `crates/anim_render/tests/extract_pipeline_truth.rs`, `crates/anim_test_support/tests/character_clip.rs`.
4. **Procedure.** Key history by scene revision, generation and stable mesh key plus topology version. Swap previous vertex data only after successful submission; invalidate on new mesh, seek, cut, resize or device recovery. Explicitly clear stale entries for removed meshes. Reuse stable geometry buffers for static topology. On budget exhaustion follow renderer's existing typed path; no dropping meshes from export. Charge both old and new live buffers during growth until retire/fence.
5. **Reference implementation.** Cases: frame A submitted, attempted B refused pre-submit, C valid → prev(C)=A. Change index list at constant vertex count → history invalid. End-to-end test with two translucent skins and reversed authored layer order.
6. **Integration.** Wire into existing Renderer::invalidate_history, resize, PreviousFrameState::record_successful_submission and memory manager. Keep existing no-mesh goldens.
7. **Verification.** `cargo test --locked -p anim_render`; `cargo test --locked -p anim_test_support --test character_clip`. Count requested bytes across 120 constant-topology frames; after first allocation capacity stays flat.
8. **Expected result.** Stable memory with fixed mesh count and no ghost triangles after seek.
9. **Complete when** Simulated failure and resize each recover to expected pixels; actual rendered mesh passes T16 on target GPU.

**Evidence:** Submitted positions are scoped to scene, revision, target generation, stable draw key and topology. Cut, seek, resize and renderer recreation start with fresh positions. Culled draws are removed from history. The renderer reuses index data when unchanged. Mesh growth budgets both buffer pairs together and retires the old pair after its submission completes. Resizing retires the old target records rather than accumulating them.

On the NVIDIA RTX 3050 A (Vulkan), two moving translucent skins held 320 bytes of mesh buffer capacity across 120 frames with no additional allocations. A 768-byte replacement that could fit only without the old pair was refused. The prior image stayed byte-identical, and the next successful frame used that prior frame's positions. Seeking and resizing matched fresh readbacks. Reversed painter order and a same-size index edit changed the expected output without allocating another mesh buffer.

## 18. Resolve exact face fade weights and preserve strict selection ✅ COMPLETED 2026-11-25 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Publish a deterministic blend between deformed base artwork and the winning override.
2. **Prerequisites.** 08.
3. **Files.** `crates/anim_project/src/{schema/face_override.rs,schema/mod.rs}`, `crates/anim_scene/src/{face_state.rs,face_cel_override.rs}`, `crates/anim_export/src/{face_gate.rs,execution.rs}`, `crates/anim_headless/tests/export_pipeline.rs`.
4. **Procedure.** Keep inclusive FaceCelOverride::covers, existing ambiguity refusals, cull masks, legacy selection and keyed L0 strict semantics. Proposed v1 interpretation of CrossFade{frames}: symmetric entry/exit ramps against the base; no extra time beyond the record. Validate positive duration; require a positive-length range for a fade. Resolve weight from absolute project frame position at publication. Carry weight and range in PublishedCelOverride (or carry weight only and test range at producer). Use rational arithmetic through final division. Short ranges may never reach full weight; document and preview that intent. Replace = weight 1 even on a one-frame record.
5. **Reference implementation.** u = min(1,(at−start)/frames,(end−at)/frames), limited to [0,1]. With [10,18], frames=2, frames 10..18 produce 0,.5,1,1,1,1,1,.5,0. Ties/LOD are resolved first; zero opacity does not bypass missing-image/strict-key diagnostics.
6. **Integration.** Both publish_face_cel and publish_keyed_face_cel must populate the value. Keep FaceSolveStage blink/LOD advancing exactly once per logical sample. Keep apply_face_deform before face substitution.
7. **Verification.** `cargo test --locked -p anim_scene`; `cargo test --locked -p anim_headless --test export_pipeline`. Add unit test `fade_range_is_exact` for subframe/short ranges and end points, strict ambiguity/missing key, and seek directly to 11.5 (weight .75).
8. **Expected result.** Range export yields same selection and weight as full export.
9. **Complete when** Tests distinguish exact frame units from seconds and an absolute sample from a call-count ramp.

**Evidence:** Legacy and keyed publication use the same inclusive exact selection and a rational weight derived from the absolute sample. For `[10,18]` with two-frame ramps, seeking directly to frame 11.5 returns `3/4`. A one-frame interval with two-frame ramps peaks at `1/4`. Validation refuses nonpositive ramp durations, noncanonical endpoints and zero-length cross-fade ranges. A one-sample Replace still publishes weight one. Zero-weight samples still go through priority, key, asset and mask checks.

The RTX 3050 A export checks show that zero-weight endpoints preserve the base artwork, full-weight samples use the existing cel replacement, and a subrange matches the full export at those samples. Strict export refuses a missing key, unknown artwork or a tied record even at zero weight. For an intermediate sample, full and range exports report the same rational weight and preserve the prior destination. Task 19 supplies the compositing for those intermediate weights.

## 19. Composite a full or masked face fade in linear light ✅ COMPLETED 2026-11-25 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Produce correct blended pixels even when a partial override culls several transparent parts.
2. **Prerequisites.** 18.
3. **Files.** `crates/anim_render/src/{face_draw.rs,device.rs,targets.rs,passes/mod.rs,passes/ordered_2d.rs}`, create `crates/anim_render/src/shaders/face.wgsl` and `crates/anim_render/tests/face_fade.rs`; `crates/anim_headless/tests/export_pipeline.rs`.
4. **Procedure.** Retain fast paths weight=0 (original), weight=1 (existing apply_face_cel Replace plan). Intermediate weights: build two ordered draw variants of the same already-deformed frame, A=base, B=existing validated replacement/cull outcome. Composite matched linear premultiplied HDR images once before common post/transfer. Render complete ordered context in both variants so interleaved occluding layers remain correct. Same snapshot, sim, face state, camera matrices, lights and output history; no second evaluation or history commit. Draw passes take an explicit target set. Start with two reusable HDR targets, no readback. Count temporary targets in MemoryManager, reuse/release on resize. Non-color channels use A when `fade <= 0.5` and B when `fade > 0.5`; crossing the boundary invalidates divergent velocity/depth history for that frame instead of blending incompatible ownership.
5. **Reference implementation.** WGSL fragment: `return mix(textureLoad(base,p,0), textureLoad(replaced,p,0), fade);` in linear premultiplied space. Two source-over draws with independent opacities create an alpha dip. Do not sample an attachment while writing it. Share cameras/slots and render post once; no in-place mutation of caller frame on invalid bindings.
6. **Integration.** Introduce a frame render recipe for alternate item lists/blend; legacy render_scene delegates to single-list recipe. This same pre-post branch primitive will compose camera transitions. Apply shader using actual pipeline creation and bind group, independently of whether a file named face.wgsl exists.
7. **Verification.** `cargo test --locked -p anim_render --test face_fade`; `cargo test --locked -p anim_headless --test export_pipeline face_fade`. Reference on interior texels: opaque red→blue .5 = linear (.5,0,.5,1). Include semi-transparent base+foreground, partial mouth mask with visible eye, full mask, atlas padding, same target at both endpoints, exact `.5` non-color ownership and a `.5` crossing frame with invalidated divergent velocity/depth. Decode actual export and compare with codec tolerance measured against lossless reference.
8. **Expected result.** Correct alpha and stable foreground; masked parts fade progressively without instantly disappearing at entry.
9. **Complete when** A single-opacity overlay, sRGB-space mix or skipped face shader each fails a pixel test.

**Evidence:** The face recipe validates substitution and culling before touching GPU state. For intermediate weights, two complete draw lists share the pose, camera, atlas, mesh buffers and trail buffers. Their colors render into two reusable and budgeted HDR textures. The `face.wgsl` pass mixes premultiplied color and alpha, then runs the common post and output chain once. Zero and full weight draw a single scene and need no temporary textures.

The base owns depth, normals and motion at exact weight `1/2`; the replacement owns them above it, even if the GPU color weight rounds to `0.5`. The winning branch renders current depth from a clear attachment, and crossing the boundary clears motion validity only for divergent draws. On the RTX 3050 A, the full, masked and auxiliary tests verified a linear red-to-blue midpoint, two translucent mouths fading behind a translucent foreground, an unmasked weighted eye surviving instance slot changes, target reuse and a typed allocation refusal. Full and partial ProRes exports matched, with zero RGBA8 levels of error at the measured interior samples against an independent linear reference.

## 20. Extract the shared authored-camera sampler and save advanced inputs ✅ COMPLETED 2026-11-25 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Supply identical base lens math to desktop and headless, and a typed wire format for movement.
2. **Prerequisites.** 01.
3. **Files.** `crates/anim_headless/src/{camera.rs,cli.rs}`, `crates/anim_camera/src/{lib.rs,motion/mod.rs,motion/rail.rs,spline.rs,track.rs}`, create `crates/anim_camera/src/authored.rs`; `crates/anim_project/src/{schema/camera.rs,schema/mod.rs,scene.rs}`, `crates/anim_commands/src/{command.rs,registry.rs}`, `crates/anim_commands/tests/camera_commands.rs`.
4. **Procedure.** Move E3 base key conversion, interpolation and view/projection calculation from headless camera::sample into anim_camera::authored. Return camera-owned numeric matrices/pose/lens; retain headless wrapper mapping to ExportError/CameraView. Put view-projection conversion in one function. Save optional versioned per-camera movement settings, ordered shot intervals, subject node IDs, explicit occluding segments, collision collider IDs, ordered occlusion-candidate offsets, named channel overrides, focal target, authored distance keys and post controls. Keep empty maps omitted. Persist layer settings using typed project-side DTOs mirroring concrete config fields (rational for frame/time/FOV, arrays for vectors); exhaustive conversion to MovementConfig in camera, no serde_json::Value bag. Runtime StreamKey/SimTick stay outside saved schema. Validate every enabled layer's inputs, e.g. positive distance, time scales, near/far, focus bounds, valid nodes, finite offsets and finite candidate offsets. Limit overlap to two shots with declared transition.
5. **Reference implementation.** Map NodeId UUID to stable camera stream id with full-ID domain hash, detect u64 collisions per scene (never UUID low bits alone). Build domain config from versioned wire values; legacy authored track alone invokes exact E3 evaluation. Use SetCamera replacement for per-camera settings and add SetShotBoard with exact inverse for scene-wide edits.
6. **Integration.** Script commands must survive save/reopen and trigger revision invalidation. Move E3 projection tests with sampler and retain a wrapper test in headless.
7. **Verification.** `cargo test --locked -p anim_commands --test camera_commands`; `cargo test --locked -p anim_camera`; `cargo test --locked -p anim_headless --test export_pipeline`. Check legacy identity, roll, projection signs, portrait aspect, invalid layers and undo.
8. **Expected result.** Advanced settings persist and the old camera produces the same sampled matrices.
9. **Complete when** No renderer or export dependency is introduced into anim_camera.

**Evidence:** `anim_camera::authored` now owns key conversion, hold-ended interpolation, pose/lens sampling and the single +Z-to-WGPU view-projection conversion. The headless module is only an error/view wrapper. Legacy matrices match an independent E3 reference exactly across perspective and orthographic projection, landscape and portrait aspects, nonzero roll, interpolation and both hold ends; returned lens parameters now carry the sampled pose and aspect.

Versioned project DTOs persist every concrete movement-config field plus subjects, follow offset, explicit occluders, optional collider-id sets, ordered occlusion candidates, named channel overrides, focal target, authored distance keys and post controls. Runtime `StreamKey`/`SimTick` are absent from JSON, empty maps are omitted, and camera-side conversion is exhaustive. Camera and shot IDs hash the full UUID with a fixed domain; both movement and shot-board conversion share a per-scene collision-checked camera registry. Validation rejects nonfinite values even in disabled layers, invalid enabled-layer inputs, missing node/collider references, and more than two inclusive overlapping shots without a declared transition.

`SetCamera` replaces the complete per-camera payload; `SetShotBoard` replaces the scene board and returns the exact previous board as its inverse. The command test proves registry dispatch, revision increments, atomic invalid-input refusal, save/reopen byte equality and undo/redo. Focused results: `camera_commands` 2/2, authored sampler/conversion 7/7, camera schema 5/5, full `anim_camera` 231/231, full `anim_project` 127/127, and `export_pipeline` 35 passed / 1 ignored. The repeated full workspace run measured 1566 passed / 0 failed / 3 ignored across 126 suites; format and diff checks are clean, focused Clippy passed with only pre-existing warnings, and the normal `anim_camera` dependency tree contains neither `anim_render` nor `anim_export`. The implementation and this evidence are committed in `7bc2aca` and not release-gate certified.

## 21. Evaluate movement at fixed ticks against real subjects ✅ COMPLETED 2026-11-25 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Make each movement layer affect the specified output under actual scene inputs.
2. **Prerequisites.** 07, 20.
3. **Files.** `crates/anim_camera/src/movement/{types.rs,config.rs,controller.rs,lead_follow.rs,adaptive_framing.rs,dolly_zoom.rs,speed_ramp.rs,rack_focus.rs,lens.rs}`, `crates/anim_camera/src/authored.rs`, `crates/anim_camera/tests/{movement.rs,camera_truth.rs}`.
4. **Procedure.** Extend MovementInput with exact shot-relative time, tick duration, canonical impact events, solved subject bounds/velocity, protected channel mask and actual base lens. Derive bounds from T08 transformed art corners and T15 mesh vertices if present (provide at adapter boundary as arrays; camera must not depend on render). At new shot initialize center, base distance/FOV and focus from actual samples. Evaluate active layers in controller's documented order. Feed orbital center from subject, adaptive frame from union bounds, lead offset = subject velocity × authored lead seconds, smooth once per tick. Pick smallest distance/ortho size satisfying both axes and margin. Drive dolly distance from authored keys; FOV = 2 atan(tan(baseFov/2)×baseDistance/newDistance). Rack between authored start/target focus over local duration. Lens preset affects focal settings. Apply continuous overrides last by protected channel. Whip/arc/crane use segment-local elapsed. Freeze last known subject then fade toward base over explicitly saved fallback frames.
5. **Reference implementation.** Speed ramp retimes the movement curve only. Integrate piecewise-linear positive scale in rational shot time (segment trapezoids) or use analytic integral for chosen curve; scene/action/audio time stays canonical. Linear velocity = (pNow−pPrev)/tickSeconds. For angular velocity, form the relative unit quaternion `delta = qNow * inverse(qPrev)`; if `delta.w < 0`, negate `delta` before `axisAngle(delta)/tickSeconds` so the result uses the shortest arc. Normalize or reject non-unit inputs before composition. On first tick/cut history invalid and velocities are zero. Use solved impact origin and intensity, with existing authored Note fallback for legacy tests. Reject nonfinite before committing a controller update.
6. **Integration.** Keep current MovementController entry points where possible, add evaluated-input overload for tests/callers relying on old input. Retain dry_run_at clone semantics; snapshot state plus history and shot entry clock for later replay.
7. **Verification.** `cargo test --locked -p anim_camera --test movement`; `cargo test --locked -p anim_camera --test camera_truth`. Table-test each layer independently: non-origin subject orbit, subject moves 2 units/s, duration start at frame 48, distance 10→5 with expected FOV, 2× speed with unchanged event tick, different focus targets, ±π rotation and sign-equivalent quaternions (`q` versus `−q`) producing identical shortest-arc angular velocity. Disable layer as negative control.
8. **Expected result.** Each enabled layer changes its intended pose, lens or post field at a specified tick; disabled layers preserve base values.
9. **Complete when** A history-dependent effect repeats after replay and continuous movement does not introduce an accidental cut.

**Evidence:** The camera suite passed all 241 tests, including both required suites (30 camera truth and 17 movement tests). Independent enabled/disabled controls cover all 14 supported layers. Controller tests cover non-origin orbit and subject loss, rigid and mesh extents, follow at two world units per second, dolly and focus values, protected overrides, frame-48 motion, canonical impact replay, sign-equivalent shortest-arc angular velocity, different rack targets, exact lens endpoints, and authored roll velocity before a same-camera cut. The new input boundary accepts solved geometry and impact occurrences. Task 24 connects it to preview and export.

## 22. Supply collision geometry and solve occlusion with tested candidates ✅ COMPLETED 2026-11-25 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Resolve camera obstructions from explicit scene geometry and report unsatisfied framing.
2. **Prerequisites.** 21.
3. **Files.** `crates/anim_camera/src/movement/{collision.rs,occlusion.rs,controller.rs,types.rs}`, `crates/anim_project/src/schema/{camera.rs,secondary.rs}`, `crates/anim_camera/tests/movement.rs`.
4. **Procedure.** Distinguish unavailable geometry from a known empty geometry set. Look up declared collider IDs in SceneData.colliders in sorted order; use `ColliderShape::signed_distance` only where its units are conservative. Use swept movement to prevent tunneling: analytic segment-vs-expanded circle/capsule/plane intersections. For an unpadded ellipsoid, transform the swept segment into unit-circle space, solve the quadratic intersection there and convert the hit parameter back to world space. For a padded ellipsoid, do not assume the Minkowski sum is ellipsoidal: use the enclosing circle `maxRadius + padding` as a conservative broad phase, or bounded advancement with lower bound `max(0, |p−center| − (maxRadius + padding))` where `maxRadius = max(radii)`. Never treat normalized ellipsoid distance as world clearance. Return earliest hit; ties by ID. Correct along the surface normal by padding and backtrack to the last valid point if still inside. Report missing source and apply the authored fallback. Preserve depth for planar corrections.
5. **Reference implementation.** For sight lines, use explicit segment occluders in world XY and handle collinear overlap and zero-length rays. Evaluate the persisted ordered occlusion-candidate offsets from T20, then the explicitly authored fallback; test both clearance and sight for every candidate. Return the actual winning XY and diagnostics, not response names synthesized into unit offsets. If every candidate fails, retain the last safe camera, set framing weight to 0 and emit an `UnsatisfiedFraming` diagnostic. Feed the chosen point into final pose before history/velocity.
6. **Integration.** Update present Unsupported tests to retain a missing-input case plus a populated positive case. No geometry may be inferred from arbitrary sprite opacity.
7. **Verification.** `cargo test --locked -p anim_camera --test movement`; `cargo test --locked -p anim_camera --lib`. Sphere at origin, a segment crossing it with exterior endpoints, unpadded and padded ellipsoids, nonunit offsets (.25,2.5), coincident start, reordering IDs, unreachable subject, clear ray, blocked fallback. Assert numeric final position and conservative clearance; a normalized ellipsoid distance must not pass as world clearance.
8. **Expected result.** A wall changes final framing predictably and an unsatisfied constraint is diagnosable.
9. **Complete when** Removing actual collider lookup or substituting +1 offsets fails the tests.

**Evidence:** The evaluated controller checks authored scene colliders in ID order, sweeps in XY while preserving depth, and tests every ordered sight candidate and fallback for clearance and visibility. The padded ellipsoid sweep refines an enclosing-circle broad phase with distance to the solid ellipse in world units. Unavailable input is distinct from an empty set. A blocked fallback keeps the last safe XY and reports zero framing weight with an unsatisfied diagnostic. Movement and camera library suites passed 27 and 183 tests. Removing the collider lookup made the x=-1.25 assertion fail with x=5. Replacing the offsets with (+1,+1) failed the expected (.25,-1.5) camera position. Both changes were restored before the final test run.

## 23. Publish lens and post channels to rendered pixels ✅ COMPLETED 2026-11-25 (committed in `7bc2aca`; release-gate certification pending)

1. **Objective.** Give shutter, rack focus and camera velocity real image-space effects.
2. **Prerequisites.** 12, 22.
3. **Files.** `crates/anim_render/src/{camera.rs,draw_list.rs,targets.rs,device.rs,graph.rs,passes/post.rs,passes/post_chain.rs,shaders/post.wgsl,passes/ordered_2d.rs,shaders/ordered_2d.wgsl}`, `crates/anim_camera/src/movement/{post_params.rs,controller.rs}`, create `crates/anim_render/tests/camera_post.rs`.
4. **Procedure.** Carry typed optional per-camera post data alongside the sampled matrices and exact project FramePos. `render_scene` currently treats frame.tick.0 as a frame index for post; pass the original sample position to resolve_render_post_settings. Keep PINNED_POST_PROFILE when movement post is absent. Do not silently consume arbitrary PostEffectRequest.parameters. Add optional positive camera-space depth and screen-velocity attachments for visible ordered artwork; v1 uses a separate sorted motion/depth prepass with the same coverage/alpha rejection to avoid changing existing HDR blend and G5 oracles. Store velocity as `current_uv - previous_uv`, matching `scene.wgsl`; post samples `pixel - velocity * t`. Use solved previous mesh/rig and camera matrices. Preserve transparent edges using alpha-aware weighted sampling. Cut/seek invalidates shutter samples. Set focus/blur shader uniforms through the existing generated WGSL layout path.
5. **Reference implementation.** Let `distance` be positive camera-space distance from the eye, never signed view Z. CoC pixels = clamp(apertureGain * abs(distance−focusDistance)/max(distance,epsilon),0,configuredCap); aperture 0 bypasses. Add finite capped symmetric taps with depth rejection so near art cannot bleed onto the focal plane. Apply DoF in linear HDR before final tone mapping. Shutter scales existing current-minus-previous velocity by shutterDegrees/360; at 0 use the sharp frame. Never apply transfer twice.
6. **Integration.** RenderFrame camera post values come from MovementFrame. Full-quality preview uses same post sequence as export. Expose explicit preview-quality downgrade through existing policy. Enable effects only with appropriate data.
7. **Verification.** `cargo test --locked -p anim_render --test camera_post`. Two high-frequency cards at positive camera-space distances 3 and 9 plus a negative-view-Z control, focus toggled, measure edge contrast on inner texels; test current-minus-previous velocity direction on moving rigid and weighted art, 0° vs 180°, cut reset, ticks_per_frame=4 and a one-frame post interval. Include baseline empty movement profile.
8. **Expected result.** Changing focal distance changes which card stays sharp, and changing shutter affects only motion.
9. **Complete when** Both visual tests fail if uniforms are uploaded but the real pipeline ignores them.

**Evidence:** Four production-renderer pixel tests passed on RTX 3050 A Vulkan. The final renderer and VFX run passed 323 tests, including all eight render goldens, with zero failures or ignores. Headless and editor passed compilation checks across all targets. The sorted geometry pass preserves the original color pass, publishes positive eye distance and signed screen velocity for visible artwork, and obeys coverage. The depth cards toggle inner contrast at distances 3 and 9, reject foreground bleed, and bypass behind-eye geometry. The shutter check uses solved previous weighted vertices, rigid transforms and previous camera matrices. It compares 0° with 180°, verifies the travel direction and preserved alpha, and confirms cuts and seeks return the sharp image. Frame-position tests exercise a one-frame interval at four simulation ticks per frame and keep generic request parameters typed as unsupported. The no-optics profile, full preview/export parity, and explicit preview effect downgrade are covered. Independently replacing focus gain and shutter fraction with zero made the corresponding pixel tests fail before both shader paths were restored. [Task 24](#24-share-frame-assembly-camera-replay-and-two-shot-compositing) connects the evaluated camera session to both application callers. The release gate is still pending.

## 24. Share frame assembly, camera replay and two-shot compositing — **COMPLETE**

1. **Objective.** Build once and use the same canonical frame recipe in export and desktop.
2. **Prerequisites.** 19, 21–23.
3. **Files.** Created `crates/anim_playback/{Cargo.toml,src/lib.rs,src/frame.rs,src/camera.rs,src/face.rs,src/composite.rs,src/error.rs}`; `crates/anim_playback/tests/frame_parity.rs`; added the offscreen desktop caller in `crates/anim_app/src/preview.rs`; modified `crates/anim_export/{Cargo.toml,src/execution.rs,src/pipeline.rs,src/face_gate.rs,src/error.rs,src/lib.rs}`, `crates/anim_headless/{Cargo.toml,src/cli.rs,src/camera.rs}`, `crates/anim_camera/src/transitions.rs`, `crates/anim_render/src/{device.rs,targets.rs,draw_list.rs,face_draw.rs,shaders/face.wgsl}`, `crates/anim_sim/src/{step.rs,lib.rs}`, `crates/anim_character/src/face/stage.rs`.
4. **Procedure.** Added `anim_playback` workspace library above sim/scene/render/camera/character and below export/app; no export/FFmpeg/winit/editor deps. Moved neutral face oracle/framing/output contracts into it, re-exported from `anim_export` for compatibility. Moved StageOracle from CLI, FrameSampling domain math, face selection and rendering recipe there. Mapped typed `PlaybackError` to existing `ExportError` variants. Retained legacy `CameraSampler` for existing constructed `ExportJob`s including fake samplers in tests.
5. **Reference implementation.** `PlaybackSession` owns `SimulationContext`, current state, per-camera movement/history and face-stage state. At each fixed tick: solve body/combat, gather actual bounds/events, resolve active camera(s), step applicable controllers once. At project frame boundary evaluate shared face performance once; derive per-view LOD/cel selection when two views differ. Separated stochastic blink state from per-view hysteresis so two views do not consume two draws. `prepare_export` is the shared warm-up entry extended with `TickObserver` used in normal/warm modes; calls it for every intervening tick incl. frame 0, suppresses duplicate evaluations. Rebuilds simulation/camera/face state from tick zero even when render history is pre-rolled. For nonzero range start, renders offscreen without encoding from `max(0, startFrame - historyFrames)` through `startFrame - 1`; `historyFrames = max(1, declaredPostHistoryFrames, transitionOverlapFrames)`. Frame 0 needs no previous render. Unknown history refuses the range. First output of range equals corresponding full-shot frame. Equal project/export frame rate rule preserved.
6. **Integration.** Cuts naming the same camera invalidate history. For blends/wipes evaluate two explicitly active cameras on the same solved world; independent previous matrices and view-specific post effects. Composite linear HDR after per-view optical effects, before single output transfer/tone map. HardCut picks incoming on boundary. MatchCut checks the shortest angular difference in camera orientation (including roll) in radians at the first tick reaching the cut, then switches to the incoming shot with fresh render history. Linear/radial/iris wipes use normalized pixel coordinates and duration; endpoints exact. Face A/B blends nested inside camera blend schedule scratch targets sequentially with no write/read alias. Inactive shots that opt in keep stepping on canonical ticks, with shot-relative curves held at their endpoints. Other shots start from fresh motion state. Desktop `--project PATH` uses this same recipe to render offscreen at the transport frame. Tasks 26 and 27 cover the full live editor session and viewport presentation.
7. **Verification.** See the current Task 24 validation in [HANDOVER.md](HANDOVER.md). The tests cover skipped and repeated ticks, same-camera view histories, two aspects, range warm-up, inactive trauma, noninteger match-cut boundaries, independent face LODs sharing blink, nested HDR pass order, wipe endpoints, and decoded transition range parity.
8. **Expected result.** One display call produces a deterministic recipe regardless of caller, including inside a transition.
9. **Complete when** Bypassing warm-up or sharing one camera history across transition views fails parity — **verified**.

## 25. Complete action-aware planning and protected edits — **COMPLETE**

1. **Objective.** Implement dry_run, run, replan_all and replan_from with editable persisted outcomes.
2. **Prerequisites.** 24.
3. **Files.** `crates/anim_camera/src/{choreography/mod.rs,framing.rs,continuity.rs,transitions.rs}`, `crates/anim_camera/tests/{planner_surface.rs,choreography.rs}`, `crates/anim_playback/src/camera.rs`, `crates/anim_commands/src/{command.rs,registry.rs}`.
4. **Procedure.** Replace placeholder commands Vec<String> with a typed proposal including camera track and shot board changes, target scene and base revision. Add an immutable planning input spanning requested interval (samples or read-only query supplied by playback); a single SceneSnapshot cannot predict future poses. Preserve old methods as one-sample adapters or migrate all callers in this slice. Gather candidate boundaries from authored cuts, effective contact/action starts and overrides. First sample and explicit cuts are compulsory anchors and are never removed by gap merging. Sort derived candidates by `(-priority, time, stable_id)`, accept each only when its exact rational frame distance from every kept boundary is `>= min_cut_gap_frames`, and otherwise suppress it with the winning boundary ID; equality at the gap is allowed. Subject preference: authored subject, active contact pair, active actor, marked beat, stable visible character. Missing subject yields an explicit diagnostic; never choose a hidden arbitrary node.
5. **Reference implementation.** Union subject bounds, apply DistanceLevel multiplier and fit both axes at output aspect, clamp camera Z. Carry prior camera side across cuts by check_180_crossing unless protected override specifies crossing. Record winners/suppressed rules via ConflictRecord. Split at override entry/exit, preserve only protected channels in range. Deterministic segment IDs from camera and boundary/event ID. rebuild(from) starts with previous adjoining segment for continuity, extends until segment + state match unchanged suffix. Replan-all is correctness reference. `run` validates source revision, applies one CommandProcessor transaction then publishes plan state; failed edit leaves both unchanged. dry_run must neither mutate the planner nor issue commands.
6. **Integration.** Wire accepted output to SetCamera/SetShotBoard. Never automatically author a plan on opening or scrubbing a scene. Persist manual overrides and restore them on reopening.
7. **Verification.** `cargo test --locked -p anim_camera --test planner_surface`; `cargo test --locked -p anim_camera --test choreography`. Change earlier stub expectations to observable positive results; test preserved manual FOV, contact framed at two aspects, min-gap equality, higher-priority/earlier/stable-ID tie order, immutable explicit-cut anchors, conflicting protected cut, dry run vs committed output, failed transaction, undo, partial vs full replan.
8. **Expected result.** Animator receives reviewable stable proposals that survive save/undo/redo.
9. **Complete when** Running plan twice on identical inputs requires no further document edits.

The planner accepts a frozen interval from `anim_playback::camera_plan_input`.
Generated keys are saved as a camera plan within that interval. The base
authored track remains the source outside it. A reviewed proposal publishes
the camera and board with `SetCamera` and `SetShotBoard` in one transaction.
Overlaps with an existing authored shot are reported as conflicts so the
planner cannot overwrite an unrelated shot. No plan is generated on open or
scrub.

## 26. Drive a preview session from document and transport — **IMPLEMENTED 2026-11-26; committed in `7bc2aca`**

**Historical starting point.** Task 24 added `--project PATH` and offscreen rendering of the first
scene in `anim_app/src/preview.rs`. The implemented path makes the editor's
current document revision and transport position its inputs.

1. **Objective.** Feed the live project to the shared playback library with revision-safe caching.
2. **Prerequisites.** 24.
3. **Files.** `crates/anim_editor/{Cargo.toml,src/lib.rs,src/session.rs,src/transport.rs}`, `crates/anim_app/{Cargo.toml,src/main.rs,src/preview.rs}`, `crates/anim_playback/tests/frame_parity.rs`.
4. **Procedure.** Expose read-only Arc<ProjectDocument> and transport/quality/revision together from EditorSession, caching the document clone by revision. Acquire mutex only to clone data, release before evaluation/GPU work. Extend the existing `--project PATH` entry point with an optional scene ID and keep the CLI's document reader and asset-store parent convention. No input keeps current blank-session launch. Keep a playback session per selected scene/revision. Advance to desired project frame. Repeated redraw of paused frame uses cached output; backward seek/undo rebuilds or restores a matching checkpoint. Space toggles play/pause; arrow keys step paused frames; stop at scene end. Use audio preview clock when available; a monotonic UI clock requests target frames but never supplies solver dt.
5. **Reference implementation.** For missed UI frames, evaluate skipped canonical ticks and required face/camera history. Quality changes affect resolution/post policy only; preview at full quality and equal aspect uses export-equivalent camera, atlas and scene recipe. Render cache identity is `(document revision, playback generation, asset-manifest hash, scene id, exact FramePos/tick, output size, aspect, quality, camera/post-settings hash)`. Reuse cached output only when every field matches; edits, undo and asset changes increment generation or invalidate the entry. Preserve the same asset validation as exporter.
6. **Integration.** On edit use CommandSink/CommandProcessor and invalidate old playback generation. Do not expose mutable ProjectDocument to panels. Display actionable errors from missing assets, invalid camera or refused solve.
7. **Verification.** `cargo test --locked -p anim_editor`; `cargo test --locked -p anim_playback --test frame_parity`; `cargo test --locked -p anim_app`. Test play 0→8, pause+5 redraws, seek 2→8, undo camera edit while paused, asset-manifest change, quality/size change and load missing asset. A paused redraw may reuse only an exact cache-key match. Compare numeric matrices, face selection and frame tick with shared export reference.
8. **Expected result.** Repeated paused redraw consumes zero solver ticks; undo restores prior image inputs.
9. **Complete when** App opens a real project and produces the correct offscreen RenderedScene for its transport position.

## 27. Present the viewport and test it against offline output — **IMPLEMENTED 2026-11-26; committed in `7bc2aca`; manual window visual check pending**

1. **Objective.** Replace the redraw loop with a functioning camera viewport.
2. **Prerequisites.** 25, 26.
3. **Files.** `crates/anim_app/src/{main.rs,window.rs,preview.rs}`, create `crates/anim_app/src/present.wgsl`; `crates/anim_render/src/{device.rs,targets.rs}`, `crates/anim_editor/src/session.rs`, `crates/anim_headless/tests/export_pipeline.rs`.
4. **Procedure.** Keep an Arc<Window> with wgpu surface; choose compatible adapter via existing preference and display actual adapter. Request device and configure supported format/extent once. Load packed atlas via renderer.set_atlas, issue shared recipe render, then fullscreen blit RenderedScene.texture into acquired surface view and present. Ensure output texture has TEXTURE_BINDING or use compatible same-format copy if supported. Use a non-sRGB presentation view for already encoded bytes, or decode once in final blit when surface sRGB conversion is unavoidable. Letterbox to project aspect. Add actual camera/shot selector, seek and playback controls via existing input routing; edits use SetCamera, preview selection is transient. Handle Lost/Outdated reconfigure and invalidate history, Timeout skips presentation, OutOfMemory typed stop. Zero-size window suspends surface.
5. **Reference implementation.** Separate WindowRouter's request-redraw action from redraw-now/present. Only request next on dirty state or playback deadline. On resize update renderer extent/aspect, generation and histories. Never hold a SurfaceTexture across event-loop iterations. Drop device resources and pause cleanly on close.
6. **Integration.** Capture an offscreen preview before display blit and compare to export's pre-encoder buffer at same size/quality/position. Manual visual check must also exercise a real displayed window; equal offscreen results alone cannot catch a missing present.
7. **Verification.** `cargo test --locked -p anim_app`; `cargo run --locked -p anim_app -- --project benchmarks/scenes/level3_walk_jump_landing/project.anim.json`. Check play/pause/step, resize/minimize/restore, seek across cut, modify/undo camera key and verify viewport updates. Compare color card quadrants to catch inversion/double gamma.
8. **Expected result.** Preview shows the project with the same framing and motion as the exported frames.
9. **Complete when** A real window presents nonblank pixels, paused CPU does not spin and the verified capture matches full-quality export.

## 28. Run independent release and five-scene production gates — **ENGINEERING VERIFIED 2026-11-26 at `7bc2aca`; human review and current-tree strict release gate pending**

1. **Objective.** Distinguish completed engineering, passing A–E regression fixtures, target hardware results and production approval.
2. **Prerequisites.** 09, 13, 14, 17, 19, 27.
3. **Files.** `tools/{benchmark_level3_fixtures.ps1,verify_release.ps1}`, create `tools/verify_level3_production.ps1`, `docs/production/level-3-capability-matrix.md`, `STATUS.md`, `HANDOVER.md`; use `benchmarks/scenes/level3_walk_jump_landing/`, create `benchmarks/scenes/{level3_basic_weapon_attack,level3_two_character_exchange,level3_dodge_roll_expression,level3_cinematic_reaction}/` with project.anim.json, manifest.json, referenced asset objects and review record for each.
4. **Procedure.** Build one scene at a time. Walk/run/jump uses T09. Prop shot uses authored grip, path, measured tip, contact spark and trail. Two-actor exchange uses distinct participant IDs, synchronized contact, block and recovery. Dodge/roll has released feet, controlled root turn and visible expression fade. Cinematic reaction uses at least three depth layers, a tracked close-up, secondary follow-through, camera transition, readable face and timed cue. Provide editable rig/action inputs, exact expected events, pose/foot/socket bounds, reference sample numbers, independent approved frames and hardware limits in manifests. Use representative art; leave human review explicitly pending until provided. Prior fixtures and the supplied partial art pack cannot supply approvals or missing hand/face/second actor drawings.
5. **Reference implementation.** Implement runner as a wrapper of production CLI and tests: validate actual inputs, run two fresh processes, use seek/replay tests covering these documents (do not feed unfrozen project JSON to `determinism --scene`), compare decoded frame hashes on approved stack and PCM sample-for-sample; compare interior subranges incl. active contact, transition and fade. Record observed counts, peak RSS/DXGI, sampled minimum budget, timings, version/hash of binary, source, codec and adapter. Enforce min(4GiB,dynamic DXGI budget) and configured RAM/VRAM headroom on the target 16GB system; missing samples = incomplete. Assert per-scene semantic evidence separate from self-generated counts. Include a negative control with rig disabled, combat cues suppressed, weights changed and camera frozen, separately.
6. **Integration.** Keep A–E suite intact and add separate production gate invocation to strict release path. Make nonzero on missing scene, missing review, missing telemetry, mismatch or unsupported capability; print a separate status for valid engineering but pending acceptance. No stale E3 certificate attributed to new commits.
7. **Verification.** Run the final commands below. Use lossless reference path from export_pipeline and actual codec settings from fixture runner. Verify against independent reference frames, cue samples and user-reviewed shot annotations including action, reaction and expression change.
8. **Expected result.** Five machine-readable reports plus genuine review records, or a named outstanding requirement per scene. No release readiness claim on missing evidence.
9. **Complete when** All 5 scenes pass semantics, seek, repeat, resource limits and review on target; A–E and strict release gate pass on the same source.

## Reference contracts and checkpoints inside the larger tasks

These instructions belong to the numbered tasks above. Complete each lettered increment and its check before starting the next. Expressions below are proposed contracts.

### Body data, spaces and time (03–09)

```text
CharacterBindingV1 {
  version, rig_uuid, owner: NodeId (or implied map key),
  bones: map<pivot_node,BoneRest>, sockets: map<uuid,SocketBinding>,
  chains: map<uuid,ChainBinding>, art: map<art_node,pivot_node>,
  target_tracks: map<chain_id,ordered Vec<TargetKey>>,
  contacts: ordered Vec<ContactSpan>, pelvis_correction_limit_world,
  pose_layers: ordered Vec<PoseLayer>, skins: optional map<art_node,SkinBindingV1>
}
ContactSpan = {id, chain, start, end, ground_normal, ground_distance,
               sole_local_xy, foot_world_angle, explicit_world_pin?, mechanic_phase?}
TargetKey = {at, world_xy OR target_node_plus_local_offset, orientation, weight, easing}
PoseLayer = {id, order, weight_keys, bone_mask, per_bone_local_control_keys}
```

(a) Load empty optional data, then one actual pivot chain. (b) Convert identity-controlled skeleton to the same FK as scene nodes. (c) Add one moving target, then one timed pin. (d) Add multiple chains, masks and phases. Implement mask blending in `crates/anim_character/src/pose/mod.rs`: start from sampled FK, apply layers in (order,id) order; per-bone alpha = layerWeight × maskWeight. Blend XY, scale and depth linearly, rotation by shortest wrapped difference. Hold end keys; an exact key chooses that key. Test a masked arm while independently keyed legs and root keep moving. Validate every target/mask reference before sampling.

Root exercise: owner at (10,2) rotated +90°, two unit links along +X. Target world (9,3) becomes rig-local (1,1). Expected effector world (9,3), or (10,4) in the unbent rest pose. This catches transpose and double-root bugs. Keep nonuniform artwork-child scale out of the skeleton. The actual matrix translation lives in [0][2] and [1][2]. Use `clock.frame_rate.frame_containing(clock.time_of_tick(tick)?)` for an exact subframe. ActionTick(frame) is an authored frame ordinal. Never pass raw subtick 6 as action frame 6 when ticks_per_frame=4. RootKey.time is seconds. Release old pins before acquisition at shared boundaries. Rebuild caches on project revision change. Store a stable span ID alongside each pin so checkpoint restore doesn't reacquire it.

### Combat action semantics and test timeline (10–14)

Use actor P bound to node A, actor Q to node B, prop W to node C, all IDs distinct. Ready→Swing on W starts at frame 2, Ready→Block on Q is linked at +1, shared marker M at 3.5 lasts two frames, cue D carries a distinct audio asset. Check four outputs separately: window occupancy, one-shot cue, posed reaction and recovery.

T11(a) Compile graph/time only, testing shuffled inputs. (b) Compile triggers and their IDs. Preserve combat tuple order separately from the sim schedule's (tick,priority,source,local_seq,occurrence) contract. (c) Validate transitions. In the current table Catch/Clash/Throw have outgoing states with incomplete entry routes. Add Ready→Throw only with a trajectory and Swing/Thrust/Block→Clash only with an authored shared contact. Reject Idle→Clash. For Draw/Sheathe use authored attachment envelope; Idle/Ready/Block hold authored pose. Swing/Thrust compose hand × grip × sampled authored arc. Throw/Drop follow authored free trajectory after release; Catch blends from precisely that pose. Test every action enum in a reachable authored sequence.

T12(a) Rigid attachment first. (b) Blend/detach and off-hand solve. (c) Reaction and correction. (d) Checkpoint round-trip after each new causal field. The existing manual_override::apply_manual_override accepts a string and returns success without applying a stored edit. root_align::accept_root_correction lacks a document writer. Route acceptance through a typed T10 command with contact, affected participant, correction XY and window, preserving exact inverse. Compare pre-accept, accepted and undone root matrices. For visible digit bindings route the published wrist/grip targets to the existing hand solve in `crates/anim_character/src/hand/{solve.rs,grips.rs,contacts.rs}`. Author length/limits, publish digit transforms to bound art, and pass covered prop/hand blockers to face only for their active intervals. Test moving one finger target and check the affected digit rather than all fingers moving together.

T13(a) Compile trigger to AudioCue {definition,occurrence,name,asset,at}; verify partial-range PCM. (b) Compile effect cue and verify actual posed origin. (c) Compare overlap audio and impact pixels. T14(a) Produce trail samples at physical tick times; (b) restore bounded ring; (c) draw and place an occluder over half the curve. Preserve explicit unrelated event times on a template. Reject ambiguous duplicate trigger ownership unless it refers to one shared occurrence.

### Weighted geometry and face compositing (15–19)

Use a 3-column × 2-row mesh in art-local space. UV = (xy+1)/2. Left column wholly bone A, right wholly B, middle 50/50. Translate B by one unit holding A: the middle moves half as far as the right and the left stays fixed. A rigid quad cannot pass this test. Use asymmetric four-color UV art and reference samples strictly inside triangles. Upload once per frame: checked sum of vertex/index counts, validate mesh-local indices, offset by base vertex, grow under budget, upload used ranges and draw each sorted item's span. Avoid staging pointers in immutable frames.

T19(a) Build alternative item lists; test cull slots. (b) Render both into independent HDR targets, same geometry and visible foreground. (c) Bind both to the new shader. (d) Verify final movie with only one tone/output pass. Charge temporary targets to existing GPU budget. DeformMask selects parts; it is not a grayscale image mask. Body depth/motion and atlas layout must agree between branches. A owns non-color channels at `fade <= 0.5`, B at `fade > 0.5`; crossing invalidates divergent velocity/depth history. Use device::wgsl_source conventions for shared blocks and existing Naga validation tests for GPU ABI changes.

### Camera composition, replay and edit transactions (20–25)

In T20 also persist WP15 MotionLayer records, path-id → ordered spline points and ordered occlusion-candidate offsets in the project-side wire types. Existing helpers: `crates/anim_camera/src/{motion/mod.rs,motion/rail.rs,spline.rs,track.rs}`. T21 samples active spans at exact FramePos boundaries. Apply stable (priority,id) ordering. Transform local offsets by base orientation, subject-relative offsets by the solved subject transform, leave world offsets unchanged. Pan/tilt/roll rotate about their declared axes; truck/pedestal/dolly use local X/Y/Z; zoom drives FOV. Rail uses CatmullRomSpline::new then evaluate_at_distance on authored path-distance keys. Test a path with uneven segment lengths and a moving subject with a stationary base. Ensure one saved orbit/shake instruction is applied once. Check the §30–32 vocabulary in `docs/spec/des_v3.2_extract.txt` for authored units and reference frames.

T23 increments: (a) inspect positive camera-space distance under a perspective draw; (b) nonzero current-minus-previous velocity for moving ordered artwork and zero across a cut; (c) real shutter effect; (d) focal plane effect; (e) two cameras in T24. CoC uses `abs(distance-focusDistance)/max(distance,epsilon)`, never signed view Z. Perspective fit distance = max(halfHeight/tan(FOVy/2), halfWidth/(aspect*tan(FOVy/2))) × marginFactor. Orthographic fit height = 2×max(halfHeight,halfWidth/aspect)×marginFactor. Keep near-plane clipping before perspective division. Preserve protected lens keys even when they cause framing conflict; report it.

```text
T24.A  Extract legacy E3 frame assembly verbatim; old regression suite stays green.
    B  Add a typed batch of one or two views. Empty authored track map → existing 2D.
    C  Add tick observer to sim advance/prepare_export for dynamic playback, including
       zero once and every intervening completed tick. Drawing never advances state.
    D  At frame boundary advance the face timeline once. Derive view LOD/key from
       pre-face body bounds and actual camera; keep separate per-view hysteresis.
    E  Create each view from the same immutable snapshot + solved simulation output.
    F  Render each view's face fade and optical effects. Mix transitions in linear HDR,
       then common tone/output. Never interpolate projection matrices for a dissolve.
    G  Rebuild sim/camera/face state from tick zero. For a nonzero range start,
       pre-render without encoding from max(0,start-historyFrames) through start-1;
       historyFrames=max(1,declaredPostHistoryFrames,transitionOverlapFrames).
       Compare first and all later decoded subrange frames with full run, including
       first-frame shutter. Refuse unknown/unbounded history. Add paired caches only
       after zero-origin replay passes.
```

Warm-up must step movement even when no face oracle exists. Do not hide mutable state in a function pointer or process-wide singleton. Preserve the export validator's equal project/output fps rule; test 24000/1001 as a **project** rate as well as 24/1. For gaze-dependent body motion, drive body from authored targets, then derive face from the solved head, published hand blockers and pre-face camera framing. This breaks the camera/face feedback loop. During two-shot transitions stochastic face performance is shared, view-specific LOD and cel selection are derived independently.

T25 planner tie rules follow RuleSource: protected override, eyeline, screen direction, beat, distance transition, default. First sample and explicit cuts are immutable anchors. Sort derived boundaries by `(-priority,time,stable_id)` and accept only when exact distance from every kept boundary is `>= min_cut_gap_frames`; equality is allowed and suppressed candidates record the winning boundary. Build one CommandEnvelope::new(document,label,commands); only apply via processor.apply after validation. A read-only playback query supplies future actor poses to the planner. Add a binding for authored subject selection/beat tags rather than selecting a subject by human-readable name or interpreting arbitrary note text.

### Desktop and production checks (26–28)

T27(a) Open a saved project and display one stationary frame. (b) Add timeline stepping and viewport fit. (c) Verify adjacent-frame history, paused repeat and seek. (d) Check restore/resize/device loss. Add an action-router test that RedrawRequested presents once, and a paused clean frame requests no additional redraw. An offscreen test alone misses a failure to present a surface texture.

For T28, implement one scenario per increment. Record which actual action/contact/face/prop/camera controls a reviewer edited in a reopened document and confirm undo. Use missing specialized artwork, missing capabilities and unapproved references as explicit per-scenario outstanding requirements. Engineering work can proceed with small originals or synthetic test art while production evidence awaits representative material.

## Release commands

Future acceptance commands, not results from this planning session. Check native exit status after each command. Keep each run's evidence in a fresh directory.

```powershell
# Run from the repository root.
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = 'D:\spare\anim_engine_target'
$env:TEMP = 'D:\spare\gate_tmp'
$env:TMP = $env:TEMP
$env:TMPDIR = $env:TEMP
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null
git status --short --branch
git rev-parse HEAD
cargo run --locked --bin wp00_gpu
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets
cargo test --workspace --locked
cargo build --locked --release -p anim_headless --bin anim_headless
$runner = Join-Path $env:CARGO_TARGET_DIR 'release\anim_headless.exe'
$runDir = Join-Path 'D:\spare' ('level3_' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $runDir | Out-Null
pwsh -NoProfile -File tools/benchmark_level3_fixtures.ps1 -Runner $runner -OutputDirectory (Join-Path $runDir 'fixtures')
# Proposed T28 script and parameters
pwsh -NoProfile -File tools/verify_level3_production.ps1 -Runner $runner -OutputDirectory (Join-Path $runDir 'production')
& "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File tools/verify_release.ps1
```

Example using the current executable's arguments:

```powershell
& $runner export --project benchmarks/scenes/level3_walk_jump_landing/project.anim.json --output (Join-Path $runDir 'walk.mov') --frames '0..120' --width 1920 --height 1080 --codec prores-mov --alpha keep --audio none --gpu-telemetry
ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=width,height,r_frame_rate,nb_read_frames -of json (Join-Path $runDir 'walk.mov')
```

Expect 120 decoded frames, 1920×1080, 24/1 for that half-open interval. For audio use the profile and PCM extraction in `tools/benchmark_scene.ps1`; count samples using exact rational frame boundaries. Store decoded frame/PCM hashes in addition to container, toolchain, binary and adapter identities. Required strict gate banner: `=== ALL GATES PASSED - release candidate verified ===`, zero SKIPPED. The existing A–E fixture runner does not execute the proposed production verifier.

## Known risks and recovery

| Symptom | First discriminating check | Repair and resume |
|---|---|---|
| Cargo cycle | Compare normal dependency trees of sim, character, combat, camera, playback, export. | T02 moves the only actual character→sim type. Camera stays above sim. Playback cannot import export. Test-support dev edges are separate. |
| Register fails after linking a crate | Inspect named departure and actual non-test caller. | Prune genuinely consumed entries; measure new header counts. Do not pad the allowlist or weaken the counter. |
| Wrong scale / separated limbs | Inspect owner→pivot→trim child at neutral control and actual keyed pose. | Fix rest × delta, extent, sign, or duplicate owner in T03/T08. |
| Foot slides or hovers | Compare FK ankle, sole, plane, acquisition tick, saved pin and achieved post-limit pose. | Correct sole offset, target space, acquisition or authored reach budget. Report impossible constraints without stretching shin. |
| Fresh and replay diverge | Binary search first differing tick; seek exactly onto checkpoint. Inspect body, contact cursor, tip history, face stream and camera history. | Add missing capture/hash/verify/restore field or remove duplicate step. Preserve legacy empty-block encoding. |
| Silent or repeated contact | Inspect logical trigger count, scheduled ID, AudioCue asset, PCM start. | Move compilation before mix, correct subframe/ceil ownership and deduplicate occurrence identity. |
| Green GPU unit test, static exported mesh | Trace sorted slot → geometry kind → vertex range → atlas UV → labelled pixels. | Fix actual product draw and pipeline rebinding. Re-run saved-project test. |
| Dark face edges | Compare linear HDR at weights 0/.5/1 to A/B endpoint renders. | Remove double premultiplication, sRGB interpolation or extra transfer. |
| Camera diverges on scrub | Inspect shot clock, previous camera state and repeated whole-frame events. | Replay from coherent checkpoint, reset on cut, distinguish tick history from GPU submission history. |
| Blank preview | Check actual open project, asset root, camera, offscreen pixels, acquired surface, present count. | Repair first failing link in T26–27; reconfigure surface independently of camera math. |
| Inactive-scene golden moves | Compare authored/sim/draw/pixel hashes at successive boundaries. | Fix first unexpected change. Document intended versioned change with evidence before any baseline update. |
| Missing GPU/disk/approval | Check adapter probe, build/temp volumes and per-scene report. | Resume CPU work or repair environment; keep specific GPU/human evidence pending. A skipped gate cannot certify production. |

At each task boundary record input revision, tests actually run, failed negative control, measured result and next unmet prerequisite. Proposed API shapes and tolerances are implementation decisions. If an approved reference or spec contract contradicts a proposed example, preserve the evidence and fix the design at the first inconsistent stage.
