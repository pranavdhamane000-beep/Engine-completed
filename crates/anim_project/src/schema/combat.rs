//! Saved combat choreography (`CombatData`, spec §27 through the
//! production blueprint task 10).
//!
//! This is the project-side wire format for combat sequences. It mirrors
//! the domain types in `anim_combat::types` but uses project-owned
//! wire enums/structs so the project crate has zero dependency on
//! `anim_combat`. The domain adapter (in `anim_combat`) converts once
//! on load using the same UUID bytes.

use crate::{ProjectError, ProjectResult};
use anim_core::{EventDefinitionId, FramePos, NodeId, Rational};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Layout version of a saved combat data section.
pub const COMBAT_SCHEMA_VERSION: u32 = 1;

fn bad(field: &str, detail: impl AsRef<str>) -> ProjectError {
    ProjectError::Validation(format!("combat {field}: {}", detail.as_ref()))
}

fn finite(values: impl IntoIterator<Item = f64>) -> bool {
    values.into_iter().all(f64::is_finite)
}

fn participant_bindings<'a>(
    scene: &'a crate::SceneData,
    participant: &WireParticipant,
) -> ProjectResult<BTreeMap<Uuid, &'a crate::schema::character::CharacterBinding>> {
    let default = scene.characters.get(&participant.entity).ok_or_else(|| {
        bad("participants", format!("character {} missing", participant.entity))
    })?;
    let mut bindings = BTreeMap::from([(default.rig_id, default)]);
    if let Some(variants) = scene.character_variants.get(&participant.entity) {
        for (rig_id, binding) in variants {
            bindings.insert(*rig_id, binding);
        }
    }
    Ok(bindings)
}

/// Wire mirror of `anim_combat::types::Weapon`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireWeapon {
    pub id: Uuid,
    pub entity: NodeId,
    /// Participant that owns this weapon and its hand sockets.
    pub owner: Uuid,
    pub anchors: Vec<WireWeaponAnchor>,
    pub collision: Vec<WireCapsule2>,
    pub trail: WireTrailSpec,
    /// Local visual tip, independent of the collision geometry.
    pub tip: [f64; 2],
}

/// Wire mirror of `anim_combat::types::WeaponAnchor`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireWeaponAnchor {
    pub socket: Uuid,
    pub offset: WireLocalTransform,
}

/// Wire mirror of `anim_combat::types::Capsule2`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireCapsule2 {
    pub point1: [f64; 2],
    pub point2: [f64; 2],
    pub radius: f64,
}

impl WireCapsule2 {
    fn is_valid(&self) -> bool {
        finite(self.point1)
            && finite(self.point2)
            && self.radius.is_finite()
            && self.radius > 0.0
    }
}

/// Wire mirror of `anim_combat::types::TrailSpec`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireTrailSpec {
    pub enabled: bool,
    pub width: f64,
    pub fade: f64,
    pub max_points: usize,
    /// Clear the existing samples when changing between attached and free.
    #[serde(default = "default_clear_on_detach", skip_serializing_if = "is_true")]
    pub clear_on_detach: bool,
    /// Optional maximum gap in scene units before starting a new strip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_distance: Option<f64>,
}

fn default_clear_on_detach() -> bool {
    true
}
fn is_true(value: &bool) -> bool {
    *value
}

/// Wire mirror of `anim_character::pose::LocalTransform` (no scale).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireLocalTransform {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub depth: f64,
}

impl WireLocalTransform {
    fn is_finite(&self) -> bool {
        finite([self.x, self.y, self.rotation, self.depth])
    }
}

/// Wire mirror of `anim_combat::types::GripDefinition`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireGripDefinition {
    pub id: Uuid,
    pub weapon: Uuid,
    pub anchor: Uuid,
    pub hand: Uuid,
    pub offset: WireLocalTransform,
    pub hand_pose: Option<Uuid>,
    pub second_hand: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_anchor: Option<Uuid>,
    pub blend: Rational,
}

/// Wire mirror of `anim_combat::types::AttachState`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum WireAttachState {
    Attached { grip: Uuid },
    Blending { grip: Uuid, progress: Rational },
    Detached { trajectory: Option<Uuid> },
}

/// Wire mirror of `anim_combat::types::WeaponAction`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum WireWeaponAction {
    Idle,
    Draw { duration: Rational },
    Sheathe { duration: Rational },
    Ready,
    Swing { arc: Uuid },
    Thrust { arc: Uuid },
    Block,
    Clash { contact: Uuid },
    Throw { trajectory: Uuid },
    Drop,
    Catch { attach_at: FramePos },
}

/// Wire mirror of `anim_combat::types::WeaponTrack`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireWeaponTrack {
    pub weapon: Uuid,
    pub state: WireAttachState,
    pub action: WireWeaponAction,
    pub override_pose: Option<WireLocalTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_start: Option<FramePos>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_trajectory: Option<Uuid>,
}

/// Scene-space prop trajectory sampled on the project timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireTrajectoryKey {
    pub at: FramePos,
    pub pose: WireLocalTransform,
    pub scale: [f64; 2],
}

/// One authored angle sample for a swing/thrust arc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireArcKey {
    pub at: FramePos,
    pub angle: f64,
}

/// Wire mirror of `anim_combat::types::ActionRecord`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireActionRecord {
    pub id: Uuid,
    pub participant: Uuid,
    pub weapon: Uuid,
    pub start: FramePos,
    pub duration: Rational,
    pub kind: WireWeaponAction,
}

