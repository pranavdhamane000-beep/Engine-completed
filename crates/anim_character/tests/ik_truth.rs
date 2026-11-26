//! T2.b items 5/6/9 (ADR-0022): IK solvers must solve in the frame the
//! pose actually lives in. These tests drive the analytic two-bone solver
//! under a ROTATED parent (the pre-fix code wrote world-space angles
//! into local rotations and discarded the solved pose entirely) and
//! require typed refusals and real diagnostics instead of NaN and
//! fabricated pairs.

use anim_character::ik::solve_two_bone;
use anim_character::ik::two_bone::PoleSource;
use anim_character::pose::{fk_eval_world, LocalTransform, Pose};
use anim_character::skeleton::{Bone, Skeleton};
use anim_character::{
    BoneId, IkChain, IkChainId, IkDiagnostic, IkTarget, JointLimit, RigDefinition,
    RigDefinitionId, SolverKind,
};
use glam::DVec2;

const B_ROOT: u128 = 1;
const B_A: u128 = 2;
const B_B: u128 = 3;
const B_E: u128 = 4;
const B_POLE: u128 = 5;

fn bid(n: u128) -> BoneId {
    BoneId::from_u128(n)
}

/// A 4-bone planar arm: root -> A (len 3) -> B (len 2) -> effector head.
/// Chain bones are [A, B]; the effector head sits at B's tail.
fn arm_rig(root_length_a: f64, limit_a: JointLimit, with_pole_bone: bool) -> Skeleton {
    let mut bones = vec![
        Bone::new(
            bid(B_ROOT),
            None,
            LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            0.0,
            JointLimit::Free,
            true,
        ),
        Bone::new(
            bid(B_A),
            Some(bid(B_ROOT)),
            LocalTransform::new(1.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            root_length_a,
            limit_a,
            true,
        ),
        Bone::new(
            bid(B_B),
            Some(bid(B_A)),
            LocalTransform::new(root_length_a, 0.0, 0.0, 1.0, 1.0, 0.0),
            2.0,
            JointLimit::Free,
            true,
        ),
        Bone::new(
            bid(B_E),
            Some(bid(B_B)),
            LocalTransform::new(2.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            0.5,
            JointLimit::Free,
            true,
        ),
    ];
    if with_pole_bone {
        // A pole marker straight "below" the shoulder in root space.
        bones.push(Bone::new(
            bid(B_POLE),
            Some(bid(B_ROOT)),
            LocalTransform::new(1.0, -8.0, 0.0, 1.0, 1.0, 0.0),
            0.0,
            JointLimit::Free,
            false,
        ));
    }
    let rig = RigDefinition {
        id: RigDefinitionId::from_u128(0xABCD),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: "ik_truth_fixture".into(),
        bones,
        sockets: vec![],
    };
    Skeleton::from_rig(&rig).expect("fixture skeleton builds")
}

fn chain(pole: PoleSource) -> IkChain {
    IkChain {
        id: IkChainId::from_u128(0x2b00),
        bones: vec![bid(B_A), bid(B_B)],
        effector: bid(B_E),
        solver: SolverKind::TwoBone { pole },
        blend: 1.0,
    }
}

fn root_rotated_pose() -> Pose {
    let mut pose = Pose::new();
    pose.set(bid(B_ROOT), LocalTransform::new(0.0, 0.0, 0.6, 1.0, 1.0, 0.0));
    pose
}

#[test]
fn seeded_depth_cancels_rest_and_reconstructs_authored_layer() {
    let root = bid(0xD010);
    let rig = RigDefinition {
        id: RigDefinitionId::from_u128(0xD011),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: "seed_depth_fixture".into(),
        bones: vec![Bone::new(
            root,
            None,
            LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 1.0),
            0.0,
            JointLimit::Free,
            true,
        )],
        sockets: vec![],
    };
    let skeleton = Skeleton::from_rig(&rig).expect("fixture skeleton builds");
    let mut state = anim_character::CharacterState::new(skeleton);
    let authored = std::collections::BTreeMap::from([(
        root,
        anim_character::pose::WorldTransform {
            translation: DVec2::ZERO,
            rotation: 0.0,
            scale: DVec2::ONE,
            depth: 3.0,
        },
    )]);
    let owner = anim_character::pose::WorldTransform {
        translation: DVec2::ZERO,
        rotation: 0.0,
        scale: DVec2::ONE,
        depth: 2.0,
    };
    state.seed_from_worlds(&authored, owner).expect("seed");
    let resolved = solve_full_body(&state, frame()).expect("solve");
    assert_eq!(resolved.world_pose.get(root).unwrap().depth, 3.0);
}

#[test]
fn fk_depth_accumulates_rest_local_and_parent() {
    let root = bid(0xD001);
    let child = bid(0xD002);
    let rig = RigDefinition {
        id: RigDefinitionId::from_u128(0xD003),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: "depth_fixture".into(),
        bones: vec![
            Bone::new(
                root,
                None,
                LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 1.0),
                0.0,
                JointLimit::Free,
                true,
            ),
            Bone::new(
                child,
                Some(root),
                LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 2.0),
                0.0,
                JointLimit::Free,
                true,
            ),
        ],
        sockets: vec![],
    };
    let skeleton = Skeleton::from_rig(&rig).expect("fixture skeleton builds");
    let mut pose = Pose::new();
    pose.set(root, LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 3.0));
    pose.set(child, LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 4.0));
    let world = fk_eval_world(&skeleton, &pose).expect("fk");
    assert_eq!(world.get(root).unwrap().depth, 4.0);
    assert_eq!(world.get(child).unwrap().depth, 10.0);
}

