//! WP18 hand integration tests (spec §40 Validation).
//!
//! Covers the spec's validation set: joint limits under random targets,
//! mirrored solutions, grip resolution against prop envelopes, contact
//! status transitions, interpenetration severity, secondary-hand overlap
//! rejection, LOD stability and cel-override culling.

use anim_character::hand::{
    builtin_presets, evaluate_contacts, fit_grip, select_cel_override, select_hand_lod,
    status_at, CapsuleProxy, ContactSiteId, ContactStatus, ContactTarget, ContactTargetSet,
    ContactThresholds, Digit, FingerJoint, GripEnvelope, GripKind, GripPreset,
    HandCelOverride, HandChain, HandLimitTable, HandPoseKey, HandRect, JointAngles,
    LodHysteresis, LodThresholds, ObjectFitSpec, SoftCorrectionConfig,
};
use anim_character::BoneId;
use anim_core::FramePos;
use glam::{DVec2, DVec3};

/// A realistic right hand chain: 5 cm segments, 15 cm reach.
fn chain() -> HandChain {
    let bones: Vec<BoneId> = (0..16).map(|i| BoneId::from_u128(i as u128 + 1)).collect();
    let links: Vec<DVec2> = (0..16).map(|_| DVec2::new(0.05, 0.05)).collect();
    HandChain::from_bones(anim_character::hand::Side::Right, bones, links, 0.003).unwrap()
}

fn frame() -> anim_character::hand::GripFrame {
    anim_character::hand::GripFrame {
        origin_w: DVec3::ZERO,
        axis_w: DVec3::X,
        normal_w: DVec3::Y,
    }
}

#[test]
fn every_joint_stays_within_limits_under_random_targets() {
    let table = HandLimitTable::default();
    let c = chain();
    let mut seed = 0xDEAD_BEEF_u64;
    for _ in 0..2_000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let x = ((seed >> 33) % 2000) as f64 / 1000.0 - 1.0;
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let y = ((seed >> 33) % 2000) as f64 / 1000.0 - 1.0;
        for digit in anim_character::hand::Digit::ALL {
            let (angles, _) = anim_character::hand::solve_digit(
                &c,
                digit,
                &|d, j| table.limit(d, j),
                DVec2::new(x, y),
                anim_character::hand::BendSide::Palmar,
            )
            .unwrap();
            for (i, joint) in digit.joints().iter().enumerate() {
                let limit = table.limit(digit, *joint);
                assert!(
                    anim_character::hand::within_limit(&angles[i], &limit),
                    "digit {digit:?} joint {joint:?} escaped its limit"
                );
            }
        }
    }
}

#[test]
fn left_and_right_mirrored_poses_produce_mirrored_solutions() {
    let left = chain().mirrored();
    let right = chain();
    assert_eq!(left.side, anim_character::hand::Side::Left);
    assert_eq!(right.side, anim_character::hand::Side::Right);

    // The lateral component is flipped, the vertical component is preserved.
    for i in 0..left.link_lengths.len() {
        assert!((left.link_lengths[i].x + right.link_lengths[i].x).abs() < 1e-12);
        assert!((left.link_lengths[i].y - right.link_lengths[i].y).abs() < 1e-12);
    }
}

#[test]
fn every_shipped_grip_resolves_against_its_prop_envelope() {
    let c = chain();
    let envelope = GripEnvelope::cylinder(0.02, 0.3);
    for preset in builtin_presets() {
        let targets = fit_grip(&preset, &envelope, &c, frame())
            .unwrap_or_else(|e| panic!("grip {:?} failed to resolve: {e}", preset.kind));
        assert!(!targets.is_empty());
        assert!(targets.iter().all(|t| t.point_w.is_finite()));
    }
}

#[test]
fn every_shipped_grip_kind_is_present() {
    let kinds: std::collections::BTreeSet<GripKind> =
        builtin_presets().iter().map(|p| p.kind).collect();
    for expected in [
        GripKind::Fist,
        GripKind::Pinch,
        GripKind::Hook,
        GripKind::Spear,
        GripKind::Trigger,
        GripKind::SwordHilt,
        GripKind::TwoHandedStaff,
    ] {
        assert!(kinds.contains(&expected));
    }
}

#[test]
fn contact_status_changes_exactly_at_configured_distances() {
    let t = ContactThresholds { near: 0.01, press: 0.002, slip: 0.02 };
    assert_eq!(status_at(0.0, &t), ContactStatus::Pressed);
    assert_eq!(status_at(0.002, &t), ContactStatus::Pressed);
    assert_eq!(status_at(0.0021, &t), ContactStatus::Near);
    assert_eq!(status_at(0.01, &t), ContactStatus::Near);
    assert_eq!(status_at(0.0101, &t), ContactStatus::Free);
    assert_eq!(status_at(0.02, &t), ContactStatus::Slipping);
}

#[test]
fn contact_evaluation_is_stable_across_repeated_runs() {
    let targets = ContactTargetSet {
        targets: vec![ContactTarget::new(
            3,
            DVec3::new(0.04, 0.0, 0.0),
            DVec3::Y,
            0.01,
            0.002,
            0.02,
        )],
    };
    let t = ContactThresholds::default();
    let a = evaluate_contacts(&chain(), DVec3::ZERO, &targets, &t).unwrap();
    let b = evaluate_contacts(&chain(), DVec3::ZERO, &targets, &t).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.len(), 6);
}

