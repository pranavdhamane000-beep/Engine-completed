//! Saved character rig bindings (`CharacterBinding`, spec §27 through the
//! production blueprint task 03).
//!
//! A binding answers one question per scene node: which pivot node owns a
//! bone, where its artwork hangs, how the leg/arm chains reach, and where the
//! feet are pinned over time. Everything here is PROJECT data — plain types
//! with a validator — so the editor, the headless driver and `anim_character`
//! can all name it without a dependency edge between them.
//!
//! v1 wire rules, enforced at LOAD (never per iteration):
//!   * the rig is an actual tree of SCENE parent links: every bone's declared
//!     parent equals the pivot node's real `NodeData::parent`;
//!   * exactly one root, connected, acyclic;
//!   * every link length is finite and positive (a zero segment on an active
//!     chain divides by zero in the two-bone law of cosines);
//!   * `TwoBone` chains carry exactly two links; any chain keeps its ordered
//!     links adjacent and its effector adjacent to the last link;
//!   * a locked effector (one with ground contact spans) is the effector of at
//!     most one chain — two chains pinning the same head would fight;
//!   * ground contacts belong to FOOT bones in v1;
//!   * solver parameters are finite and in range here, not discovered mid-solve;
//!   * rests carry no scale: v1 IK is authored with unit bone scale, so the
//!     rest linear part is a pure rotation and invertible by construction.
//!     Artwork children keep ordinary scale in their own property tracks.
//!
//! Targets are WORLD positions keyed by frame. Effector-local anchors (heel /
//! toe offsets) are kept separate as contact pins, never mixed into targets.

use crate::{ProjectError, ProjectResult};
use anim_core::{FramePos, MechanicInstanceId, NodeId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Layout version of a saved character binding.
pub const CHARACTER_SCHEMA_VERSION: u32 = 1;

fn bad(owner: NodeId, field: &str, detail: impl AsRef<str>) -> ProjectError {
    ProjectError::Validation(format!("character {owner} {field}: {}", detail.as_ref()))
}

fn is_zero_pelvis_limit(value: &f64) -> bool {
    *value == 0.0
}

/// Rest transform of a bone: translation, rotation and depth, NO scale.
///
/// Scale is absent on purpose: unit bone scale for v1 IK (see module header).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoneRest {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub depth: f64,
}

/// Joint limit wire mirror of `anim_character::limits::JointLimit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WireJointLimit {
    Free,
    Fixed,
    Revolute { min: f64, max: f64 },
    Ball { cone_half_angle: f64 },
}

impl WireJointLimit {
    fn validate(&self, owner: NodeId, bone: NodeId) -> ProjectResult<()> {
        match self {
            WireJointLimit::Free | WireJointLimit::Fixed => Ok(()),
            WireJointLimit::Revolute { min, max } => {
                if !min.is_finite() || !max.is_finite() {
                    return Err(bad(
                        owner,
                        "limit",
                        format!("bone {bone}: non-finite revolute limit"),
                    ));
                }
                if min >= max {
                    return Err(bad(
                        owner,
                        "limit",
                        format!("bone {bone}: revolute min {min} must be < max {max}"),
                    ));
                }
                Ok(())
            }
            WireJointLimit::Ball { cone_half_angle } => {
                let angle = *cone_half_angle;
                if !angle.is_finite() {
                    return Err(bad(
                        owner,
                        "limit",
                        format!("bone {bone}: non-finite ball cone angle"),
                    ));
                }
                if !(0.0..std::f64::consts::PI).contains(&angle) {
                    return Err(bad(
                        owner,
                        "limit",
                        format!(
                            "bone {bone}: ball cone_half_angle {angle} must be in (0, PI)"
                        ),
                    ));
                }
                Ok(())
            }
        }
    }
}