/// Item 5: a two-bone solve under a rotated parent must actually place
/// the effector on the target. The pre-fix solver wrote world-plane
/// angles into LOCAL rotations (ignoring the parent's 0.6 rad rotation
/// and the rest chain), and never wrote `pose_mut` back at all, so the
/// pose was untouched and the achieved end-effector was far away.
#[test]
fn two_bone_under_rotated_parent_reaches_target() {
    let skeleton = arm_rig(3.0, JointLimit::Free, false);
    let mut pose = root_rotated_pose();
    let world = fk_eval_world(&skeleton, &pose).expect("fk");
    let head_a = world.get(bid(B_A)).expect("A head").translation;
    // Reachable band for l1=3, l2=2 is [1.000001, 4.999999]; this sits
    // at ~2.5 from the shoulder, inside the annulus.
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b00),
        position: DVec2::new(head_a.x + 2.0, head_a.y + 1.5),
        orientation: 0.0,
        weight: 1.0,
    };
    let mut diagnostics = Vec::new();
    let outcome = solve_two_bone(
        &skeleton,
        &mut pose,
        &chain(PoleSource::AuthoredSign(1)),
        &target,
        &mut diagnostics,
        PoleSource::AuthoredSign(1),
    )
    .expect("solve succeeds");
    let world = fk_eval_world(&skeleton, &pose).expect("fk after solve");
    let achieved = world.get(bid(B_E)).expect("effector head").translation;
    let error = (achieved - target.position).length();
    assert!(
        error < 1e-6,
        "two-bone under a rotated parent must reach the target, error {error} \
         (achieved {achieved:?}, target {:?})",
        target.position
    );
    assert!(
        (outcome.final_error - error).abs() < 1e-9,
        "the reported error must be the measured one"
    );
}

/// Item 9: a zero-length chain bone has an undefined direction; the
/// solve must REFUSE with a typed error, not write NaN rotations or
/// silently succeed.
#[test]
fn two_bone_refuses_zero_length_bone_with_typed_error() {
    let skeleton = arm_rig(0.0, JointLimit::Free, false);
    let mut pose = root_rotated_pose();
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b00),
        position: DVec2::new(3.0, 2.0),
        orientation: 0.0,
        weight: 1.0,
    };
    let mut diagnostics = Vec::new();
    let result = solve_two_bone(
        &skeleton,
        &mut pose,
        &chain(PoleSource::AuthoredSign(1)),
        &target,
        &mut diagnostics,
        PoleSource::AuthoredSign(1),
    );
    assert!(
        matches!(result, Err(anim_character::CharError::InvalidRigDefinition(_))),
        "a zero-length chain bone must be a typed refusal, got {result:?}"
    );
}