/// Wire mirror of `anim_combat::types::Participant`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireParticipant {
    pub id: Uuid,
    pub entity: NodeId,
    pub rig: Uuid,
    pub root_override: Option<WireRootTransform>,
}

pub const COMBAT_RIG_BINDING_VERSION: u32 = 1;

/// Maps logical combat sockets/bones to one concrete character rig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatRigBindingV1 {
    pub version: u32,
    pub rig_id: Uuid,
    /// Grip hand socket id -> socket id on this rig.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hand_sockets: BTreeMap<Uuid, Uuid>,
    /// Contact/reaction bone id -> pivot node id on this rig.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bones: BTreeMap<Uuid, NodeId>,
}

impl CombatRigBindingV1 {
    fn validate(
        &self,
        rig: &crate::schema::character::CharacterBinding,
    ) -> ProjectResult<()> {
        if self.version != COMBAT_RIG_BINDING_VERSION {
            return Err(bad(
                "rig_bindings",
                format!("unsupported combat rig binding version {}", self.version),
            ));
        }
        if self.rig_id != rig.rig_id {
            return Err(bad("rig_bindings", "rig id does not match character binding"));
        }
        let mut sockets = std::collections::BTreeSet::new();
        for (logical, actual) in &self.hand_sockets {
            if logical.is_nil()
                || actual.is_nil()
                || !sockets.insert(*actual)
                || !rig.sockets.contains_key(actual)
            {
                return Err(bad(
                    "rig_bindings",
                    "invalid or ambiguous hand socket mapping",
                ));
            }
        }
        let mut bones = std::collections::BTreeSet::new();
        for (logical, actual) in &self.bones {
            if logical.is_nil()
                || actual.0.is_nil()
                || !bones.insert(*actual)
                || !rig.bones.contains_key(actual)
            {
                return Err(bad("rig_bindings", "invalid or ambiguous bone mapping"));
            }
        }
        Ok(())
    }
}

/// Wire mirror of `anim_character::motion::RootTransform`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRootTransform {
    pub position: [f64; 2],
    pub rotation: f64,
    pub depth: f64,
}

/// Wire mirror of `anim_combat::types::ContactMarker`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireContactMarker {
    pub id: Uuid,
    pub at: FramePos,
    pub attacker: WireAttackerPoint,
    pub target: WireTargetPoint,
    pub duration: Rational,
    pub reaction: Option<WireReactionEvent>,
    pub effect_cue: Option<Uuid>,
    pub audio_cue: Option<Uuid>,
}

/// Wire mirror of `anim_combat::types::AttackerPoint`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireAttackerPoint {
    pub weapon: Uuid,
    pub bone: Uuid,
    pub position: [f64; 2],
}

/// Wire mirror of `anim_combat::types::TargetPoint`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireTargetPoint {
    pub participant: Uuid,
    pub bone: Uuid,
    pub position: [f64; 2],
}

/// Wire mirror of `anim_combat::types::TimingLink`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireTimingLink {
    pub source: Uuid,
    pub target: Uuid,
    pub offset: Rational,
}

/// Wire mirror of `anim_combat::types::ReactionEvent`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireReactionEvent {
    pub target: Uuid,
    pub kind: WireReactionKind,
    pub intensity: f64,
    pub frame: FramePos,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<WireReactionMotion>,
    /// Hold time comes from the contact. This is additional decay time in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Rational>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum WireReactionMotion {
    BoneAngles { offsets: BTreeMap<Uuid, f64> },
    Dodge { direction: [f64; 2], distance: f64 },
    Knockback { impulse: [f64; 2], duration: Rational },
}

/// Wire mirror of `anim_combat::types::ReactionKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum WireReactionKind {
    Hit,
    Block,
    Dodge,
    Knockback,
}

/// Wire mirror of `anim_combat::types::RootCorrectionProposal`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRootCorrectionProposal {
    pub contact: Uuid,
    pub delta: [f64; 2],
    pub window: Rational,
    #[serde(default, skip_serializing_if = "is_false")]
    pub accepted: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Wire mirror of `anim_combat::types::CombatSequence`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireCombatSequence {
    pub id: Uuid,
    pub participants: Vec<Uuid>,
    pub actions: BTreeMap<Uuid, WireActionRecord>,
    pub contacts: BTreeMap<Uuid, WireContactMarker>,
    pub timing_links: Vec<WireTimingLink>,
    pub auto_resolve: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction_limits: Option<WireCorrectionLimits>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireCorrectionLimits {
    pub max_distance: f64,
    pub max_passes: u8,
}

/// Complete combat data section owned by the scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatData {
    pub version: u32,
    /// Participant identity and its associated character in this scene.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub participants: BTreeMap<Uuid, WireParticipant>,
    pub weapons: BTreeMap<Uuid, WireWeapon>,
    pub grips: BTreeMap<Uuid, WireGripDefinition>,
    pub sequences: BTreeMap<Uuid, WireCombatSequence>,
    pub weapon_tracks: BTreeMap<Uuid, WireWeaponTrack>,
    pub correction_proposals: BTreeMap<Uuid, WireRootCorrectionProposal>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trajectories: BTreeMap<Uuid, Vec<WireTrajectoryKey>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub arcs: BTreeMap<Uuid, Vec<WireArcKey>>,
    /// Body capsule endpoints are in the corresponding bone's local space.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub body_capsules: BTreeMap<NodeId, Vec<WireCapsule2>>,
    /// Participant id -> rig id -> logical combat socket/bone mapping.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rig_bindings: BTreeMap<Uuid, BTreeMap<Uuid, CombatRigBindingV1>>,
}

