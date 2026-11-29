//! Character schema validation tests (blueprint task 03).
//!
//! These tests are the acceptance criteria for the saved character binding
//! schema: a valid non-consecutive UUID rig, missing/cyclic bone, zero
//! segment on active chain, duplicate ownership, reversed keys, bad solver
//! params, wrong foot, and a round-trip of a pre-feature saved document.

use std::collections::BTreeMap;

use anim_core::{FramePos, FrameRate, NodeId, ProjectId, SceneId};
use anim_project::schema::character::*;
use anim_project::schema::skin::{
    SkinBindingV1, SkinBone, SkinInfluence, SkinVertex, WireMatrix3, SKIN_BINDING_VERSION,
};
use anim_project::{load_document, save_atomic, ProjectDocument, SceneData};
use uuid::Uuid;

fn base_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    doc.project_id = ProjectId::from_u128(0xC0FF_EE00_0000_0000_0000_0000_0000_0001);
    doc
}

fn scene(name: &str) -> SceneData {
    SceneData::new(name)
}

fn pivot(node: u128) -> NodeId {
    NodeId::from_u128(node)
}

fn rest(x: f64, y: f64, rot: f64, depth: f64) -> BoneRest {
    BoneRest { x, y, rotation: rot, depth }
}

fn bone(
    parent: Option<NodeId>,
    rest: BoneRest,
    length: f64,
    limit: WireJointLimit,
    deform: bool,
) -> CharacterBone {
    CharacterBone { parent, rest, length, limit, deform }
}

fn socket_local(x: f64, y: f64, rot: f64, sx: f64, sy: f64, depth: f64) -> SocketLocal {
    SocketLocal { x, y, rotation: rot, scale_x: sx, scale_y: sy, depth }
}