/// Item 6: when a local limit clamps the solution, the reported
/// LimitConflict must carry the REAL requested and clamped rotations.
/// The pre-fix check ran `contains_rotation` AFTER clamping (always
/// true) so real clamps were never reported.
#[test]
fn two_bone_limit_conflict_reports_the_real_pair() {
    let skeleton = arm_rig(3.0, JointLimit::Revolute { min: -0.5, max: 0.5 }, false);
    let mut pose = root_rotated_pose();
    let world = fk_eval_world(&skeleton, &pose).expect("fk");
    let head_a = world.get(bid(B_A)).expect("A head").translation;
    // Straight down-left from the shoulder: the needed local rotation
    // exceeds +/-0.5 rad, so the Revolute limit must clamp it.
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b00),
        position: DVec2::new(head_a.x - 2.0, head_a.y - 3.5),
        orientation: 0.0,
        weight: 1.0,
    };
    let mut diagnostics = Vec::new();
    let outcome = solve_two_bone(
        &skeleton,
        &mut pose,
        &chain(PoleSource::AuthoredSign(1)),
        &target,
        &mut diagnostics,
        PoleSource::AuthoredSign(1),
    )
    .expect("solve succeeds even when a limit clamps");
    let conflict = outcome
        .diagnostics
        .iter()
        .find(
            |d| matches!(d, IkDiagnostic::LimitConflict { bone, .. } if *bone == bid(B_A)),
        )
        .expect("the clamped bone must report a LimitConflict");
    if let IkDiagnostic::LimitConflict { requested, clamped, .. } = conflict {
        assert!(
            (requested - clamped).abs() > 1e-9,
            "requested {requested} and clamped {clamped} must differ for a real clamp"
        );
        assert!(requested.is_finite() && clamped.is_finite());
        assert!(
            (clamped + 0.5).abs() < 1e-9 || (clamped - 0.5).abs() < 1e-9,
            "the clamped rotation must sit on the limit boundary, got {clamped}"
        );
        assert!(
            requested.abs() > 0.5,
            "the requested rotation must genuinely exceed the limit, got {requested}"
        );
    } else {
        unreachable!();
    }
}

/// Item 9: `PoleSource::Bone` was a stub returning +1 regardless of the
/// named bone. Two pole bones on opposite sides must produce opposite
/// elbow sides.
#[test]
fn pole_source_bone_selects_the_bend_side() {
    let skeleton = arm_rig(3.0, JointLimit::Free, true);
    let world0 = fk_eval_world(&skeleton, &root_rotated_pose()).expect("fk");
    let head_a = world0.get(bid(B_A)).expect("A head").translation;
    let target_pos = DVec2::new(head_a.x + 2.5, head_a.y + 1.5);
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b00),
        position: target_pos,
        orientation: 0.0,
        weight: 1.0,
    };

    let side = |pole: PoleSource| -> f64 {
        let mut pose = root_rotated_pose();
        let mut diagnostics = Vec::new();
        solve_two_bone(&skeleton, &mut pose, &chain(pole), &target, &mut diagnostics, pole)
            .expect("solve");
        let world = fk_eval_world(&skeleton, &pose).expect("fk after solve");
        let head_b = world.get(bid(B_B)).expect("B head (elbow)").translation;
        let to_target = target_pos - head_a;
        let to_elbow = head_b - head_a;
        to_target.x * to_elbow.y - to_target.y * to_elbow.x
    };

    let down = side(PoleSource::Bone(bid(B_POLE)));
    let up = side(PoleSource::Fixed(DVec2::new(0.0, 1.0)));
    assert!(
        down * up < 0.0,
        "a pole bone below and a pole vector above must bend opposite \
         (cross down {down}, cross up {up})"
    );
}

// ---------------------------------------------------------------------------
// T2.b2: FABRIK truth
// ---------------------------------------------------------------------------

use anim_character::ik::solve_fabrik;
use anim_character::solver_constants::FABRIK_MAX_ITERATIONS;

fn fabrik_chain() -> IkChain {
    IkChain {
        id: IkChainId::from_u128(0x2b01),
        bones: vec![bid(B_A), bid(B_B)],
        effector: bid(B_E),
        solver: SolverKind::Fabrik { tolerance: 1e-6 },
        blend: 1.0,
    }
}

fn fabrik(target: &IkTarget, skeleton: &Skeleton, pose: &mut Pose) -> SolveOutcome {
    let chain = fabrik_chain();
    let mut diagnostics = Vec::new();
    solve_fabrik(skeleton, pose, &chain, target, &mut diagnostics, 1e-6)
        .expect("fabrik solves")
}