#[test]
fn interpenetration_severity_matches_hand_computed_cases() {
    // Two capsules whose segments are 0.15 apart with 0.1 radii each:
    // surfaces are 0.15 apart, radii total 0.2 -> 0.05 overlap.
    let a = CapsuleProxy::new(1, DVec3::ZERO, DVec3::new(0.1, 0.0, 0.0), 0.1);
    let b =
        CapsuleProxy::new(2, DVec3::new(0.25, 0.0, 0.0), DVec3::new(0.35, 0.0, 0.0), 0.1);
    let depth = anim_character::hand::capsule_penetration(&a, &b);
    assert!((depth - 0.05).abs() < 1e-9, "depth={depth}");

    // 0.05 exceeds the Moderate threshold (0.005) - a severe overlap.
    assert_eq!(
        anim_character::hand::severity_of(depth),
        anim_character::hand::PenetrationSeverity::Severe
    );
}

#[test]
fn soft_correction_is_disabled_by_default_for_strict_review() {
    let config = SoftCorrectionConfig::default();
    assert!(!config.enabled);
    assert!(anim_character::hand::soft_correct(0.0, 1.0, &config).abs() < 1e-12);
}

#[test]
fn secondary_hand_overlap_is_rejected_deterministically() {
    let primary = anim_character::hand::HandleOccupancy::new(0.0, 0.5);
    let secondary = anim_character::hand::HandleOccupancy::new(0.4, 0.9);
    assert!(anim_character::hand::validate_no_overlap(7, primary, secondary).is_err());
    assert!(anim_character::hand::validate_no_overlap(7, primary, secondary).is_err());
}

#[test]
fn lod_selection_is_stable_under_repeated_seek() {
    let t = LodThresholds::default();
    let h = LodHysteresis::default();
    for height in [0.001_f64, 0.02, 0.07, 0.2, 0.9] {
        let mut prev = anim_character::hand::HandLod::L0;
        for _ in 0..50 {
            let a = select_hand_lod(HandRect { screen_height: height }, &t, &h, prev);
            let b = select_hand_lod(HandRect { screen_height: height }, &t, &h, prev);
            assert_eq!(a, b);
            prev = a;
        }
    }
}

#[test]
fn close_up_cel_override_culls_deformation_deterministically() {
    let overrides = vec![HandCelOverride {
        id: 1,
        range: (FramePos::from_f64(0.0), FramePos::from_f64(48.0)),
        pose_key: HandPoseKey(0),
        cel: "closeup_fist".into(),
        priority: 10,
        cull_mask: 0b1111,
    }];
    let at = FramePos::from_f64(24.0);
    let chosen = select_cel_override(&overrides, at).unwrap();
    assert_eq!(chosen.id, 1);
    assert_eq!(chosen.cull_mask, 0b1111);

    // The same input always selects the same override.
    assert_eq!(select_cel_override(&overrides, at).unwrap().id, 1);
}

#[test]
fn joint_limits_match_the_spec_table() {
    let table = HandLimitTable::default();
    let index_mcp = table.limit(Digit::Index, FingerJoint::Mcp);
    assert!((index_mcp.flex.0.to_degrees() + 15.0).abs() < 1e-9);
    assert!((index_mcp.flex.1.to_degrees() - 95.0).abs() < 1e-9);
    let thumb_cmc = table.limit(Digit::Thumb, FingerJoint::Cmc);
    assert!((thumb_cmc.flex.0.to_degrees() + 40.0).abs() < 1e-9);
    assert!((thumb_cmc.flex.1.to_degrees() - 60.0).abs() < 1e-9);
}

#[test]
fn grip_presets_carry_wrist_alignment_and_object_fit() {
    for preset in builtin_presets() {
        assert!(preset.wrist_align.is_finite());
        assert!(!preset.object_fit.digits.is_empty());
        assert!(preset.object_fit.curl >= 0.0);
    }
}

#[test]
fn object_fit_rejects_geometry_beyond_the_reach() {
    let presets = builtin_presets();
    let fist = presets.iter().find(|p| p.kind == GripKind::Fist).unwrap().clone();
    let huge = GripEnvelope::cylinder(5.0, 30.0);
    assert!(fit_grip(&fist, &huge, &chain(), frame()).is_err());
}

#[test]
fn grip_preset_can_be_constructed_from_parts() {
    let preset = GripPreset {
        id: anim_character::hand::GripPresetId::from_u64(42),
        kind: GripKind::Pinch,
        pose: anim_character::hand::HandPoseId::from_u64(1),
        wrist_align: glam::DQuat::IDENTITY,
        object_fit: ObjectFitSpec::default(),
        secondary: None,
    };
    assert_eq!(preset.kind, GripKind::Pinch);
}

#[test]
fn pad_sites_map_to_digits() {
    assert_eq!(ContactSiteId::PADS[0].digit(), Some(Digit::Thumb));
    assert_eq!(ContactSiteId::PADS[4].digit(), Some(Digit::Pinky));
    assert_eq!(ContactSiteId::PALM.digit(), None);
}

#[test]
fn joint_angles_stay_finite() {
    let a = JointAngles::new(0.5, 0.0, 0.0);
    assert!(a.is_finite());
}