/// One rig bone: a scene pivot node whose parent/rest/length/limit/deform are
/// persisted. The map KEY is the pivot node — the same UUID the runtime
/// `BoneId` carries, never a positional index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterBone {
    pub parent: Option<NodeId>,
    pub rest: BoneRest,
    /// Segment length in world units. Must be finite and positive.
    pub length: f64,
    pub limit: WireJointLimit,
    pub deform: bool,
}

/// Socket local transform (full TRS, including scale — a socket may rescale
/// the attachment artwork; a bone rest may not).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocketLocal {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub depth: f64,
}

/// Wire mirror of `anim_character::socket::FaceSocketKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireFaceSocketKind {
    Head,
    Jaw,
    LeftEye,
    RightEye,
    LeftEyebrow,
    RightEyebrow,
    Mouth,
    Chin,
    Nose,
}

/// Wire mirror of `anim_character::socket::SocketKind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WireSocketKind {
    Hand { is_left: bool },
    Foot { is_left: bool },
    Face { kind: WireFaceSocketKind },
    Weapon { slot: u8 },
    Custom(u16),
}

/// An attachment point on a bone. The map KEY is the socket UUID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocketSpec {
    pub bone: NodeId,
    pub local: SocketLocal,
    pub kind: WireSocketKind,
}

/// One artwork child bound to a rig bone. The map KEY is the art node; the
/// art node keeps its own transform tracks untouched (validation deliberately
/// does not read the art node's scale — ordinary art scale is allowed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtBinding {
    pub bone: NodeId,
}

/// Wire mirror of `anim_character::ik::two_bone::PoleSource`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WirePoleSource {
    Fixed { x: f64, y: f64 },
    Bone(NodeId),
    AuthoredSign(i8),
}

/// Wire mirror of `anim_character::types::SolverKind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WireSolverKind {
    TwoBone { pole: WirePoleSource },
    Fabrik { tolerance: f64 },
    Ccd { gain: f64 },
    JacobianDls { lambda: f64 },
}

/// An ordered IK chain: links proximal→distal plus the end effector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IkChainSpec {
    pub bones: Vec<NodeId>,
    pub effector: NodeId,
    pub solver: WireSolverKind,
    pub blend: f64,
}

/// A world-space target keyed by exact frame position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IkTargetKey {
    pub at: FramePos,
    pub x: f64,
    pub y: f64,
    pub orientation: f64,
    pub weight: f64,
    /// Optional scene node the target is expressed relative to (must exist).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
}

/// Effector-local anchor pin for a contact span (heel/toe offset), in the
/// effector's own space. Kept out of world targets by design.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactPin {
    pub x: f64,
    pub y: f64,
}

/// A half-open contact interval `[start, end)` on an effector: the plane the
/// foot rests on and an optional effector-local pin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactSpan {
    pub start: FramePos,
    pub end: FramePos,
    pub normal_x: f64,
    pub normal_y: f64,
    pub plane_distance: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<ContactPin>,
}

/// Optional mechanic owning this rig, with the action phase it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MechanicOwner {
    pub instance: MechanicInstanceId,
    pub phase: String,
}

/// A complete character rig bound to one owner node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterBinding {
    pub version: u32,
    /// Rig definition identity (UUID; the runtime `RigDefinitionId`).
    pub rig_id: Uuid,
    /// The owner node this binding is filed under in the scene map.
    pub root: NodeId,
    /// Pivot node → bone.
    pub bones: BTreeMap<NodeId, CharacterBone>,
    /// Socket UUID → socket.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sockets: BTreeMap<Uuid, SocketSpec>,
    /// Art node → bound bone.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<NodeId, ArtBinding>,
    /// Rig-local close-up target and deform/cull parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::schema::face_data::CharacterFaceBindingV1>,
    /// Art node → optional weighted mesh. Missing entries remain rigid.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skins: BTreeMap<NodeId, crate::schema::skin::SkinBindingV1>,
    /// Chain UUID → ordered chain.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chains: BTreeMap<Uuid, IkChainSpec>,
    /// Chain UUID → frame-keyed world targets.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub targets: BTreeMap<Uuid, Vec<IkTargetKey>>,
    /// Effector node → contact spans.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contacts: BTreeMap<NodeId, Vec<ContactSpan>>,
    /// Maximum world-space pelvis correction used to keep planted soles fixed.
    #[serde(default, skip_serializing_if = "is_zero_pelvis_limit")]
    pub pelvis_correction_limit_world: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanic: Option<MechanicOwner>,
}