#[test]
fn valid_nonconsecutive_uuids_passes() {
    let mut sc = scene("valid");
    let owner = pivot(0x1000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "owner".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );

    let root = pivot(0x1100);
    let thigh = pivot(0x1200);
    let shin = pivot(0x1300);
    let foot = pivot(0x1400);

    for (id, n, parent) in [
        (root, "root", None),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            anim_project::NodeData {
                name: n.into(),
                parent,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0001),
        root,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    binding.bones.insert(
        root,
        bone(None, rest(0.0, 0.0, 0.0, 0.0), 0.0, WireJointLimit::Fixed, false),
    );
    binding.bones.insert(
        thigh,
        bone(
            Some(root),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    binding.bones.insert(
        shin,
        bone(
            Some(thigh),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.1, max: 0.0 },
            true,
        ),
    );
    binding.bones.insert(
        foot,
        bone(
            Some(shin),
            rest(0.0, 3.0, 0.0, 0.0),
            3.0,
            WireJointLimit::Revolute { min: -0.3, max: 0.3 },
            true,
        ),
    );

    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0001);
    binding.chains.insert(
        chain_id,
        IkChainSpec {
            bones: vec![thigh, shin],
            effector: foot,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );

    binding.targets.insert(
        chain_id,
        vec![
            IkTargetKey {
                at: FramePos::from_f64(0.0),
                x: 1.0,
                y: 0.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
            IkTargetKey {
                at: FramePos::from_f64(12.0),
                x: -1.0,
                y: 0.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
        ],
    );

    binding.contacts.insert(
        foot,
        vec![ContactSpan {
            start: FramePos::from_f64(0.0),
            end: FramePos::from_f64(24.0),
            normal_x: 0.0,
            normal_y: 1.0,
            plane_distance: 0.0,
            pin: Some(ContactPin { x: 0.0, y: 0.0 }),
        }],
    );

    binding.sockets.insert(
        Uuid::from_u128(0xFEED_FACE_0000_0000_0000_0000_0000_0001),
        SocketSpec {
            bone: foot,
            local: socket_local(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            kind: WireSocketKind::Foot { is_left: true },
        },
    );

    sc.characters.insert(owner, binding);
    let mut doc = base_doc();
    let scene_id = SceneId::from_u128(0xBABE_0000_0000_0000_0000_0000_0000_0001);
    doc.scenes.insert(scene_id, sc);
    anim_project::validate_document(&doc).expect("valid nonconsecutive UUID fixture");
}

#[test]
fn missing_bone_parent_fails() {
    let mut sc = scene("missing_parent");
    let owner = pivot(0x2000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "o".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    let thigh = pivot(0x2100);
    sc.nodes.insert(
        thigh,
        anim_project::NodeData {
            name: "thigh".into(),
            parent: Some(owner),
            asset: None,
            properties: BTreeMap::new(),
        },
    );

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0002),
        root: thigh,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    binding.bones.insert(
        thigh,
        bone(
            Some(pivot(0xDEAD)),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    sc.characters.insert(owner, binding);
    let mut doc = base_doc();
    doc.scenes.insert(SceneId::from_u128(1), sc);
    let err = anim_project::validate_document(&doc).expect_err("missing parent must fail");
    assert!(err.to_string().contains("parent"));
}

#[test]
fn cyclic_bone_fails() {
    let mut sc = scene("cycle");
    let owner = pivot(0x3000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "o".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    let a = pivot(0x3100);
    let b = pivot(0x3200);
    // Scene has the same cycle as the binding will declare: a's parent is b, b's parent is a
    sc.nodes.insert(
        a,
        anim_project::NodeData {
            name: "a".into(),
            parent: Some(b),
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    sc.nodes.insert(
        b,
        anim_project::NodeData {
            name: "b".into(),
            parent: Some(a),
            asset: None,
            properties: BTreeMap::new(),
        },
    );

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0003),
        root: a,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    binding.bones.insert(
        a,
        bone(
            Some(b),
            rest(0.0, 0.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    binding.bones.insert(
        b,
        bone(
            Some(a),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );

    sc.characters.insert(owner, binding);
    let mut doc = base_doc();
    doc.scenes.insert(SceneId::from_u128(1), sc);
    let err = anim_project::validate_document(&doc).expect_err("cycle must fail");
    eprintln!("Validation error: {err}");
    assert!(err.to_string().contains("cycle"));
}

#[test]
fn zero_segment_on_active_chain_fails() {
    let mut sc = scene("zero_len");
    let owner = pivot(0x4000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "o".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    let thigh = pivot(0x4100);
    let shin = pivot(0x4200);
    let foot = pivot(0x4300);
    // thigh is the rig root, so its scene parent must be None
    for (id, n, p) in [
        (owner, "o", None),
        (thigh, "thigh", None),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            anim_project::NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0004),
        root: thigh,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    binding.bones.insert(
        thigh,
        bone(
            None,
            rest(0.0, 5.0, 0.0, 0.0),
            0.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    binding.bones.insert(
        shin,
        bone(
            Some(thigh),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.1, max: 0.0 },
            true,
        ),
    );
    binding.bones.insert(
        foot,
        bone(
            Some(shin),
            rest(0.0, 3.0, 0.0, 0.0),
            3.0,
            WireJointLimit::Revolute { min: -0.3, max: 0.3 },
            true,
        ),
    );

    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0002);
    binding.chains.insert(
        chain_id,
        IkChainSpec {
            bones: vec![thigh, shin],
            effector: foot,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );

    sc.characters.insert(owner, binding);
    let mut doc = base_doc();
    doc.scenes.insert(SceneId::from_u128(1), sc);
    let err = anim_project::validate_document(&doc).expect_err("zero length must fail");
    eprintln!("Validation error: {err}");
    assert!(err.to_string().contains("length"));
}

#[test]
fn duplicate_pivot_ownership_fails() {
    let mut sc = scene("dup_owner");
    let owner1 = pivot(0x5000);
    let owner2 = pivot(0x5001);
    for o in [owner1, owner2] {
        sc.nodes.insert(
            o,
            anim_project::NodeData {
                name: format!("o{}", o.0.as_u128()),
                parent: None,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    let shared = pivot(0x5100);
    sc.nodes.insert(
        shared,
        anim_project::NodeData {
            name: "shared".into(),
            parent: Some(owner1),
            asset: None,
            properties: BTreeMap::new(),
        },
    );

    let mut b1 = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0005),
        root: shared,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };
    b1.bones.insert(
        shared,
        bone(None, rest(0.0, 0.0, 0.0, 0.0), 5.0, WireJointLimit::Fixed, false),
    );

    let mut b2 = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0006),
        root: shared,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };
    b2.bones.insert(
        shared,
        bone(None, rest(0.0, 0.0, 0.0, 0.0), 5.0, WireJointLimit::Fixed, false),
    );

    sc.characters.insert(owner1, b1);
    sc.characters.insert(owner2, b2);
    let mut doc = base_doc();
    doc.scenes.insert(SceneId::from_u128(1), sc);
    let err =
        anim_project::validate_document(&doc).expect_err("duplicate ownership must fail");
    assert!(err.to_string().contains("already owned"));
}

#[test]
fn reversed_target_keys_fails() {
    let mut sc = scene("rev_keys");
    let owner = pivot(0x6000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "o".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    let thigh = pivot(0x6100);
    let shin = pivot(0x6200);
    let foot = pivot(0x6300);
    for (id, n, p) in [
        (owner, "o", None),
        (thigh, "thigh", Some(owner)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            anim_project::NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0007),
        root: thigh,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    binding.bones.insert(
        thigh,
        bone(
            None,
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    binding.bones.insert(
        shin,
        bone(
            Some(thigh),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.1, max: 0.0 },
            true,
        ),
    );
    binding.bones.insert(
        foot,
        bone(
            Some(shin),
            rest(0.0, 3.0, 0.0, 0.0),
            3.0,
            WireJointLimit::Revolute { min: -0.3, max: 0.3 },
            true,
        ),
    );

    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0003);
    binding.chains.insert(
        chain_id,
        IkChainSpec {
            bones: vec![thigh, shin],
            effector: foot,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );

    binding.targets.insert(
        chain_id,
        vec![
            IkTargetKey {
                at: FramePos::from_f64(12.0),
                x: -1.0,
                y: 0.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
            IkTargetKey {
                at: FramePos::from_f64(0.0),
                x: 1.0,
                y: 0.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
        ],
    );

    sc.characters.insert(owner, binding);
    let mut doc = base_doc();
    doc.scenes.insert(SceneId::from_u128(1), sc);
    let err = anim_project::validate_document(&doc).expect_err("reversed keys must fail");
    assert!(err.to_string().contains("strictly increasing"));
}

#[test]
fn bad_solver_params_fail() {
    let mut sc = scene("bad_solver");
    let owner = pivot(0x7000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "o".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    let thigh = pivot(0x7100);
    let shin = pivot(0x7200);
    let foot = pivot(0x7300);
    for (id, n, p) in [
        (owner, "o", None),
        (thigh, "thigh", Some(owner)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            anim_project::NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0008),
        root: thigh,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    binding.bones.insert(
        thigh,
        bone(
            None,
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    binding.bones.insert(
        shin,
        bone(
            Some(thigh),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.1, max: 0.0 },
            true,
        ),
    );
    binding.bones.insert(
        foot,
        bone(
            Some(shin),
            rest(0.0, 3.0, 0.0, 0.0),
            3.0,
            WireJointLimit::Revolute { min: -0.3, max: 0.3 },
            true,
        ),
    );

    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0004);
    binding.chains.insert(
        chain_id,
        IkChainSpec {
            bones: vec![thigh, shin],
            effector: foot,
            solver: WireSolverKind::Fabrik { tolerance: -1e-4 },
            blend: 1.0,
        },
    );

    sc.characters.insert(owner, binding);
    let mut doc = base_doc();
    doc.scenes.insert(SceneId::from_u128(1), sc);
    let err =
        anim_project::validate_document(&doc).expect_err("bad solver params must fail");
    assert!(err.to_string().contains("tolerance"));
}

#[test]
fn wrong_foot_contact_fails() {
    let mut sc = scene("wrong_foot");
    let owner = pivot(0x8000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "o".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    let thigh = pivot(0x8100);
    let shin = pivot(0x8200);
    let foot = pivot(0x8300);
    for (id, n, p) in [
        (owner, "o", None),
        (thigh, "thigh", Some(owner)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            anim_project::NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0009),
        root: thigh,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    binding.bones.insert(
        thigh,
        bone(
            None,
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            true,
        ),
    );
    binding.bones.insert(
        shin,
        bone(
            Some(thigh),
            rest(0.0, 5.0, 0.0, 0.0),
            5.0,
            WireJointLimit::Revolute { min: -0.1, max: 0.0 },
            true,
        ),
    );
    binding.bones.insert(
        foot,
        bone(
            Some(shin),
            rest(0.0, 3.0, 0.0, 0.0),
            3.0,
            WireJointLimit::Revolute { min: -0.3, max: 0.3 },
            true,
        ),
    );

    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0005);
    binding.chains.insert(
        chain_id,
        IkChainSpec {
            bones: vec![thigh, shin],
            effector: foot,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );

    // Add a contact but NO foot socket on the effector
    binding.contacts.insert(
        foot,
        vec![ContactSpan {
            start: FramePos::from_f64(0.0),
            end: FramePos::from_f64(24.0),
            normal_x: 0.0,
            normal_y: 1.0,
            plane_distance: 0.0,
            pin: None,
        }],
    );

    sc.characters.insert(owner, binding);
    let mut doc = base_doc();
    doc.scenes.insert(SceneId::from_u128(1), sc);
    let err = anim_project::validate_document(&doc)
        .expect_err("contact without foot socket must fail");
    assert!(err.to_string().contains("Foot socket"));
}

#[test]
fn pre_feature_document_roundtrips_byte_identical() {
    // A saved document WITHOUT the characters field must load and save to
    // identical canonical bytes (the field is default/skip_serializing_if).
    let mut doc = base_doc();
    let scene_id = SceneId::from_u128(0xBABE_0000_0000_0000_0000_0000_0000_0002);
    let mut sc = scene("pre_feature");
    let owner = pivot(0x9000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "o".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    doc.scenes.insert(scene_id, sc);

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let _r1 = save_atomic(&doc, &dest).unwrap();
    let bytes1 = std::fs::read(&dest).unwrap();

    let reopened = load_document(&dest).unwrap();
    let _r2 = save_atomic(&reopened, &dest).unwrap();
    let bytes2 = std::fs::read(&dest).unwrap();

    assert_eq!(bytes1, bytes2, "pre-feature document must round-trip byte-identically");
}

#[test]
fn valid_fixture_saves_and_loads() {
    // Build a complete two-link leg with rotated root, off-center art,
    // reachable target and timed lock. This is the "complete when" fixture.
    let mut doc = base_doc();
    let scene_id = SceneId::from_u128(0xBABE_0000_0000_0000_0000_0000_0000_0003);
    let mut sc = scene("fixture");
    let owner = pivot(0xF000);
    sc.nodes.insert(
        owner,
        anim_project::NodeData {
            name: "character".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );

    let root = pivot(0xF100);
    let thigh = pivot(0xF200);
    let shin = pivot(0xF300);
    let foot = pivot(0xF400);
    for (id, n, p) in [
        (root, "root", None),
        (thigh, "thigh", Some(root)),
        (shin, "shin", Some(thigh)),
        (foot, "foot", Some(shin)),
    ] {
        sc.nodes.insert(
            id,
            anim_project::NodeData {
                name: n.into(),
                parent: p,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }

    // Artwork child bound to the foot bone
    let art_foot = pivot(0xF401);
    sc.nodes.insert(
        art_foot,
        anim_project::NodeData {
            name: "foot_art".into(),
            parent: Some(foot),
            asset: None,
            properties: BTreeMap::new(),
        },
    );

    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0xBEEF_0000_0000_0000_0000_0000_0000_0010),
        root,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };

    // Rotated root (not at origin, has rotation)
    binding.bones.insert(
        root,
        bone(None, rest(10.0, 20.0, 0.2, 0.0), 0.0, WireJointLimit::Fixed, false),
    );
    binding.bones.insert(
        thigh,
        bone(
            Some(root),
            rest(0.0, 10.0, 0.0, 0.0),
            10.0,
            WireJointLimit::Revolute { min: -0.5, max: 1.5 },
            true,
        ),
    );
    binding.bones.insert(
        shin,
        bone(
            Some(thigh),
            rest(0.0, 10.0, 0.0, 0.0),
            10.0,
            WireJointLimit::Revolute { min: -0.1, max: 0.0 },
            true,
        ),
    );
    binding.bones.insert(
        foot,
        bone(
            Some(shin),
            rest(0.0, 3.0, 0.0, 0.0),
            3.0,
            WireJointLimit::Revolute { min: -0.3, max: 0.3 },
            true,
        ),
    );

    let chain_id = Uuid::from_u128(0xDEAD_BEEF_0000_0000_0000_0000_0000_0006);
    binding.chains.insert(
        chain_id,
        IkChainSpec {
            bones: vec![thigh, shin],
            effector: foot,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );

    // Reachable target (within 10+10=20 units from root)
    binding.targets.insert(
        chain_id,
        vec![
            IkTargetKey {
                at: FramePos::from_f64(0.0),
                x: 15.0,
                y: 5.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
            IkTargetKey {
                at: FramePos::from_f64(24.0),
                x: 5.0,
                y: 15.0,
                orientation: 0.0,
                weight: 1.0,
                node: None,
            },
        ],
    );

    // Timed lock (contact span)
    binding.contacts.insert(
        foot,
        vec![ContactSpan {
            start: FramePos::from_f64(6.0),
            end: FramePos::from_f64(18.0),
            normal_x: 0.0,
            normal_y: 1.0,
            plane_distance: 0.0,
            pin: Some(ContactPin { x: 0.0, y: -1.5 }),
        }],
    );

    // Foot socket on the effector
    binding.sockets.insert(
        Uuid::from_u128(0xFEED_FACE_0000_0000_0000_0000_0000_0002),
        SocketSpec {
            bone: foot,
            local: socket_local(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            kind: WireSocketKind::Foot { is_left: true },
        },
    );

    // Art binding
    binding.bindings.insert(art_foot, ArtBinding { bone: foot });

    sc.characters.insert(owner, binding);
    doc.scenes.insert(scene_id, sc);

    // Save and reopen
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("project.anim.json");
    let _r1 = save_atomic(&doc, &dest).unwrap();
    let bytes1 = std::fs::read(&dest).unwrap();

    let reopened = load_document(&dest).unwrap();
    let _r2 = save_atomic(&reopened, &dest).unwrap();
    let bytes2 = std::fs::read(&dest).unwrap();

    assert_eq!(bytes1, bytes2, "fixture document must round-trip byte-identically");
    anim_project::validate_document(&reopened).expect("reopened fixture must validate");
}

fn skin_fixture() -> (ProjectDocument, SceneId, NodeId, NodeId, NodeId, NodeId, NodeId) {
    let owner = pivot(0x5100);
    let root = pivot(0x5110);
    let a = pivot(0x5120);
    let b = pivot(0x5130);
    let art = pivot(0x5140);
    let mut scene = scene("skin");
    for (id, name, parent) in [
        (owner, "owner", None),
        (root, "root", Some(owner)),
        (a, "a", Some(root)),
        (b, "b", Some(a)),
        (art, "art", Some(b)),
    ] {
        scene.nodes.insert(
            id,
            anim_project::NodeData {
                name: name.into(),
                parent,
                asset: None,
                properties: BTreeMap::new(),
            },
        );
    }
    let mut binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: Uuid::from_u128(0x5100),
        root,
        bones: BTreeMap::new(),
        sockets: BTreeMap::new(),
        bindings: BTreeMap::from([(art, ArtBinding { bone: b })]),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    };
    binding.bones.insert(
        root,
        bone(None, rest(0.0, 0.0, 0.0, 0.0), 0.0, WireJointLimit::Fixed, false),
    );
    binding.bones.insert(
        a,
        bone(Some(root), rest(1.0, 0.0, 0.0, 0.0), 1.0, WireJointLimit::Free, true),
    );
    binding.bones.insert(
        b,
        bone(Some(a), rest(0.0, 1.0, 0.0, 0.0), 1.0, WireJointLimit::Free, true),
    );
    let identity = WireMatrix3 { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };
    let skin = SkinBindingV1 {
        version: SKIN_BINDING_VERSION,
        rest_owner: identity,
        rest_art: identity,
        bones: vec![
            SkinBone {
                bone: a,
                inverse_bind: WireMatrix3 {
                    m: [[1.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                },
            },
            SkinBone {
                bone: b,
                inverse_bind: WireMatrix3 {
                    m: [[1.0, 0.0, -1.0], [0.0, 1.0, -1.0], [0.0, 0.0, 1.0]],
                },
            },
        ],
        vertices: vec![
            SkinVertex {
                bind: [0.0, 0.0],
                uv: [0.0, 0.0],
                influences: vec![
                    SkinInfluence { bone: a, weight: 0.25 },
                    SkinInfluence { bone: b, weight: 0.75 },
                ],
            },
            SkinVertex {
                bind: [1.0, 0.0],
                uv: [1.0, 0.0],
                influences: vec![
                    SkinInfluence { bone: a, weight: 0.25 },
                    SkinInfluence { bone: b, weight: 0.75 },
                ],
            },
            SkinVertex {
                bind: [0.0, 1.0],
                uv: [0.0, 1.0],
                influences: vec![
                    SkinInfluence { bone: a, weight: 0.25 },
                    SkinInfluence { bone: b, weight: 0.75 },
                ],
            },
        ],
        triangles: vec![[0, 1, 2]],
    };
    binding.skins.insert(art, skin);
    scene.characters.insert(owner, binding);
    let mut document = base_doc();
    let scene_id = SceneId::from_u128(0x5100);
    document.scenes.insert(scene_id, scene);
    (document, scene_id, owner, root, a, b, art)
}

#[test]
fn weighted_skin_round_trips_and_rejects_invalid_data() {
    let (document, scene_id, owner, _root, _a, _b, art) = skin_fixture();
    anim_project::validate_document(&document).expect("valid skin");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("skin.anim.json");
    save_atomic(&document, &path).unwrap();
    let reopened = load_document(&path).unwrap();
    assert_eq!(reopened, document);
    assert!(reopened.scenes[&scene_id].characters[&owner].skins.contains_key(&art));

    let cases: Vec<(&str, fn(&mut SkinBindingV1))> = vec![
        ("version", |skin: &mut SkinBindingV1| skin.version += 1),
        ("weight", |skin: &mut SkinBindingV1| skin.vertices[0].influences[0].weight = 0.2),
        ("uv", |skin: &mut SkinBindingV1| skin.vertices[0].uv[0] = 1.1),
        ("index", |skin: &mut SkinBindingV1| skin.triangles[0][0] = 99),
        ("area", |skin: &mut SkinBindingV1| skin.vertices[2].bind = skin.vertices[1].bind),
        ("singular", |skin: &mut SkinBindingV1| skin.bones[0].inverse_bind.m[0][0] = 0.0),
        ("duplicate influence", |skin: &mut SkinBindingV1| {
            skin.vertices[0].influences[1].bone = skin.vertices[0].influences[0].bone
        }),
        ("nondeform", |skin: &mut SkinBindingV1| skin.bones[0].bone = pivot(0x5110)),
    ];
    for (label, mutate) in cases {
        let mut invalid = document.clone();
        let skin = invalid
            .scenes
            .get_mut(&scene_id)
            .unwrap()
            .characters
            .get_mut(&owner)
            .unwrap()
            .skins
            .get_mut(&art)
            .unwrap();
        mutate(skin);
        let error = anim_project::validate_document(&invalid).expect_err(label);
        assert!(error.to_string().contains("skin"), "{label}: {error}");
    }
}

#[test]
fn invalid_pelvis_correction_limit_is_rejected() {
    let (mut document, scene_id, owner, _root, _a, _b, _art) = skin_fixture();
    document
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .characters
        .get_mut(&owner)
        .unwrap()
        .pelvis_correction_limit_world = -0.1;
    let error = anim_project::validate_document(&document).unwrap_err();
    assert!(error.to_string().contains("pelvis correction limit"), "{error}");
}

#[test]
fn skin_rejects_unknown_bone_and_duplicate_art_owner() {
    let (mut document, scene_id, owner, _root, _a, _b, art) = skin_fixture();
    document
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .characters
        .get_mut(&owner)
        .unwrap()
        .skins
        .get_mut(&art)
        .unwrap()
        .vertices[0]
        .influences[0]
        .bone = pivot(0x9999);
    document
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .characters
        .get_mut(&owner)
        .unwrap()
        .skins
        .get_mut(&art)
        .unwrap()
        .vertices[0]
        .influences
        .swap(0, 1);
    let error = anim_project::validate_document(&document).unwrap_err();
    assert!(error.to_string().contains("unknown bone"), "{error}");

    let (document, scene_id, owner, _root, _a, _b, art) = skin_fixture();
    let other = pivot(0x5200);
    let mut scene = document.scenes[&scene_id].clone();
    scene.nodes.insert(
        other,
        anim_project::NodeData {
            name: "other".into(),
            parent: None,
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    let mut binding = scene.characters[&owner].clone();
    binding.rig_id = Uuid::from_u128(0x5200);
    binding.root = pivot(0x5201);
    scene.nodes.insert(
        binding.root,
        anim_project::NodeData {
            name: "other_root".into(),
            parent: Some(other),
            asset: None,
            properties: BTreeMap::new(),
        },
    );
    binding.bones.clear();
    binding.bones.insert(
        binding.root,
        bone(None, rest(0.0, 0.0, 0.0, 0.0), 0.0, WireJointLimit::Fixed, false),
    );
    binding.bindings.insert(art, ArtBinding { bone: binding.root });
    binding.skins.clear();
    scene.characters.insert(other, binding);
    let mut invalid = document;
    invalid.scenes.insert(scene_id, scene);
    assert!(anim_project::validate_document(&invalid)
        .unwrap_err()
        .to_string()
        .contains("art node"));
}