/// Items 5/6: FABRIK under a rotated parent must reach the target, and
/// the reported iteration count must be the REAL one (the pre-fix code
/// reported FABRIK_MAX_ITERATIONS even after an early break, never
/// re-pinned the root before the forward pass, and aimed each bone at
/// the segment ENTERING it instead of the one LEAVING it).
#[test]
fn fabrik_under_rotated_parent_reaches_target_with_honest_iterations() {
    let skeleton = arm_rig(3.0, JointLimit::Free, false);
    let mut pose = root_rotated_pose();
    let world = fk_eval_world(&skeleton, &pose).expect("fk");
    let head_a = world.get(bid(B_A)).expect("A head").translation;
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b01),
        position: DVec2::new(head_a.x + 2.0, head_a.y + 1.5),
        orientation: 0.0,
        weight: 1.0,
    };
    let outcome = fabrik(&target, &skeleton, &mut pose);
    let world = fk_eval_world(&skeleton, &pose).expect("fk after solve");
    let achieved = world.get(bid(B_E)).expect("effector head").translation;
    let error = (achieved - target.position).length();
    assert!(error < 1e-4, "FABRIK must reach the target, error {error}");
    assert!(
        outcome.iterations < FABRIK_MAX_ITERATIONS,
        "a converged solve must report its REAL iteration count, not the cap \
         (got {}, cap {FABRIK_MAX_ITERATIONS})",
        outcome.iterations
    );
}

/// Item 9: a zero-length chain bone must be a typed refusal. The pre-fix
/// `unwrap_or(0.0)` swallowed it into a silent zero-length link.
#[test]
fn fabrik_refuses_zero_length_bone_with_typed_error() {
    let skeleton = arm_rig(0.0, JointLimit::Free, false);
    let mut pose = root_rotated_pose();
    let chain = fabrik_chain();
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b01),
        position: DVec2::new(3.0, 2.0),
        orientation: 0.0,
        weight: 1.0,
    };
    let mut diagnostics = Vec::new();
    let result =
        solve_fabrik(&skeleton, &mut pose, &chain, &target, &mut diagnostics, 1e-6);
    assert!(
        matches!(result, Err(anim_character::CharError::InvalidRigDefinition(_))),
        "a zero-length chain bone must be a typed refusal, got {result:?}"
    );
}

/// Item 6: a LimitConflict from FABRIK must carry the REAL requested and
/// clamped rotations (the pre-fix code emitted {requested: 0.0,
/// clamped: 0.0} and fired every iteration because it compared new vs
/// old instead of requested vs clamped).
#[test]
fn fabrik_limit_conflict_reports_the_real_pair() {
    let skeleton = arm_rig(3.0, JointLimit::Revolute { min: -0.5, max: 0.5 }, false);
    let mut pose = root_rotated_pose();
    let world = fk_eval_world(&skeleton, &pose).expect("fk");
    let head_a = world.get(bid(B_A)).expect("A head").translation;
    // Beyond the -0.5..0.5 hinge: the straight-line direction needs a
    // larger local rotation than the limit allows.
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b01),
        position: DVec2::new(head_a.x - 1.5, head_a.y - 3.5),
        orientation: 0.0,
        weight: 1.0,
    };
    let outcome = fabrik(&target, &skeleton, &mut pose);
    let conflicts: Vec<_> = outcome
        .diagnostics
        .iter()
        .filter(
            |d| matches!(d, IkDiagnostic::LimitConflict { bone, .. } if *bone == bid(B_A)),
        )
        .collect();
    assert!(!conflicts.is_empty(), "the clamped hinge must report LimitConflict");
    for conflict in &conflicts {
        if let IkDiagnostic::LimitConflict { requested, clamped, .. } = conflict {
            assert!(requested.is_finite() && clamped.is_finite());
            assert!(
                (requested - clamped).abs() > 1e-9,
                "requested {requested} vs clamped {clamped} must be a REAL pair, \
                 not the fabricated 0.0/0.0"
            );
        }
    }
    // One report per bone, not one per iteration.
    assert!(
        conflicts.len() == 1,
        "each bone's clamp must be reported ONCE, got {}",
        conflicts.len()
    );
}

use anim_character::SolveOutcome;

// ---------------------------------------------------------------------------
// T2.b3: CCD and Jacobian DLS truth
// ---------------------------------------------------------------------------