impl CharacterBinding {
    /// Validate against the scene's ACTUAL nodes and parents. Load-time only.
    pub fn validate(&self, owner: NodeId, scene: &crate::SceneData) -> ProjectResult<()> {
        if self.version != CHARACTER_SCHEMA_VERSION {
            return Err(bad(
                owner,
                "version",
                format!("unsupported character schema version {}", self.version),
            ));
        }
        if self.rig_id.is_nil() {
            return Err(bad(owner, "rig_id", "nil rig id"));
        }
        if !scene.nodes.contains_key(&owner) {
            return Err(bad(owner, "root", "owner node missing from scene"));
        }
        if !scene.nodes.contains_key(&self.root) {
            return Err(bad(
                owner,
                "root",
                format!("root node {} missing from scene", self.root),
            ));
        }
        if self.bones.is_empty() {
            return Err(bad(owner, "bones", "a rig must have at least one bone"));
        }
        // A spring endpoint and a rig pivot are two owners of the same node.
        let spring_endpoints: std::collections::BTreeSet<NodeId> =
            scene.springs.values().flat_map(|edge| [edge.a, edge.b]).collect();

        // Roots, actual parent relationships, finite geometry.
        let mut roots = Vec::new();
        for (node, bone) in &self.bones {
            if spring_endpoints.contains(node) {
                return Err(bad(
                    owner,
                    "bones",
                    format!("pivot node {node} is also a spring endpoint"),
                ));
            }
            let scene_parent = scene
                .nodes
                .get(node)
                .ok_or_else(|| {
                    bad(owner, "bones", format!("pivot node {node} missing from scene"))
                })?
                .parent;
            // The rig root bone's scene parent is the character owner (not part of
            // the rig). For all other bones, binding parent must equal scene parent.
            if *node != self.root {
                if bone.parent != scene_parent {
                    return Err(bad(
                        owner,
                        "bones",
                        format!(
                            "bone {node}: declared parent {:?} disagrees with scene parent {scene_parent:?}",
                            bone.parent
                        ),
                    ));
                }
            } else if bone.parent.is_some() {
                return Err(bad(
                    owner,
                    "bones",
                    format!("rig root {node} must have parent = None in the binding"),
                ));
            }
            if let Some(parent) = bone.parent {
                if !self.bones.contains_key(&parent) {
                    return Err(bad(
                        owner,
                        "bones",
                        format!("bone {node}: parent {parent} is not part of this rig"),
                    ));
                }
            } else {
                roots.push(*node);
            }
            let r = &bone.rest;
            if !r.x.is_finite()
                || !r.y.is_finite()
                || !r.rotation.is_finite()
                || !r.depth.is_finite()
            {
                return Err(bad(owner, "rest", format!("bone {node}: non-finite rest")));
            }
            // Unit scale => the 2x2 linear part is a pure rotation, so this is
            // a guard rather than a real degree of freedom.
            let det = r.rotation.cos().hypot(r.rotation.sin());
            if (det - 1.0).abs() > 1e-9 {
                return Err(bad(
                    owner,
                    "rest",
                    format!("bone {node}: rest must be invertible (unit scale)"),
                ));
            }
            let is_fixed_pivot = !bone.deform
                && matches!(bone.limit, WireJointLimit::Fixed | WireJointLimit::Free);
            if !bone.length.is_finite() || (bone.length <= 0.0 && !is_fixed_pivot) {
                return Err(bad(
                    owner,
                    "length",
                    format!("bone {node}: articulated length must be finite and positive (zero allowed only for fixed pivots), got {}", bone.length),
                ));
            }
            bone.limit.validate(owner, *node)?;
        }
        if roots.len() != 1 {
            return Err(bad(
                owner,
                "bones",
                format!("expected exactly one root bone, found {}", roots.len()),
            ));
        }
        if roots[0] != self.root {
            return Err(bad(
                owner,
                "root",
                format!(
                    "declared root {} is not the parentless bone {}",
                    self.root, roots[0]
                ),
            ));
        }

        // Connectivity/acyclicity: walk children from the single root.
        let mut children: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for (node, bone) in &self.bones {
            if let Some(parent) = bone.parent {
                children.entry(parent).or_default().push(*node);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut stack = vec![self.root];
        while let Some(node) = stack.pop() {
            if !seen.insert(node) {
                return Err(bad(owner, "bones", format!("cycle through bone {node}")));
            }
            if let Some(kids) = children.get(&node) {
                stack.extend(kids.iter().copied());
            }
        }
        if seen.len() != self.bones.len() {
            return Err(bad(owner, "bones", "the rig must be one connected tree"));
        }

        // Sockets.
        for (id, socket) in &self.sockets {
            if id.is_nil() {
                return Err(bad(owner, "sockets", "nil socket id"));
            }
            if !self.bones.contains_key(&socket.bone) {
                return Err(bad(
                    owner,
                    "sockets",
                    format!("socket {id}: bone {} is not part of this rig", socket.bone),
                ));
            }
            let l = &socket.local;
            if !l.x.is_finite()
                || !l.y.is_finite()
                || !l.rotation.is_finite()
                || !l.scale_x.is_finite()
                || !l.scale_y.is_finite()
                || !l.depth.is_finite()
            {
                return Err(bad(
                    owner,
                    "sockets",
                    format!("socket {id}: non-finite local transform"),
                ));
            }
        }

        // Art bindings: existence only — the art node's own scale is allowed.
        for (art, binding) in &self.bindings {
            if !scene.nodes.contains_key(art) {
                return Err(bad(
                    owner,
                    "bindings",
                    format!("art node {art} missing from scene"),
                ));
            }
            if !self.bones.contains_key(&binding.bone) {
                return Err(bad(
                    owner,
                    "bindings",
                    format!(
                        "art node {art}: bone {} is not part of this rig",
                        binding.bone
                    ),
                ));
            }
        }

        if let Some(face) = &self.face {
            face.validate().map_err(|error| bad(owner, "face", error))?;
            for node in
                face.target_node.iter().chain(face.parts.iter().map(|part| &part.node))
            {
                if !self.bindings.contains_key(node) {
                    return Err(bad(
                        owner,
                        "face",
                        format!("face node {node} is not bound artwork on this rig"),
                    ));
                }
            }
        }

        for (art, skin) in &self.skins {
            skin.validate(owner, *art, self, scene)?;
        }

        // Chains: solver parameters, adjacency, locked-effector uniqueness.
        let mut locked_effectors: BTreeMap<NodeId, usize> = BTreeMap::new();
        for (id, chain) in &self.chains {
            if id.is_nil() {
                return Err(bad(owner, "chains", "nil chain id"));
            }
            if !chain.blend.is_finite() || !(0.0..=1.0).contains(&chain.blend) {
                return Err(bad(
                    owner,
                    "chains",
                    format!(
                        "chain {id}: blend {} must be finite and within [0, 1]",
                        chain.blend
                    ),
                ));
            }
            validate_solver(owner, *id, &chain.solver, &self.bones)?;
            if chain.bones.is_empty() {
                return Err(bad(owner, "chains", format!("chain {id}: no links")));
            }
            for link in &chain.bones {
                let bone = self.bones.get(link).ok_or_else(|| {
                    bad(
                        owner,
                        "chains",
                        format!("chain {id}: link {link} is not a rig bone"),
                    )
                })?;
                let _ = bone;
            }
            for pair in chain.bones.windows(2) {
                let child = &self.bones[&pair[1]];
                if child.parent != Some(pair[0]) {
                    return Err(bad(
                        owner,
                        "chains",
                        format!(
                            "chain {id}: links {} and {} are not adjacent",
                            pair[0], pair[1]
                        ),
                    ));
                }
            }
            let effector = self.bones.get(&chain.effector).ok_or_else(|| {
                bad(
                    owner,
                    "chains",
                    format!("chain {id}: effector {} is not a rig bone", chain.effector),
                )
            })?;
            let last = *chain.bones.last().expect("nonempty checked");
            let adjacent = chain.effector == last || effector.parent == Some(last);
            if !adjacent {
                return Err(bad(
                    owner,
                    "chains",
                    format!(
                        "chain {id}: effector {} is not adjacent to the last link {last}",
                        chain.effector
                    ),
                ));
            }
            if matches!(chain.solver, WireSolverKind::TwoBone { .. })
                && chain.bones.len() != 2
            {
                return Err(bad(
                    owner,
                    "chains",
                    format!(
                        "chain {id}: two-bone IK needs exactly two links, got {}",
                        chain.bones.len()
                    ),
                ));
            }
            if self.contacts.contains_key(&chain.effector) {
                *locked_effectors.entry(chain.effector).or_insert(0) += 1;
            }
        }
        for (effector, count) in &locked_effectors {
            if *count > 1 {
                return Err(bad(
                    owner,
                    "chains",
                    format!("locked effector {effector} belongs to {count} chains; a pinned head must belong to exactly one"),
                ));
            }
        }

        // Targets: existing chain, strictly increasing frames, finite values.
        for (chain_id, keys) in &self.targets {
            if !self.chains.contains_key(chain_id) {
                return Err(bad(
                    owner,
                    "targets",
                    format!("target key references unknown chain {chain_id}"),
                ));
            }
            if keys.is_empty() {
                return Err(bad(
                    owner,
                    "targets",
                    format!("chain {chain_id}: empty target list"),
                ));
            }
            if keys.windows(2).any(|pair| pair[0].at >= pair[1].at) {
                return Err(bad(
                    owner,
                    "targets",
                    format!("chain {chain_id}: target keys must be strictly increasing"),
                ));
            }
            for key in keys {
                if !key.x.is_finite() || !key.y.is_finite() || !key.orientation.is_finite()
                {
                    return Err(bad(
                        owner,
                        "targets",
                        format!("chain {chain_id}: non-finite target"),
                    ));
                }
                if !key.weight.is_finite() || !(0.0..=1.0).contains(&key.weight) {
                    return Err(bad(
                        owner,
                        "targets",
                        format!(
                            "chain {chain_id}: target weight {} must be within [0, 1]",
                            key.weight
                        ),
                    ));
                }
                if let Some(node) = key.node {
                    if !scene.nodes.contains_key(&node) {
                        return Err(bad(
                            owner,
                            "targets",
                            format!(
                                "chain {chain_id}: target node {node} missing from scene"
                            ),
                        ));
                    }
                }
            }
        }

        // Contacts: foot-only effectors, ordered non-overlapping spans.
        for (effector, spans) in &self.contacts {
            if !self.bones.contains_key(effector) {
                return Err(bad(
                    owner,
                    "contacts",
                    format!("contact effector {effector} is not a rig bone"),
                ));
            }
            let is_foot = self.sockets.values().any(|socket| {
                socket.bone == *effector
                    && matches!(socket.kind, WireSocketKind::Foot { .. })
            });
            if !is_foot {
                return Err(bad(
                    owner,
                    "contacts",
                    format!("contact effector {effector} carries no Foot socket (v1 contacts are feet only)"),
                ));
            }
            if spans.is_empty() {
                return Err(bad(
                    owner,
                    "contacts",
                    format!("effector {effector}: empty span list"),
                ));
            }
            let mut ordered: Vec<&ContactSpan> = spans.iter().collect();
            ordered.sort_by_key(|span| span.start);
            for window in ordered.windows(2) {
                if window[1].start < window[0].end {
                    return Err(bad(
                        owner,
                        "contacts",
                        format!("effector {effector}: overlapping contact spans"),
                    ));
                }
            }
            for span in spans {
                if span.start >= span.end {
                    return Err(bad(
                        owner,
                        "contacts",
                        format!(
                            "effector {effector}: contact span must satisfy start < end"
                        ),
                    ));
                }
                let norm = span.normal_x.hypot(span.normal_y);
                if !span.normal_x.is_finite()
                    || !span.normal_y.is_finite()
                    || !span.plane_distance.is_finite()
                    || (norm - 1.0).abs() > 1e-6
                {
                    return Err(bad(
                        owner,
                        "contacts",
                        format!("effector {effector}: contact plane needs a unit normal and finite distance"),
                    ));
                }
                if let Some(pin) = &span.pin {
                    if !pin.x.is_finite() || !pin.y.is_finite() {
                        return Err(bad(
                            owner,
                            "contacts",
                            format!("effector {effector}: non-finite pin"),
                        ));
                    }
                }
            }
        }

        if !self.pelvis_correction_limit_world.is_finite()
            || self.pelvis_correction_limit_world < 0.0
        {
            return Err(bad(
                owner,
                "pelvis_correction_limit_world",
                "pelvis correction limit must be finite and non-negative",
            ));
        }

        if let Some(mechanic) = &self.mechanic {
            if mechanic.phase.is_empty() {
                return Err(bad(owner, "mechanic", "empty phase"));
            }
            if !scene.mechanic_instances.contains_key(&mechanic.instance) {
                return Err(bad(
                    owner,
                    "mechanic",
                    format!("instance {} missing from scene", mechanic.instance),
                ));
            }
        }

        Ok(())
    }
}

fn validate_solver(
    owner: NodeId,
    id: Uuid,
    solver: &WireSolverKind,
    bones: &BTreeMap<NodeId, CharacterBone>,
) -> ProjectResult<()> {
    let field = format!("chains[{id}] solver");
    match solver {
        WireSolverKind::TwoBone { pole } => match pole {
            WirePoleSource::Fixed { x, y } => {
                if !x.is_finite() || !y.is_finite() {
                    return Err(bad(owner, &field, "fixed pole vector must be finite"));
                }
            }
            WirePoleSource::Bone(node) => {
                if !bones.contains_key(node) {
                    return Err(bad(
                        owner,
                        &field,
                        format!("pole bone {node} is not a rig bone"),
                    ));
                }
            }
            WirePoleSource::AuthoredSign(sign) => {
                if !(*sign == -1 || *sign == 1) {
                    return Err(bad(owner, &field, "authored sign must be -1 or 1"));
                }
            }
        },
        WireSolverKind::Fabrik { tolerance } => {
            if !tolerance.is_finite() || *tolerance <= 0.0 {
                return Err(bad(
                    owner,
                    &field,
                    "fabrik tolerance must be finite and positive",
                ));
            }
        }
        WireSolverKind::Ccd { gain } => {
            if !gain.is_finite() || *gain <= 0.0 {
                return Err(bad(owner, &field, "ccd gain must be finite and positive"));
            }
        }
        WireSolverKind::JacobianDls { lambda } => {
            if !lambda.is_finite() || *lambda < 0.0 {
                return Err(bad(
                    owner,
                    &field,
                    "jacobian lambda must be finite and non-negative",
                ));
            }
        }
    }
    Ok(())
}