impl CombatData {
    pub fn new() -> Self {
        Self {
            version: COMBAT_SCHEMA_VERSION,
            participants: BTreeMap::new(),
            weapons: BTreeMap::new(),
            grips: BTreeMap::new(),
            sequences: BTreeMap::new(),
            weapon_tracks: BTreeMap::new(),
            correction_proposals: BTreeMap::new(),
            trajectories: BTreeMap::new(),
            arcs: BTreeMap::new(),
            body_capsules: BTreeMap::new(),
            rig_bindings: BTreeMap::new(),
        }
    }

    pub fn validate(&self, scene: &crate::SceneData) -> ProjectResult<()> {
        if self.version != COMBAT_SCHEMA_VERSION {
            return Err(bad(
                "version",
                format!("unsupported combat schema version {}", self.version),
            ));
        }

        let mut owners = std::collections::BTreeSet::new();
        for (id, participant) in &self.participants {
            if id.is_nil() || *id != participant.id {
                return Err(bad("participants", format!("participant {id}: invalid id")));
            }
            let binding = scene.characters.get(&participant.entity).ok_or_else(|| {
                bad(
                    "participants",
                    format!("participant {id}: character {} missing", participant.entity),
                )
            })?;
            if binding.rig_id != participant.rig {
                return Err(bad(
                    "participants",
                    format!("participant {id}: rig does not match character"),
                ));
            }
            if !owners.insert(participant.entity) {
                return Err(bad(
                    "participants",
                    format!("character {} has multiple participants", participant.entity),
                ));
            }
            if let Some(root) = &participant.root_override {
                if ![root.position[0], root.position[1], root.rotation, root.depth]
                    .iter()
                    .all(|v| v.is_finite())
                {
                    return Err(bad(
                        "participants",
                        format!("participant {id}: non-finite root override"),
                    ));
                }
            }
        }

        self.validate_rig_bindings(scene)?;

        // All weapon entities must exist in the scene
        let mut entities = std::collections::BTreeSet::new();
        for (wid, weapon) in &self.weapons {
            if wid.is_nil() || *wid != weapon.id || !entities.insert(weapon.entity) {
                return Err(bad(
                    "weapons",
                    format!("weapon {wid}: invalid ID or duplicate entity"),
                ));
            }
            if !scene.nodes.contains_key(&weapon.entity) {
                return Err(bad(
                    "weapons",
                    format!(
                        "weapon {wid}: entity node {} missing from scene",
                        weapon.entity
                    ),
                ));
            }
            if scene.characters.contains_key(&weapon.entity)
                || scene
                    .characters
                    .values()
                    .chain(
                        scene
                            .character_variants
                            .values()
                            .flat_map(|variants| variants.values()),
                    )
                    .any(|binding| {
                        binding.root == weapon.entity
                            || binding.bones.contains_key(&weapon.entity)
                            || binding.bindings.contains_key(&weapon.entity)
                    })
                || scene
                    .springs
                    .values()
                    .any(|s| s.a == weapon.entity || s.b == weapon.entity)
            {
                return Err(bad(
                    "weapons",
                    format!("weapon {wid}: entity has another transform owner"),
                ));
            }
            if !self.participants.contains_key(&weapon.owner) {
                return Err(bad(
                    "weapons",
                    format!("weapon {wid}: owner {} not defined", weapon.owner),
                ));
            }
            let mut anchors = std::collections::BTreeSet::new();
            for anchor in &weapon.anchors {
                if anchor.socket.is_nil()
                    || !anchors.insert(anchor.socket)
                    || !anchor.offset.is_finite()
                {
                    return Err(bad(
                        "weapons",
                        format!("weapon {wid}: invalid anchor socket"),
                    ));
                }
            }
            for capsule in &weapon.collision {
                if !capsule.is_valid() {
                    return Err(bad("weapons", format!("weapon {wid}: invalid capsule")));
                }
            }
            if !finite(weapon.tip)
                || !finite([weapon.trail.width, weapon.trail.fade])
                || weapon.trail.width <= 0.0
                || weapon.trail.fade <= 0.0
                || !(2..=4096).contains(&weapon.trail.max_points)
                || weapon
                    .trail
                    .break_distance
                    .is_some_and(|gap| !gap.is_finite() || gap <= 0.0)
            {
                return Err(bad("weapons", format!("weapon {wid}: invalid tip or trail")));
            }
        }
        for (bone, capsules) in &self.body_capsules {
            if !scene
                .characters
                .values()
                .chain(
                    scene
                        .character_variants
                        .values()
                        .flat_map(|variants| variants.values()),
                )
                .any(|binding| binding.bones.contains_key(bone))
                || !capsules.iter().all(WireCapsule2::is_valid)
            {
                return Err(bad(
                    "body_capsules",
                    format!("invalid bone or capsule on {bone}"),
                ));
            }
        }
        for (id, keys) in &self.trajectories {
            if id.is_nil()
                || keys.is_empty()
                || keys.windows(2).any(|w| w[0].at >= w[1].at)
                || keys.iter().any(|k| {
                    !k.pose.is_finite()
                        || !finite(k.scale)
                        || k.scale.iter().any(|s| *s <= 0.0)
                })
            {
                return Err(bad("trajectories", format!("invalid trajectory {id}")));
            }
        }
        for (id, keys) in &self.arcs {
            if id.is_nil()
                || keys.is_empty()
                || keys.windows(2).any(|w| w[0].at >= w[1].at)
                || keys.iter().any(|key| !key.angle.is_finite())
            {
                return Err(bad("arcs", format!("invalid arc {id}")));
            }
        }

        // All grip definitions must reference existing weapons and sockets
        for (gid, grip) in &self.grips {
            if gid.is_nil() || *gid != grip.id || !grip.offset.is_finite() {
                return Err(bad("grips", "nil grip id"));
            }
            if !self.weapons.contains_key(&grip.weapon) {
                return Err(bad(
                    "grips",
                    format!("grip {gid}: weapon {} not defined", grip.weapon),
                ));
            }
            if grip.anchor.is_nil() || grip.hand.is_nil() {
                return Err(bad("grips", format!("grip {gid}: nil anchor or hand socket")));
            }
            if let Some(sh) = grip.second_hand {
                if sh.is_nil() || sh == grip.hand || grip.second_anchor.is_none() {
                    return Err(bad(
                        "grips",
                        format!("grip {gid}: nil second_hand socket"),
                    ));
                }
            }
            let weapon = &self.weapons[&grip.weapon];
            if !weapon.anchors.iter().any(|a| a.socket == grip.anchor)
                || grip
                    .second_anchor
                    .is_some_and(|id| !weapon.anchors.iter().any(|a| a.socket == id))
                || grip.second_anchor.is_some() != grip.second_hand.is_some()
            {
                return Err(bad("grips", format!("grip {gid}: missing prop anchor")));
            }
            let owner = &self.participants[&weapon.owner];
            for (rig_id, binding) in participant_bindings(scene, owner)? {
                let hand = self.hand_socket_for_rig(owner.id, rig_id, grip.hand)?;
                let second = grip
                    .second_hand
                    .map(|socket| self.hand_socket_for_rig(owner.id, rig_id, socket))
                    .transpose()?;
                if !binding.sockets.contains_key(&hand)
                    || second.is_some_and(|socket| !binding.sockets.contains_key(&socket))
                    || grip.hand_pose.is_some_and(|pose| pose.is_nil())
                {
                    return Err(bad(
                        "grips",
                        format!("grip {gid}: unresolved hand socket or pose"),
                    ));
                }
            }
            if grip.blend < Rational::zero() || grip.blend > Rational::new(1, 1).unwrap() {
                return Err(bad("grips", format!("grip {gid}: blend out of range [0, 1]")));
            }
        }

        // All sequences must be internally consistent
        let mut contacts = std::collections::BTreeSet::new();
        let mut actions = std::collections::BTreeSet::new();
        for (sid, seq) in &self.sequences {
            if sid.is_nil() || *sid != seq.id {
                return Err(bad("sequences", "nil sequence id"));
            }
            let mut members = std::collections::BTreeSet::new();
            for pid in &seq.participants {
                if !self.participants.contains_key(pid) || !members.insert(pid) {
                    return Err(bad(
                        "sequences",
                        format!("sequence {sid}: missing or duplicate participant {pid}"),
                    ));
                }
            }
            if seq.auto_resolve
                && !seq.correction_limits.is_some_and(|c| {
                    c.max_distance.is_finite()
                        && c.max_distance > 0.0
                        && (1..=16).contains(&c.max_passes)
                })
            {
                return Err(bad(
                    "sequences",
                    format!("sequence {sid}: invalid automatic correction limits"),
                ));
            }
            for (aid, action) in &seq.actions {
                if aid.is_nil() || *aid != action.id || !actions.insert(aid) {
                    return Err(bad("sequences", format!("sequence {sid}: nil action id")));
                }
                if !seq.participants.contains(&action.participant) {
                    return Err(bad(
                        "sequences",
                        format!(
                            "sequence {sid}: action {aid} references unknown participant {}",
                            action.participant
                        ),
                    ));
                }
                if !self.weapons.contains_key(&action.weapon) {
                    return Err(bad(
                        "sequences",
                        format!(
                            "sequence {sid}: action {aid} references unknown weapon {}",
                            action.weapon
                        ),
                    ));
                }
                if action.duration < Rational::zero() {
                    return Err(bad(
                        "sequences",
                        format!("sequence {sid}: action {aid}: negative duration"),
                    ));
                }
                self.validate_action(&action.kind, Some(seq))?;
            }
            for (cid, contact) in &seq.contacts {
                if cid.is_nil() || *cid != contact.id || !contacts.insert(cid) {
                    return Err(bad(
                        "sequences",
                        format!("sequence {sid}: nil contact id"),
                    ));
                }
                if !self.weapons.contains_key(&contact.attacker.weapon) {
                    return Err(bad(
                        "sequences",
                        format!(
                            "sequence {sid}: contact {cid}: attacker weapon {} not defined",
                            contact.attacker.weapon
                        ),
                    ));
                }
                if !seq.participants.contains(&contact.target.participant) {
                    return Err(bad(
                        "sequences",
                        format!(
                            "sequence {sid}: contact {cid}: target participant {} not in sequence",
                            contact.target.participant
                        ),
                    ));
                }
                if contact.duration < Rational::zero() {
                    return Err(bad(
                        "sequences",
                        format!("sequence {sid}: contact {cid}: negative duration"),
                    ));
                }
                let target = &self.participants[&contact.target.participant];
                self.validate_participant_bone(
                    scene,
                    target,
                    NodeId(contact.target.bone),
                    "target bone",
                )?;
                if !finite(contact.attacker.position) || !finite(contact.target.position) {
                    return Err(bad("sequences", format!("contact {cid}: invalid point")));
                }
                let attacker = &self.weapons[&contact.attacker.weapon];
                let attacker_owner = &self.participants[&attacker.owner];
                self.validate_participant_bone(
                    scene,
                    attacker_owner,
                    NodeId(contact.attacker.bone),
                    "attacker bone",
                )?;
                if contact
                    .effect_cue
                    .is_some_and(|cue| !scene.events.contains_key(&EventDefinitionId(cue)))
                    || contact.audio_cue.is_some_and(|cue| {
                        !scene.events.contains_key(&EventDefinitionId(cue))
                    })
                {
                    return Err(bad("sequences", format!("contact {cid}: unresolved cue")));
                }
                if let Some(reaction) = &contact.reaction {
                    if !reaction.intensity.is_finite()
                        || reaction.intensity < 0.0
                        || reaction.intensity > 1.0
                    {
                        return Err(bad(
                            "sequences",
                            format!(
                                "sequence {sid}: contact {cid}: reaction intensity out of range [0, 1]"
                            ),
                        ));
                    }
                    self.validate_participant_bone(
                        scene,
                        target,
                        NodeId(reaction.target),
                        "reaction target bone",
                    )?;
                    if let Some(WireReactionMotion::BoneAngles { offsets }) =
                        &reaction.motion
                    {
                        for bone in offsets.keys() {
                            self.validate_participant_bone(
                                scene,
                                target,
                                NodeId(*bone),
                                "reaction motion bone",
                            )?;
                        }
                    }
                    let motion_valid = match (&reaction.kind, &reaction.motion) {
                        (
                            WireReactionKind::Hit | WireReactionKind::Block,
                            Some(WireReactionMotion::BoneAngles { offsets }),
                        ) => {
                            !offsets.is_empty()
                                && offsets.values().all(|value| value.is_finite())
                        }
                        (
                            WireReactionKind::Dodge,
                            Some(WireReactionMotion::Dodge { direction, distance }),
                        ) => {
                            finite(*direction)
                                && *direction != [0.0; 2]
                                && distance.is_finite()
                                && *distance >= 0.0
                        }
                        (
                            WireReactionKind::Knockback,
                            Some(WireReactionMotion::Knockback { impulse, duration }),
                        ) => finite(*impulse) && *duration > Rational::zero(),
                        _ => false,
                    };
                    if !motion_valid
                        || reaction.recovery.is_some_and(|t| t < Rational::zero())
                    {
                        return Err(bad(
                            "sequences",
                            format!("contact {cid}: invalid reaction inputs"),
                        ));
                    }
                }
            }
            for link in &seq.timing_links {
                if link.source.is_nil() || link.target.is_nil() {
                    return Err(bad(
                        "sequences",
                        format!("sequence {sid}: nil timing link endpoint"),
                    ));
                }
                if !seq.actions.contains_key(&link.source)
                    || !seq.actions.contains_key(&link.target)
                {
                    return Err(bad(
                        "sequences",
                        format!("sequence {sid}: timing link references unknown action"),
                    ));
                }
                if link.offset < Rational::zero() {
                    return Err(bad(
                        "sequences",
                        format!("sequence {sid}: negative timing link offset"),
                    ));
                }
            }
            // Check for cycles and contradictory effective starts, then reject
            // overlapping or state-invalid actions on the same weapon.
            if has_cycle(&seq.timing_links) {
                return Err(bad(
                    "sequences",
                    format!("sequence {sid}: timing links contain a cycle"),
                ));
            }
            self.validate_action_schedule(*sid, seq)?;
        }

        // All weapon tracks must reference existing weapons
        for (wid, track) in &self.weapon_tracks {
            if wid.is_nil() || *wid != track.weapon {
                return Err(bad("weapon_tracks", "nil weapon track id"));
            }
            if !self.weapons.contains_key(wid) {
                return Err(bad(
                    "weapon_tracks",
                    format!("weapon track {wid}: weapon not defined"),
                ));
            }
            let valid_grip = |id| self.grips.get(id).is_some_and(|g| g.weapon == *wid);
            let valid = match &track.state {
                WireAttachState::Attached { grip } => valid_grip(grip),
                WireAttachState::Blending { grip, progress } => {
                    valid_grip(grip)
                        && *progress >= Rational::zero()
                        && *progress <= Rational::new(1, 1).unwrap()
                        && track.blend_start.is_some()
                }
                WireAttachState::Detached { trajectory } => {
                    trajectory.is_none_or(|id| self.trajectories.contains_key(&id))
                }
            };
            if !valid
                || track
                    .blend_trajectory
                    .is_some_and(|id| !self.trajectories.contains_key(&id))
                || track.override_pose.is_some_and(|pose| !pose.is_finite())
            {
                return Err(bad(
                    "weapon_tracks",
                    format!("weapon {wid}: invalid attachment or pose"),
                ));
            }
            self.validate_action(&track.action, None)?;
        }

        // All correction proposals must reference existing contacts
        let mut accepted_contacts = std::collections::BTreeSet::new();
        for (pid, proposal) in &self.correction_proposals {
            if pid.is_nil() {
                return Err(bad("correction_proposals", "nil proposal id"));
            }
            let mut found = false;
            for seq in self.sequences.values() {
                if seq.contacts.contains_key(&proposal.contact) {
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(bad(
                    "correction_proposals",
                    format!(
                        "proposal {pid}: contact {} not found in any sequence",
                        proposal.contact
                    ),
                ));
            }
            if !proposal.delta[0].is_finite() || !proposal.delta[1].is_finite() {
                return Err(bad(
                    "correction_proposals",
                    format!("proposal {pid}: non-finite delta"),
                ));
            }
            if proposal.window < Rational::zero() {
                return Err(bad(
                    "correction_proposals",
                    format!("proposal {pid}: negative window"),
                ));
            }
            if proposal.accepted && !accepted_contacts.insert(proposal.contact) {
                return Err(bad(
                    "accepted_corrections",
                    format!("multiple accepted proposals for contact {}", proposal.contact),
                ));
            }
        }
        Ok(())
    }

    fn validate_rig_bindings(&self, scene: &crate::SceneData) -> ProjectResult<()> {
        for (participant_id, mappings) in &self.rig_bindings {
            let participant = self.participants.get(participant_id).ok_or_else(|| {
                bad("rig_bindings", format!("unknown participant {participant_id}"))
            })?;
            let bindings = participant_bindings(scene, participant)?;
            if bindings.len() == 1 {
                return Err(bad(
                    "rig_bindings",
                    format!("participant {participant_id} has no rig variants"),
                ));
            }
            if mappings.len() != bindings.len() {
                return Err(bad(
                    "rig_bindings",
                    format!("participant {participant_id} must map every rig"),
                ));
            }
            for (rig_id, mapping) in mappings {
                let binding = bindings
                    .get(rig_id)
                    .ok_or_else(|| bad("rig_bindings", format!("unknown rig {rig_id}")))?;
                mapping.validate(binding)?;
            }
        }
        for participant in self.participants.values() {
            let bindings = participant_bindings(scene, participant)?;
            if bindings.len() == 1 {
                continue;
            }
            let mappings = self.rig_bindings.get(&participant.id).ok_or_else(|| {
                bad(
                    "rig_bindings",
                    format!("participant {} must map every rig", participant.id),
                )
            })?;
            for grip in self.grips.values().filter(|grip| {
                self.weapons
                    .get(&grip.weapon)
                    .is_some_and(|weapon| weapon.owner == participant.id)
            }) {
                for rig_id in bindings.keys() {
                    let mapping = &mappings[rig_id];
                    if !mapping.hand_sockets.contains_key(&grip.hand)
                        || grip
                            .second_hand
                            .is_some_and(|hand| !mapping.hand_sockets.contains_key(&hand))
                    {
                        return Err(bad(
                            "rig_bindings",
                            format!(
                                "participant {} rig {rig_id} is missing a grip hand socket",
                                participant.id
                            ),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn hand_socket_for_rig(
        &self,
        participant: Uuid,
        rig: Uuid,
        logical: Uuid,
    ) -> ProjectResult<Uuid> {
        match self.rig_bindings.get(&participant) {
            None => Ok(logical),
            Some(mappings) => mappings
                .get(&rig)
                .and_then(|mapping| mapping.hand_sockets.get(&logical))
                .copied()
                .ok_or_else(|| {
                    bad(
                        "rig_bindings",
                        format!(
                            "participant {participant} rig {rig} has no hand {logical}"
                        ),
                    )
                }),
        }
    }

    pub fn bone_for_rig(
        &self,
        participant: Uuid,
        rig: Uuid,
        logical: NodeId,
    ) -> ProjectResult<NodeId> {
        match self.rig_bindings.get(&participant) {
            None => Ok(logical),
            Some(mappings) => mappings
                .get(&rig)
                .and_then(|mapping| mapping.bones.get(&logical.0))
                .copied()
                .ok_or_else(|| {
                    bad(
                        "rig_bindings",
                        format!(
                            "participant {participant} rig {rig} has no bone {logical}"
                        ),
                    )
                }),
        }
    }

    fn validate_participant_bone(
        &self,
        scene: &crate::SceneData,
        participant: &WireParticipant,
        logical: NodeId,
        context: &str,
    ) -> ProjectResult<()> {
        let explicit_mapping = self.rig_bindings.contains_key(&participant.id);
        for (rig_id, binding) in participant_bindings(scene, participant)? {
            let bone = self.bone_for_rig(participant.id, rig_id, logical)?;
            if !binding.bones.contains_key(&bone) {
                let detail = format!("{context} {logical} is not owned by rig {rig_id}");
                return Err(if explicit_mapping {
                    bad("rig_bindings", detail)
                } else {
                    bad("participant_bones", detail)
                });
            }
        }
        Ok(())
    }

    fn validate_action(
        &self,
        action: &WireWeaponAction,
        sequence: Option<&WireCombatSequence>,
    ) -> ProjectResult<()> {
        match action {
            WireWeaponAction::Draw { duration }
            | WireWeaponAction::Sheathe { duration } => {
                if *duration <= Rational::zero() {
                    return Err(bad("actions", "draw/sheathe duration must be positive"));
                }
            }
            WireWeaponAction::Swing { arc } | WireWeaponAction::Thrust { arc } => {
                if !self.arcs.contains_key(arc) {
                    return Err(bad("actions", format!("unknown action arc {arc}")));
                }
            }
            WireWeaponAction::Clash { contact } => {
                let exists = sequence.is_some_and(|seq| seq.contacts.contains_key(contact))
                    || self
                        .sequences
                        .values()
                        .any(|seq| seq.contacts.contains_key(contact));
                if !exists {
                    return Err(bad("actions", format!("unknown clash contact {contact}")));
                }
            }
            WireWeaponAction::Throw { trajectory }
                if !self.trajectories.contains_key(trajectory) =>
            {
                return Err(bad(
                    "actions",
                    format!("unknown throw trajectory {trajectory}"),
                ));
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_action_schedule(
        &self,
        sequence_id: Uuid,
        sequence: &WireCombatSequence,
    ) -> ProjectResult<()> {
        let starts = effective_action_starts(sequence_id, sequence)?;
        let mut grouped: BTreeMap<(Uuid, Uuid), Vec<(&WireActionRecord, &Rational)>> =
            BTreeMap::new();
        for (id, action) in &sequence.actions {
            grouped
                .entry((action.participant, action.weapon))
                .or_default()
                .push((action, &starts[id]));
        }
        for actions in grouped.values_mut() {
            actions.sort_by(|(left, left_start), (right, right_start)| {
                left_start.cmp(right_start).then_with(|| left.id.cmp(&right.id))
            });
            for pair in actions.windows(2) {
                let (previous, previous_start) = pair[0];
                let (next, next_start) = pair[1];
                let previous_end = previous_start
                    .checked_add(previous.duration)
                    .map_err(|_| bad("sequences", "action duration overflow"))?;
                if *next_start < previous_end {
                    return Err(bad(
                        "sequences",
                        format!(
                            "sequence {sequence_id}: actions {} and {} overlap on the same weapon",
                            previous.id, next.id
                        ),
                    ));
                }
                if !valid_transition(&previous.kind, &next.kind) {
                    return Err(bad(
                        "sequences",
                        format!(
                            "sequence {sequence_id}: invalid action transition {} -> {}",
                            previous.id, next.id
                        ),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn frame_units(position: FramePos) -> ProjectResult<Rational> {
    let whole = Rational::new(position.frame() as i128, 1)
        .map_err(|_| bad("sequences", "frame index overflow"))?;
    whole
        .checked_add(*position.subframe())
        .map_err(|_| bad("sequences", "frame position overflow"))
}

fn effective_action_starts(
    sequence_id: Uuid,
    sequence: &WireCombatSequence,
) -> ProjectResult<BTreeMap<Uuid, Rational>> {
    let mut effective = BTreeMap::new();
    for (id, action) in &sequence.actions {
        effective.insert(*id, frame_units(action.start)?);
    }
    let mut adjacency: BTreeMap<Uuid, Vec<WireTimingLink>> = BTreeMap::new();
    let mut indegree: BTreeMap<Uuid, usize> = BTreeMap::new();
    for link in &sequence.timing_links {
        adjacency.entry(link.source).or_default().push(link.clone());
        indegree.entry(link.source).or_insert(0);
        *indegree.entry(link.target).or_insert(0) += 1;
    }
    let mut ready: std::collections::BTreeSet<Uuid> =
        indegree.iter().filter(|(_, degree)| **degree == 0).map(|(id, _)| *id).collect();
    let mut incoming = BTreeMap::<Uuid, Rational>::new();
    while let Some(source) = ready.pop_first() {
        for link in adjacency.get(&source).into_iter().flatten() {
            let target = link.target;
            let candidate = effective[&source]
                .checked_add(link.offset)
                .map_err(|_| bad("sequences", "timing offset overflow"))?;
            if let Some(existing) = incoming.get(&target) {
                if existing != &candidate {
                    return Err(bad(
                        "sequences",
                        format!(
                            "sequence {sequence_id}: contradictory effective start for action {target}"
                        ),
                    ));
                }
            } else {
                incoming.insert(target, candidate);
                effective.insert(target, candidate);
            }
            let degree = indegree
                .get_mut(&target)
                .ok_or_else(|| bad("sequences", "missing timing indegree"))?;
            *degree -= 1;
            if *degree == 0 {
                ready.insert(target);
            }
        }
    }
    Ok(effective)
}

fn valid_transition(from: &WireWeaponAction, to: &WireWeaponAction) -> bool {
    matches!(
        (from, to),
        (WireWeaponAction::Idle, WireWeaponAction::Idle)
            | (WireWeaponAction::Idle, WireWeaponAction::Draw { .. })
            | (WireWeaponAction::Idle, WireWeaponAction::Ready)
            | (WireWeaponAction::Idle, WireWeaponAction::Drop)
            | (WireWeaponAction::Draw { .. }, WireWeaponAction::Draw { .. })
            | (WireWeaponAction::Draw { .. }, WireWeaponAction::Ready)
            | (WireWeaponAction::Draw { .. }, WireWeaponAction::Sheathe { .. })
            | (WireWeaponAction::Draw { .. }, WireWeaponAction::Drop)
            | (WireWeaponAction::Ready, WireWeaponAction::Ready)
            | (WireWeaponAction::Ready, WireWeaponAction::Swing { .. })
            | (WireWeaponAction::Ready, WireWeaponAction::Thrust { .. })
            | (WireWeaponAction::Ready, WireWeaponAction::Block)
            | (WireWeaponAction::Ready, WireWeaponAction::Sheathe { .. })
            | (WireWeaponAction::Ready, WireWeaponAction::Drop)
            | (WireWeaponAction::Swing { .. }, WireWeaponAction::Swing { .. })
            | (WireWeaponAction::Swing { .. }, WireWeaponAction::Ready)
            | (WireWeaponAction::Swing { .. }, WireWeaponAction::Block)
            | (WireWeaponAction::Swing { .. }, WireWeaponAction::Sheathe { .. })
            | (WireWeaponAction::Swing { .. }, WireWeaponAction::Drop)
            | (WireWeaponAction::Thrust { .. }, WireWeaponAction::Thrust { .. })
            | (WireWeaponAction::Thrust { .. }, WireWeaponAction::Ready)
            | (WireWeaponAction::Thrust { .. }, WireWeaponAction::Block)
            | (WireWeaponAction::Thrust { .. }, WireWeaponAction::Sheathe { .. })
            | (WireWeaponAction::Thrust { .. }, WireWeaponAction::Drop)
            | (WireWeaponAction::Block, WireWeaponAction::Block)
            | (WireWeaponAction::Block, WireWeaponAction::Ready)
            | (WireWeaponAction::Block, WireWeaponAction::Sheathe { .. })
            | (WireWeaponAction::Block, WireWeaponAction::Drop)
            | (WireWeaponAction::Clash { .. }, WireWeaponAction::Clash { .. })
            | (WireWeaponAction::Clash { .. }, WireWeaponAction::Ready)
            | (WireWeaponAction::Clash { .. }, WireWeaponAction::Sheathe { .. })
            | (WireWeaponAction::Clash { .. }, WireWeaponAction::Drop)
            | (WireWeaponAction::Throw { .. }, WireWeaponAction::Drop)
            | (WireWeaponAction::Drop, WireWeaponAction::Drop)
            | (WireWeaponAction::Drop, WireWeaponAction::Idle)
            | (WireWeaponAction::Drop, WireWeaponAction::Catch { .. })
            | (WireWeaponAction::Catch { .. }, WireWeaponAction::Catch { .. })
            | (WireWeaponAction::Catch { .. }, WireWeaponAction::Idle)
            | (WireWeaponAction::Sheathe { .. }, WireWeaponAction::Sheathe { .. })
            | (WireWeaponAction::Sheathe { .. }, WireWeaponAction::Idle)
            | (WireWeaponAction::Sheathe { .. }, WireWeaponAction::Drop)
    )
}

fn has_cycle(links: &[WireTimingLink]) -> bool {
    use std::collections::VecDeque;
    let mut adj: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
    let mut indegree: BTreeMap<Uuid, usize> = BTreeMap::new();
    for link in links {
        adj.entry(link.source).or_default().push(link.target);
        indegree.entry(link.source).or_insert(0);
        *indegree.entry(link.target).or_insert(0) += 1;
    }
    let mut queue: VecDeque<Uuid> =
        indegree.iter().filter(|(_, &d)| d == 0).map(|(&k, _)| k).collect();
    let mut visited = 0;
    while let Some(u) = queue.pop_front() {
        visited += 1;
        if let Some(vs) = adj.get(&u) {
            for v in vs {
                if let Some(d) = indegree.get_mut(v) {
                    *d -= 1;
                    if *d == 0 {
                        queue.push_back(*v);
                    }
                }
            }
        }
    }
    visited != indegree.len()
}

impl Default for CombatData {
    fn default() -> Self {
        Self::new()
    }
}

impl CombatData {
    /// Returns true if all collections are empty (for `skip_serializing_if`).
    pub fn is_empty(&self) -> bool {
        self.version == COMBAT_SCHEMA_VERSION
            && self.participants.is_empty()
            && self.weapons.is_empty()
            && self.grips.is_empty()
            && self.sequences.is_empty()
            && self.weapon_tracks.is_empty()
            && self.correction_proposals.is_empty()
            && self.trajectories.is_empty()
            && self.arcs.is_empty()
            && self.body_capsules.is_empty()
            && self.rig_bindings.is_empty()
    }
}

impl Default for WireTrailSpec {
    fn default() -> Self {
        Self {
            enabled: true,
            width: 0.05,
            fade: 0.3,
            max_points: 16,
            clear_on_detach: true,
            break_distance: None,
        }
    }
}

#[cfg(test)]
mod participant_tests {
    use super::*;

    #[test]
    fn participant_only_data_is_preserved_in_scene_serialization() {
        let mut scene = crate::SceneData::default();
        let id = Uuid::from_u128(1);
        let participant = WireParticipant {
            id,
            entity: NodeId(Uuid::from_u128(2)),
            rig: Uuid::from_u128(3),
            root_override: None,
        };
        scene.combat.participants.insert(id, participant.clone());
        let json = serde_json::to_string(&scene).unwrap();
        let restored: crate::SceneData = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.combat.participants.get(&id), Some(&participant));
        assert!(restored.combat.validate(&restored).is_err());
    }
}