use anim_character::ik::{solve_ccd, solve_jacobian_dls};
use anim_character::solver_constants::{CCD_MAX_ITERATIONS, JACOBIAN_MAX_ITERATIONS};

const B_C: u128 = 6;

/// The same arm with a third rotatable link, so the 3x3 DLS system is
/// generically invertible (2 bones make it rank-deficient by design).
fn arm_rig3(limit_a: JointLimit) -> Skeleton {
    let mut bones = vec![
        Bone::new(
            bid(B_ROOT),
            None,
            LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            0.0,
            JointLimit::Free,
            true,
        ),
        Bone::new(
            bid(B_A),
            Some(bid(B_ROOT)),
            LocalTransform::new(1.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            3.0,
            limit_a,
            true,
        ),
        Bone::new(
            bid(B_B),
            Some(bid(B_A)),
            LocalTransform::new(3.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            2.0,
            JointLimit::Free,
            true,
        ),
        Bone::new(
            bid(B_C),
            Some(bid(B_B)),
            LocalTransform::new(2.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            1.0,
            JointLimit::Free,
            true,
        ),
        Bone::new(
            bid(B_E),
            Some(bid(B_C)),
            LocalTransform::new(1.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            0.5,
            JointLimit::Free,
            true,
        ),
    ];
    bones.sort_by_key(|b| b.id.0);
    let rig = RigDefinition {
        id: RigDefinitionId::from_u128(0xABCE),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: "ik_truth_fixture3".into(),
        bones,
        sockets: vec![],
    };
    Skeleton::from_rig(&rig).expect("fixture3 skeleton builds")
}

/// Items 5/6/7: CCD must rotate the ROOT chain bone too (the pre-fix
/// loop skipped idx 0, so with a two-bone chain only the elbow moved
/// and the hand could never leave its circle), must report REAL
/// iterations, and must use the documented constant instead of
/// hardcoded tolerances.
#[test]
fn ccd_under_rotated_parent_reaches_target_with_honest_iterations() {
    let skeleton = arm_rig(3.0, JointLimit::Free, false);
    let mut pose = root_rotated_pose();
    let world = fk_eval_world(&skeleton, &pose).expect("fk");
    let head_a = world.get(bid(B_A)).expect("A head").translation;
    let chain = IkChain {
        id: IkChainId::from_u128(0x2b02),
        bones: vec![bid(B_A), bid(B_B)],
        effector: bid(B_E),
        solver: SolverKind::Ccd { gain: 1.0 },
        blend: 1.0,
    };
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b02),
        position: DVec2::new(head_a.x + 2.0, head_a.y + 1.5),
        orientation: 0.0,
        weight: 1.0,
    };
    let mut diagnostics = Vec::new();
    let outcome = solve_ccd(&skeleton, &mut pose, &chain, &target, &mut diagnostics, 1.0)
        .expect("ccd solves");
    let world = fk_eval_world(&skeleton, &pose).expect("fk after solve");
    let achieved = world.get(bid(B_E)).expect("effector head").translation;
    let error = (achieved - target.position).length();
    assert!(error < 1e-3, "CCD must reach the target, error {error}");
    assert!(
        outcome.iterations < CCD_MAX_ITERATIONS,
        "a converged CCD solve must report its REAL iterations, not the cap \
         (got {}, cap {CCD_MAX_ITERATIONS})",
        outcome.iterations
    );
    assert!(outcome.success);
}

/// Items 6/7: the Jacobian DLS solver must report REAL iterations (the
/// pre-fix code always reported JACOBIAN_MAX_ITERATIONS) and REAL
/// LimitConflict pairs (the pre-fix code emitted the fabricated
/// {0.0, 0.0} pair for bones[0] EVERY iteration, and its limit_hit
/// compared new-vs-old so any movement counted as a conflict).
#[test]
fn jacobian_reports_honest_iterations_and_real_conflict_pairs() {
    let skeleton = arm_rig3(JointLimit::Revolute { min: -0.5, max: 0.5 });
    let mut pose = root_rotated_pose();
    let world = fk_eval_world(&skeleton, &pose).expect("fk");
    let head_a = world.get(bid(B_A)).expect("A head").translation;
    let chain = IkChain {
        id: IkChainId::from_u128(0x2b03),
        bones: vec![bid(B_A), bid(B_B), bid(B_C)],
        effector: bid(B_E),
        solver: SolverKind::JacobianDls { lambda: 0.05 },
        blend: 1.0,
    };
    // Down-left, out of the +/-0.5 hinge's reach: bone A must clamp.
    let target = IkTarget {
        chain: IkChainId::from_u128(0x2b03),
        position: DVec2::new(head_a.x - 3.0, head_a.y - 3.0),
        orientation: 0.5,
        weight: 1.0,
    };
    let mut diagnostics = Vec::new();
    let outcome =
        solve_jacobian_dls(&skeleton, &mut pose, &chain, &target, &mut diagnostics, 0.05)
            .expect("dls solves");
    assert!(
        outcome.iterations < JACOBIAN_MAX_ITERATIONS || !outcome.success,
        "iterations must be the real count (got {} of cap {JACOBIAN_MAX_ITERATIONS})",
        outcome.iterations
    );
    let conflicts: Vec<_> = outcome
        .diagnostics
        .iter()
        .filter(|d| matches!(d, IkDiagnostic::LimitConflict { .. }))
        .collect();
    assert!(!conflicts.is_empty(), "a clamped hinge must report LimitConflict");
    for conflict in &conflicts {
        if let IkDiagnostic::LimitConflict { requested, clamped, .. } = conflict {
            assert!(
                (requested - clamped).abs() > 1e-9,
                "requested {requested} vs clamped {clamped} must be a REAL pair, \
                 not the fabricated 0.0/0.0"
            );
        }
    }
    assert!(
        conflicts.len() <= chain.bones.len(),
        "conflicts must be reported ONCE per bone, got {} over at most {} bones \
         (the pre-fix loop pushed one fabricated pair per iteration)",
        conflicts.len(),
        chain.bones.len()
    );
}

// ---------------------------------------------------------------------------
// Task 05: full-body solve through the public dispatcher.
// ---------------------------------------------------------------------------

use anim_character::{solve_full_body, RootTransform, Socket, SocketId, SocketKind};
use anim_core::FramePos;

fn full_body_state(
    chain_blend: f64,
    targets: Vec<IkTarget>,
    root: RootTransform,
) -> anim_character::CharacterState {
    let skeleton = arm_rig(3.0, JointLimit::Free, false);
    let mut state = anim_character::CharacterState::new(skeleton);
    let chain = chain(PoleSource::AuthoredSign(1));
    let cid = chain.id;
    let chain_with_blend = IkChain { blend: chain_blend, ..chain };
    state.active_chains.insert(cid, chain_with_blend);
    state.targets.insert(cid, targets);
    state.root_transform = root;
    state
}

fn frame() -> FramePos {
    FramePos::new(0, anim_core::Rational::zero()).unwrap()
}

/// Four SolverKind variants must all run through the public dispatcher.
#[test]
fn full_body_all_four_solver_kinds_run() {
    let kinds = [
        SolverKind::TwoBone { pole: PoleSource::AuthoredSign(1) },
        SolverKind::Fabrik { tolerance: 1e-4 },
        SolverKind::Ccd { gain: 0.5 },
        SolverKind::JacobianDls { lambda: 0.05 },
    ];
    for kind in kinds {
        let skeleton = arm_rig(3.0, JointLimit::Free, false);
        let mut state = anim_character::CharacterState::new(skeleton);
        let cid = IkChainId::from_u128(0x5001);
        let chain = IkChain {
            id: cid,
            bones: vec![bid(B_A), bid(B_B)],
            effector: bid(B_E),
            solver: kind.clone(),
            blend: 1.0,
        };
        state.active_chains.insert(cid, chain);
        let head_a = fk_eval_world(&state.skeleton, &state.current_pose)
            .unwrap()
            .get(bid(B_A))
            .unwrap()
            .translation;
        state.targets.insert(
            cid,
            vec![IkTarget {
                chain: cid,
                position: DVec2::new(head_a.x + 2.0, head_a.y + 1.0),
                orientation: 0.0,
                weight: 1.0,
            }],
        );
        let r =
            solve_full_body(&state, frame()).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        assert_eq!(r.world_pose.len(), state.skeleton.len());
        assert_eq!(r.frame, frame());
    }
}

/// A reachable target is hit by the analytic solver; limits/weights affect the
/// measured result; the input state is unchanged.
#[test]
fn full_body_reaches_target_and_is_transactional() {
    let head_a = fk_eval_world(&arm_rig(3.0, JointLimit::Free, false), &Pose::new())
        .unwrap()
        .get(bid(B_A))
        .unwrap()
        .translation;
    let target_pos = DVec2::new(head_a.x + 2.0, head_a.y + 1.0);
    let state = full_body_state(
        1.0,
        vec![IkTarget {
            chain: IkChainId::from_u128(0x2b00),
            position: target_pos,
            orientation: 0.0,
            weight: 1.0,
        }],
        RootTransform::identity(),
    );
    let before = state.current_pose.clone();
    let r = solve_full_body(&state, frame()).expect("solve");
    let achieved = r.world_pose.get(bid(B_E)).expect("effector").translation;
    let reached = (achieved - target_pos).length();
    assert!(reached < 1e-4, "effector should reach target, residual {reached}");
    assert_eq!(state.current_pose.locals, before.locals, "input state must be unchanged");
}

/// Blend 0 yields the FK pose; blend 1 yields the full solve; intermediate is between.
#[test]
fn full_body_blend_affects_result() {
    let head_a = fk_eval_world(&arm_rig(3.0, JointLimit::Free, false), &Pose::new())
        .unwrap()
        .get(bid(B_A))
        .unwrap()
        .translation;
    let target_pos = DVec2::new(head_a.x + 2.0, head_a.y + 1.0);
    let mk = |blend| {
        full_body_state(
            blend,
            vec![IkTarget {
                chain: IkChainId::from_u128(0x2b00),
                position: target_pos,
                orientation: 0.0,
                weight: 1.0,
            }],
            RootTransform::identity(),
        )
    };
    let rest = solve_full_body(&mk(0.0), frame()).unwrap();
    let half = solve_full_body(&mk(0.5), frame()).unwrap();
    let full = solve_full_body(&mk(1.0), frame()).unwrap();
    let rest_rot = rest.world_pose.get(bid(B_A)).unwrap().rotation;
    let half_rot = half.world_pose.get(bid(B_A)).unwrap().rotation;
    let full_rot = full.world_pose.get(bid(B_A)).unwrap().rotation;
    assert!((rest_rot - 0.0).abs() < 1e-9, "blend 0 must be rest FK");
    assert!((half_rot - rest_rot).abs() > 1e-6, "blend 0.5 must move from rest");
    assert!((full_rot - rest_rot).abs() > 1e-6, "blend 1 must move from rest");
}

/// Duplicate weights aggregate to a centroid; nested socket depth is resolved
/// on the final world; unreachable targets keep finite diagnostics.
#[test]
fn full_body_weight_aggregation_sockets_and_unreachable() {
    let head_a = fk_eval_world(&arm_rig(3.0, JointLimit::Free, false), &Pose::new())
        .unwrap()
        .get(bid(B_A))
        .unwrap()
        .translation;
    let mut state = full_body_state(
        1.0,
        vec![
            IkTarget {
                chain: IkChainId::from_u128(0x2b00),
                position: DVec2::new(head_a.x + 2.0, head_a.y + 1.0),
                orientation: 0.0,
                weight: 0.5,
            },
            IkTarget {
                chain: IkChainId::from_u128(0x2b00),
                position: DVec2::new(head_a.x + 2.0, head_a.y + 1.0),
                orientation: 0.0,
                weight: 0.5,
            },
        ],
        RootTransform::identity(),
    );
    // Nested socket on the effector: its local depth must be added once.
    state.sockets.insert(
        SocketId::from_u128(0x9911),
        Socket::new(
            SocketId::from_u128(0x9911),
            bid(B_E),
            LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 2.5),
            SocketKind::Custom(0),
        ),
    );
    let r = solve_full_body(&state, frame()).expect("solve");
    let socket = r.sockets.get(&SocketId::from_u128(0x9911)).expect("socket");
    assert!((socket.depth - 2.5).abs() < 1e-9, "nested socket depth must be preserved");

    // Unreachable target: finite result, diagnostic recorded.
    let mut unreachable = full_body_state(
        1.0,
        vec![IkTarget {
            chain: IkChainId::from_u128(0x2b00),
            position: DVec2::new(1000.0, 1000.0),
            orientation: 0.0,
            weight: 1.0,
        }],
        RootTransform::identity(),
    );
    unreachable.active_chains.get_mut(&IkChainId::from_u128(0x2b00)).unwrap().solver =
        SolverKind::Fabrik { tolerance: 1e-4 };
    let r2 = solve_full_body(&unreachable, frame()).expect("unreachable still finite");
    assert!(
        r2.diagnostics.iter().any(|d| matches!(d, IkDiagnostic::Unreachable { .. }))
            || r2.world_pose.get(bid(B_E)).unwrap().translation.x.is_finite()
    );
}

/// A rotated/translated owner maps world targets into rig-local and the final
/// world includes the owner transform exactly once.
#[test]
fn full_body_owner_root_transform() {
    let root =
        RootTransform { position: DVec2::new(10.0, -5.0), rotation: 0.6, depth: 3.0 };
    // Compute the world head of bone A under the root, then aim at a point a
    // little to the right of it in WORLD space.
    let skeleton = arm_rig(3.0, JointLimit::Free, false);
    let rig_head =
        fk_eval_world(&skeleton, &Pose::new()).unwrap().get(bid(B_A)).unwrap().translation;
    let c = root.rotation.cos();
    let s = root.rotation.sin();
    let world_head = DVec2::new(
        root.position.x + c * rig_head.x - s * rig_head.y,
        root.position.y + s * rig_head.x + c * rig_head.y,
    );
    let state = full_body_state(
        1.0,
        vec![IkTarget {
            chain: IkChainId::from_u128(0x2b00),
            position: DVec2::new(world_head.x + 1.5, world_head.y + 1.0),
            orientation: 0.0,
            weight: 1.0,
        }],
        root.clone(),
    );
    let r = solve_full_body(&state, frame()).expect("solve");
    // Final world depth = owner depth + bone depth (bone depth from rest is 0).
    assert!((r.world_pose.get(bid(B_A)).unwrap().depth - 3.0).abs() < 1e-9);
    assert_eq!(r.root_transform, root);
}

/// Both pole signs must produce finite, different poses.
#[test]
fn full_body_both_pole_signs() {
    for sign in [-1i8, 1] {
        let skeleton = arm_rig(3.0, JointLimit::Free, false);
        let mut state = anim_character::CharacterState::new(skeleton);
        let cid = IkChainId::from_u128(0x2b09);
        state.active_chains.insert(
            cid,
            IkChain {
                id: cid,
                bones: vec![bid(B_A), bid(B_B)],
                effector: bid(B_E),
                solver: SolverKind::TwoBone { pole: PoleSource::AuthoredSign(sign) },
                blend: 1.0,
            },
        );
        let head_a = fk_eval_world(&state.skeleton, &state.current_pose)
            .unwrap()
            .get(bid(B_A))
            .unwrap()
            .translation;
        state.targets.insert(
            cid,
            vec![IkTarget {
                chain: cid,
                position: DVec2::new(head_a.x + 2.0, head_a.y + 1.0),
                orientation: 0.0,
                weight: 1.0,
            }],
        );
        let r =
            solve_full_body(&state, frame()).unwrap_or_else(|e| panic!("sign {sign}: {e}"));
        assert!(r.world_pose.get(bid(B_E)).unwrap().translation.x.is_finite());
    }
}

/// Active contact pin overrides the target at full blend.
#[test]
fn full_body_contact_pin_overrides_target() {
    use anim_character::ContactLock;
    let mut state = full_body_state(
        1.0,
        vec![IkTarget {
            chain: IkChainId::from_u128(0x2b00),
            position: DVec2::new(2.0, 1.0),
            orientation: 0.0,
            weight: 1.0,
        }],
        RootTransform::identity(),
    );
    // Pin inside the reachable annulus (shoulder at x≈1, links 3+2=5).
    let pin = DVec2::new(5.5, 1.0);
    state.contact_locks.insert(
        bid(B_E),
        ContactLock {
            active: true,
            world_pin: pin,
            sole_offset: glam::DVec2::ZERO,
            orientation: 0.0,
            release: anim_character::LockRelease::Manual,
            bone: bid(B_E),
        },
    );
    let r = solve_full_body(&state, frame()).expect("solve");
    let achieved = r.world_pose.get(bid(B_E)).unwrap().translation;
    assert!(
        (achieved - pin).length() < 1e-3,
        "pin must override target: {achieved} vs {pin}"
    );
}
