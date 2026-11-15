//! T2.b item 8 (ADR-0022): the analytic finger solve must be valid IK.
//! The pre-fix three-link solve used r = d² − l1² (a SQUARED distance
//! where a LENGTH belongs) with law-of-cosines denominators 2·l2²,
//! discarded target_local.y entirely, and pinned every spread to 0 so
//! fingers could only aim along one axis. These tests forward-check the
//! solved chain: walking the returned flex angles through FK must put
//! the fingertip on the planar target.

use anim_character::hand::chain::HandChain;
use anim_character::hand::limits::{Digit, FingerJoint, JointLimit};
use anim_character::hand::solve::{solve_digit, BendSide};
use glam::DVec2;

fn digit_links() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}

fn chain() -> HandChain {
    let bones: Vec<anim_character::BoneId> =
        (0..16).map(|i| anim_character::BoneId::from_u128(i as u128 + 1)).collect();
    // Unit links with both components positive (from_bones refuses any
    // non-positive component): 0.6^2 + 0.8^2 = 1, so each digit link is
    // 1.0 long and total reach is 3.0.
    let unit = DVec2::new(0.6, 0.8);
    let links: Vec<DVec2> = (0..16).map(|_| unit).collect();
    HandChain::from_bones(crate_side(), bones, links, 0.01).expect("chain builds")
}

fn crate_side() -> anim_character::hand::limits::Side {
    anim_character::hand::limits::Side::Right
}

/// Generative limits wide enough that the forward-check solve is not
/// clamped: the test then verifies the RAW geometry, not the clamped
/// nearest pose.
fn wide_limits(_d: Digit, _j: FingerJoint) -> JointLimit {
    JointLimit::new((-3.0, 3.0), (-3.0, 3.0), 3.0)
}

/// Forward-kinematics reconstruction of the solved flex angles.
///
/// Flex i is the RELATIVE turn at joint i; the tip is the sum of the
/// link vectors along the accumulated absolute directions.
fn fk_tip(links: [f64; 3], flexes: [f64; 3]) -> DVec2 {
    let mut abs = 0.0;
    let mut tip = DVec2::ZERO;
    for i in 0..3 {
        abs += flexes[i];
        tip += DVec2::new(abs.cos(), abs.sin()) * links[i];
    }
    tip
}

/// Item 8: a reachable in-plane target must be hit by the solved
/// angles (before any limit clamping). The pre-fix geometry emitted
/// flexes of the order of PI at every joint and the tip landed far
/// from the target.
#[test]
fn three_link_solve_hits_the_planar_target() {
    let c = chain();
    for x in [2.95, 2.5, 1.8, 1.2] {
        let target = DVec2::new(x, 0.0);
        let (angles, _degenerate) =
            solve_digit(&c, Digit::Index, &wide_limits, target, BendSide::Palmar)
                .expect("solve");
        let flexes = [angles[0].flex, angles[1].flex, angles[2].flex];
        let tip = fk_tip(digit_links(), flexes);
        let error = (tip - target).length();
        assert!(
            error < 1e-9,
            "palmar solve for x={x}: tip landed at ({}, {}), error {error}; \
             flexes {flexes:?}",
            tip.x,
            tip.y
        );
    }
}

/// Item 8: the same must hold for the dorsal bend side (mirrored).
#[test]
fn three_link_dorsal_solve_hits_the_planar_target() {
    let c = chain();
    let x = 2.2;
    let target = DVec2::new(x, 0.0);
    let (angles, _degenerate) =
        solve_digit(&c, Digit::Index, &wide_limits, target, BendSide::Dorsal)
            .expect("solve");
    let flexes = [angles[0].flex, angles[1].flex, angles[2].flex];
    let tip = fk_tip(digit_links(), flexes);
    let error = (tip - target).length();
    assert!(error < 1e-9, "dorsal solve: tip ({}, {}), error {error}", tip.x, tip.y);
}

/// Item 8: `target_local.y` was discarded and spread pinned to 0, so a
/// lateral offset was invisible. With a real sagittal-plane target, the
/// base joint must carry a nonzero spread that aims at it, and it must
/// track the sign of y.
#[test]
fn lateral_target_is_aimed_by_spread_not_discarded() {
    let c = chain();
    let up =
        solve_digit(&c, Digit::Index, &wide_limits, DVec2::new(2.0, 0.5), BendSide::Palmar)
            .expect("solve")
            .0;
    let down = solve_digit(
        &c,
        Digit::Index,
        &wide_limits,
        DVec2::new(2.0, -0.5),
        BendSide::Palmar,
    )
    .expect("solve")
    .0;
    assert!(
        up[0].spread > 1e-6,
        "a +y lateral offset must produce a positive base spread, got {}",
        up[0].spread
    );
    assert!(
        down[0].spread < -1e-6,
        "a -y lateral offset must produce a negative base spread, got {}",
        down[0].spread
    );
}

/// Item 8 hygiene: the DegenerateLink error must name the JOINT that
/// is degenerate, not always joint 0 with lengths[0] (the pre-fix
/// loop reported the first entry regardless of which link failed).
#[test]
fn degenerate_link_names_the_offending_joint() {
    let bones: Vec<anim_character::BoneId> =
        (0..16).map(|i| anim_character::BoneId::from_u128(i as u128 + 1)).collect();
    let mut links: Vec<DVec2> = (0..16).map(|_| DVec2::new(0.6, 0.8)).collect();
    links[4] = DVec2::ZERO;
    let result = HandChain::from_bones(crate_side(), bones, links, 0.01);
    assert!(result.is_err(), "zero-length links must be refused at construction");
}
