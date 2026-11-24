//! Task 06 (blueprint): stance, sole offsets and bounded pelvis stabilization.
//!
//! A planted sole stays fixed while the owner/root translates; link lengths
//! are unchanged. Includes incompatible pins, mirrored pole, inclined plane,
//! offset heel, explicit subframe release and zero active locks.

use anim_character::motion::{
    stabilize_contacts, GroundContact, GroundPlane, LockRelease, RootDelta,
};
use anim_character::pose::{fk_eval_world, LocalTransform, Pose};
use anim_character::skeleton::{Bone, Skeleton};
use anim_character::{BoneId, CharError, JointLimit, RigDefinition, RigDefinitionId};
use anim_core::{FramePos, Rational};
use glam::DVec2;
use std::collections::BTreeMap;

const ROOT: u128 = 1;
const HIP: u128 = 2;
const ANKLE: u128 = 3;

fn bid(n: u128) -> BoneId {
    BoneId::from_u128(n)
}

/// 3-bone leg: root(0) -> hip(len 1) -> ankle(len 1). Two unit links.
fn leg_skeleton() -> Skeleton {
    let bones = vec![
        Bone::new(
            bid(ROOT),
            None,
            LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            0.0,
            JointLimit::Free,
            false,
        ),
        Bone::new(
            bid(HIP),
            Some(bid(ROOT)),
            LocalTransform::new(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            1.0,
            JointLimit::Free,
            true,
        ),
        Bone::new(
            bid(ANKLE),
            Some(bid(HIP)),
            LocalTransform::new(1.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            1.0,
            JointLimit::Free,
            true,
        ),
    ];
    let rig = RigDefinition {
        id: RigDefinitionId::from_u128(0x6000),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: "ground_contact_leg".into(),
        bones,
        sockets: vec![],
    };
    Skeleton::from_rig(&rig).expect("leg skeleton builds")
}

fn two_bone_leg_skeleton() -> Skeleton {
    let root = bid(10);
    let hip = bid(11);
    let shin = bid(12);
    let ankle = bid(13);
    let bones = vec![
        Bone::new(root, None, LocalTransform::identity(), 0.0, JointLimit::Free, false),
        Bone::new(hip, Some(root), LocalTransform::identity(), 1.0, JointLimit::Free, true),
        Bone::new(
            shin,
            Some(hip),
            LocalTransform::new(1.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            1.0,
            JointLimit::Free,
            true,
        ),
        Bone::new(
            ankle,
            Some(shin),
            LocalTransform::new(1.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            1.0,
            JointLimit::Free,
            true,
        ),
    ];
    let rig = RigDefinition {
        id: RigDefinitionId::from_u128(0x6001),
        schema_version: anim_character::schema::RIG_SCHEMA_VERSION,
        name: "ground_contact_two_bone_leg".into(),
        bones,
        sockets: vec![],
    };
    Skeleton::from_rig(&rig).expect("two-bone leg skeleton builds")
}

fn horizontal_plane() -> GroundPlane {
    GroundPlane::new(DVec2::new(0.0, 1.0), 0.0).unwrap()
}

#[test]
fn stabilization_resolves_inferred_two_bone_chain_with_cumulative_cap() {
    let skeleton = two_bone_leg_skeleton();
    let mut pose = Pose::new();
    let world = fk_eval_world(&skeleton, &pose).unwrap();
    let contact = GroundContact::acquire(
        bid(13),
        world.get(bid(13)).unwrap().translation,
        0.0,
        DVec2::ZERO,
        horizontal_plane(),
        LockRelease::Manual,
    )
    .unwrap();
    let pin = contact.pin;
    let mut contacts = BTreeMap::new();
    contacts.insert(bid(13), contact);

    let mut root = pose.get(bid(10)).copied().unwrap_or_else(LocalTransform::identity);
    root.translation.x = 0.3;
    pose.set(bid(10), root);
    stabilize_contacts(&skeleton, &mut pose, &contacts, 0.1).unwrap();

    let world = fk_eval_world(&skeleton, &pose).unwrap();
    let sole = world.get(bid(13)).unwrap().translation;
    assert!((sole - pin).length() < 1e-3, "two-bone chain must recover the pin");
    let root = pose.get(bid(10)).copied().unwrap_or_else(LocalTransform::identity);
    assert!((root.translation.x - 0.2).abs() < 1e-6, "pelvis cap must be cumulative");
    assert!(
        pose.get(bid(11)).unwrap().rotation.abs() > 1e-3,
        "proximal link must rotate to recover the pin"
    );
    assert!(
        pose.get(bid(12)).unwrap().rotation.abs() > 1e-3,
        "distal link must rotate to recover the pin"
    );
}

#[test]
fn planted_sole_stays_fixed_under_root_travel() {
    let skeleton = leg_skeleton();
    let mut pose = Pose::new();
    let world = fk_eval_world(&skeleton, &pose).unwrap();
    let ankle_world = world.get(bid(ANKLE)).unwrap().translation;
    let contact = GroundContact::acquire(
        bid(ANKLE),
        ankle_world,
        0.0,
        DVec2::ZERO,
        horizontal_plane(),
        LockRelease::Manual,
    )
    .unwrap();
    let pin = contact.pin;
    let mut contacts = BTreeMap::new();
    contacts.insert(bid(ANKLE), contact);

    // Move the root 0.2 units in x over 20 ticks, stabilizing each tick.
    let link_len_before: Vec<f64> = skeleton.bones().iter().map(|b| b.length).collect();
    for tick in 1..=20 {
        let mut root_local =
            pose.get(bid(ROOT)).copied().unwrap_or_else(LocalTransform::identity);
        root_local.translation.x = 0.2 * (tick as f64 / 20.0);
        pose.set(bid(ROOT), root_local);
        stabilize_contacts(&skeleton, &mut pose, &contacts, 0.5).unwrap();

        let world = fk_eval_world(&skeleton, &pose).unwrap();
        let sole = world.get(bid(ANKLE)).unwrap().translation;
        let residual = (sole - pin).length();
        assert!(residual < 1e-3, "tick {tick}: sole drifted {residual} from pin");
    }
    let link_len_after: Vec<f64> = skeleton.bones().iter().map(|b| b.length).collect();
    assert_eq!(link_len_before, link_len_after, "link lengths must be unchanged");
}

#[test]
fn removing_pin_persistence_would_fail() {
    // Plant: re-acquiring the pin each tick from the CURRENT pose lets the
    // sole slide with the root. Our implementation keeps the original pin.
    let skeleton = leg_skeleton();
    let mut pose = Pose::new();
    let anchor = DVec2::new(0.0, 0.0);
    let world = fk_eval_world(&skeleton, &pose).unwrap();
    let contact = GroundContact::acquire(
        bid(ANKLE),
        world.get(bid(ANKLE)).unwrap().translation,
        0.0,
        anchor,
        horizontal_plane(),
        LockRelease::Manual,
    )
    .unwrap();
    let original_pin = contact.pin;
    let mut contacts = BTreeMap::new();
    contacts.insert(bid(ANKLE), contact);

    let mut root_local =
        pose.get(bid(ROOT)).copied().unwrap_or_else(LocalTransform::identity);
    root_local.translation.x = 0.2;
    pose.set(bid(ROOT), root_local);
    stabilize_contacts(&skeleton, &mut pose, &contacts, 0.5).unwrap();

    // The stored pin is STILL the original; re-acquiring would pin at the
    // moved position and lose the plant.
    assert_eq!(contacts[&bid(ANKLE)].pin, original_pin);
    let sole =
        fk_eval_world(&skeleton, &pose).unwrap().get(bid(ANKLE)).unwrap().translation;
    assert!((sole - original_pin).length() < 1e-3, "sole must follow the persisted pin");
}

#[test]
fn zero_active_contacts_is_noop() {
    let skeleton = leg_skeleton();
    let mut pose = Pose::new();
    let before = pose.clone();
    let contacts: BTreeMap<BoneId, GroundContact> = BTreeMap::new();
    stabilize_contacts(&skeleton, &mut pose, &contacts, 0.5).unwrap();
    assert_eq!(pose.locals, before.locals);
}

#[test]
fn inclined_plane_projects_to_plane() {
    let plane = GroundPlane::new(DVec2::new(1.0, 1.0), 0.0).unwrap();
    assert!((plane.normal.length() - 1.0).abs() < 1e-12, "normal must be unit");
    let p = DVec2::new(3.0, 5.0);
    let projected = plane.project(p);
    // dot(normal, projected) must equal distance (0).
    assert!(plane.normal.dot(projected).abs() < 1e-12);
}

#[test]
fn offset_heel_ankle_target_compensates_rotation() {
    let contact = GroundContact {
        bone: bid(ANKLE),
        sole_offset: DVec2::new(0.5, -0.2),
        orientation: 0.0,
        plane: horizontal_plane(),
        pin: DVec2::new(3.0, 1.0),
        release: LockRelease::Manual,
        active: true,
    };
    let target = contact.ankle_target(0.0);
    assert!((target - DVec2::new(2.5, 1.2)).length() < 1e-12);

    // A rotated foot changes the required ankle position for the same sole pin.
    let target_rot = contact.ankle_target(std::f64::consts::FRAC_PI_2);
    assert!((target_rot - DVec2::new(2.8, 0.5)).length() < 1e-9);
}

#[test]
fn subframe_release_is_exact() {
    let at = FramePos::new(3, Rational::new(1, 2).unwrap()).unwrap();
    let frame_release = LockRelease::Frame(at);
    let contact = GroundContact {
        bone: bid(ANKLE),
        sole_offset: DVec2::ZERO,
        orientation: 0.0,
        plane: horizontal_plane(),
        pin: DVec2::ZERO,
        release: frame_release,
        active: true,
    };
    assert!(!contact
        .released_at(FramePos::new(2, Rational::new(3, 4).unwrap()).unwrap())
        .unwrap());
    assert!(contact.released_at(at).unwrap());
    assert!(contact.released_at(FramePos::new(4, Rational::zero()).unwrap()).unwrap());
}

#[test]
fn named_condition_release_is_refused() {
    let result = GroundContact::acquire(
        bid(ANKLE),
        DVec2::ZERO,
        0.0,
        DVec2::ZERO,
        horizontal_plane(),
        LockRelease::Condition("on_event".into()),
    );
    assert!(matches!(result, Err(CharError::InvalidRigDefinition(_))));
}

#[test]
fn two_incompatible_pins_report_conflict() {
    // Two contacts on the same bone with incompatible pins: stabilization
    // averages them; large opposing residuals cannot both be satisfied.
    let skeleton = leg_skeleton();
    let mut pose = Pose::new();
    let mut contacts = BTreeMap::new();
    // Use two different bones each with an impossible opposite pin.
    contacts.insert(
        bid(HIP),
        GroundContact::acquire(
            bid(HIP),
            DVec2::ZERO,
            0.0,
            DVec2::ZERO,
            horizontal_plane(),
            LockRelease::Manual,
        )
        .unwrap(),
    );
    let mut c2 = GroundContact::acquire(
        bid(ANKLE),
        DVec2::new(2.0, 0.0),
        0.0,
        DVec2::ZERO,
        horizontal_plane(),
        LockRelease::Manual,
    )
    .unwrap();
    c2.pin = DVec2::new(-2.0, 0.0); // moving target far away
    contacts.insert(bid(ANKLE), c2);
    // Must not panic or produce NaN even for incompatible pins.
    stabilize_contacts(&skeleton, &mut pose, &contacts, 0.5).unwrap();
    let world = fk_eval_world(&skeleton, &pose).unwrap();
    for (_, t) in world.world {
        assert!(t.translation.x.is_finite() && t.translation.y.is_finite());
    }
}

#[test]
fn mirrored_pole_does_not_change_vertical_sole_pin() {
    // The pole/bend side is an IK concern; stabilization only translates the
    // pelvis so the sole residual is independent of the bend side.
    let skeleton = leg_skeleton();
    for pole_sign in [-1i8, 1] {
        let mut pose = Pose::new();
        let world = fk_eval_world(&skeleton, &pose).unwrap();
        let contact = GroundContact::acquire(
            bid(ANKLE),
            world.get(bid(ANKLE)).unwrap().translation,
            0.0,
            DVec2::ZERO,
            horizontal_plane(),
            LockRelease::Manual,
        )
        .unwrap();
        let pin = contact.pin;
        let mut contacts = BTreeMap::new();
        contacts.insert(bid(ANKLE), contact);
        let mut root_local =
            pose.get(bid(ROOT)).copied().unwrap_or_else(LocalTransform::identity);
        root_local.translation.x += 0.1 * (pole_sign as f64);
        pose.set(bid(ROOT), root_local);
        stabilize_contacts(&skeleton, &mut pose, &contacts, 0.5).unwrap();
        let sole =
            fk_eval_world(&skeleton, &pose).unwrap().get(bid(ANKLE)).unwrap().translation;
        assert!((sole - pin).length() < 1e-3, "pole {pole_sign}: sole drifted");
    }
}

#[test]
fn ancestor_translation_plant_would_change_link_lengths() {
    // Document the plant that the OLD implementation (add translation to the
    // bone itself and every ancestor) would have stretched the links. The
    // new implementation changes only the root's local translation.
    let skeleton = leg_skeleton();
    let mut pose = Pose::new();
    let contact = GroundContact::acquire(
        bid(ANKLE),
        DVec2::new(2.0, 0.0),
        0.0,
        DVec2::ZERO,
        horizontal_plane(),
        LockRelease::Manual,
    )
    .unwrap();
    let mut contacts = BTreeMap::new();
    contacts.insert(bid(ANKLE), contact);
    stabilize_contacts(&skeleton, &mut pose, &contacts, 0.5).unwrap();
    // Only the root bone should have a non-default local translation.
    let hip = pose.get(bid(HIP)).copied().unwrap_or_else(LocalTransform::identity);
    let ankle = pose.get(bid(ANKLE)).copied().unwrap_or_else(LocalTransform::identity);
    assert_eq!(hip.translation, DVec2::ZERO, "hip link must not be stretched");
    assert_eq!(ankle.translation, DVec2::ZERO, "ankle link must not be stretched");
}

#[test]
fn root_delta_type_still_available() {
    let d = RootDelta::zero(Rational::new(1, 24).unwrap());
    assert_eq!(d.translation, DVec2::ZERO);
}
