//! Core types for anim_combat (spec §27 Data structures).
//!
//! All ID types are newtype wrappers around uuid::Uuid with Ord + Default
//! so they can be used as keys in BTreeMap/BTreeSet collections.
//!
//! NOTE: Types containing glam::DVec2 cannot derive Eq (f64 != Eq due to NaN).

pub use anim_character::{BoneId, RigDefinitionId, SocketId};
pub use anim_core::{EventDefinitionId, FramePos, NodeId, Rational};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use uuid::Uuid;

macro_rules! typed_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn from_u128(v: u128) -> Self {
                Self(Uuid::from_u128(v))
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::from_u128(0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

typed_id!(/// Weapon identifier.
WeaponId);
typed_id!(/// Grip identifier.
GripId);
typed_id!(/// Contact marker identifier.
ContactMarkerId);
typed_id!(/// Action identifier.
ActionId);
typed_id!(/// Trajectory identifier for thrown weapons.
TrajectoryId);
typed_id!(/// Arc identifier for swing/thrust arcs.
ArcId);
typed_id!(/// Participant identifier.
ParticipantId);
typed_id!(/// Combat sequence identifier.
CombatSequenceId);
typed_id!(/// Pose identifier for authored hand poses.
PoseId);

/// 2D axis-aligned capsule for weapon collision volumes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Capsule2 {
    pub point1: glam::DVec2,
    pub point2: glam::DVec2,
    pub radius: f64,
}

impl Capsule2 {
    pub fn new(point1: glam::DVec2, point2: glam::DVec2, radius: f64) -> Self {
        Self { point1, point2, radius }
    }

    pub fn length(&self) -> f64 {
        (self.point2 - self.point1).length()
    }
}

/// Weapon anchor on a hand socket.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeaponAnchor {
    pub socket: SocketId,
    pub offset: anim_character::pose::LocalTransform,
}

impl WeaponAnchor {
    pub fn new(socket: SocketId, offset: anim_character::pose::LocalTransform) -> Self {
        Self { socket, offset }
    }
}

/// Trail specification for weapon trails.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrailSpec {
    pub enabled: bool,
    pub width: f64,
    pub fade: f64,
    pub max_points: usize,
    pub clear_on_detach: bool,
    pub break_distance: Option<f64>,
}

impl Default for TrailSpec {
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

/// A single sampled trail point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrailPoint {
    pub position: glam::DVec2,
    pub width: f64,
    pub opacity: f64,
    pub time: FramePos,
}

impl TrailPoint {
    pub fn new(position: glam::DVec2, width: f64, opacity: f64, time: FramePos) -> Self {
        Self { position, width, opacity, time }
    }
}

/// Deterministic trail draw packet (simulation output, not editor gizmos).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrailDrawPacket {
    pub weapon: WeaponId,
    pub points: Vec<TrailPoint>,
}

impl TrailDrawPacket {
    pub fn new(weapon: WeaponId, points: Vec<TrailPoint>) -> Self {
        Self { weapon, points }
    }
}

/// Weapon entity definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Weapon {
    pub id: WeaponId,
    pub entity: NodeId,
    pub owner: ParticipantId,
    pub anchors: Vec<WeaponAnchor>,
    pub collision: Vec<Capsule2>,
    pub trail: TrailSpec,
    pub tip: glam::DVec2,
}

impl Weapon {
    pub fn new(
        id: WeaponId,
        entity: NodeId,
        owner: ParticipantId,
        anchors: Vec<WeaponAnchor>,
        collision: Vec<Capsule2>,
        trail: TrailSpec,
        tip: glam::DVec2,
    ) -> Self {
        Self { id, entity, owner, anchors, collision, trail, tip }
    }
}

/// Grip definition: how a weapon attaches to hand sockets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GripDefinition {
    pub id: GripId,
    pub weapon: WeaponId,
    pub anchor: SocketId,
    pub hand: SocketId,
    pub offset: anim_character::pose::LocalTransform,
    pub hand_pose: Option<PoseId>,
    pub second_hand: Option<SocketId>,
    pub second_anchor: Option<SocketId>,
    pub blend: Rational,
}

impl GripDefinition {
    pub fn new(
        id: GripId,
        weapon: WeaponId,
        anchor: SocketId,
        hand: SocketId,
        offset: anim_character::pose::LocalTransform,
        blend: Rational,
    ) -> Self {
        Self {
            id,
            weapon,
            anchor,
            hand,
            offset,
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend,
        }
    }
}

/// Weapon attachment state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AttachState {
    /// Weapon is firmly attached to the grip.
    Attached(GripId),
    /// Weapon is blending between free pose and attached pose.
    Blending { grip: GripId, progress: Rational },
    /// Weapon is detached, optionally following an authored trajectory.
    Detached { trajectory: Option<TrajectoryId> },
}

impl Default for AttachState {
    fn default() -> Self {
        Self::Detached { trajectory: None }
    }
}

/// Per-weapon tracking state during combat evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeaponTrack {
    pub weapon: WeaponId,
    pub state: AttachState,
    pub action: WeaponAction,
    pub override_pose: Option<anim_character::pose::LocalTransform>,
    pub blend_start: Option<FramePos>,
    pub blend_trajectory: Option<TrajectoryId>,
    pub events_emitted: bool,
}

impl WeaponTrack {
    pub fn new(weapon: WeaponId, action: WeaponAction) -> Self {
        Self {
            weapon,
            state: AttachState::default(),
            action,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
            events_emitted: false,
        }
    }
}

/// Weapon action states (spec §27 Data structures).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeaponAction {
    #[default]
    Idle,
    Draw {
        duration: Rational,
    },
    Sheathe {
        duration: Rational,
    },
    Ready,
    Swing {
        arc: ArcId,
    },
    Thrust {
        arc: ArcId,
    },
    Block,
    Clash {
        contact: ContactMarkerId,
    },
    Throw {
        trajectory: TrajectoryId,
    },
    Drop,
    Catch {
        attach_at: FramePos,
    },
}

/// Recorded action with stable ID and timing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionRecord {
    pub id: ActionId,
    pub participant: ParticipantId,
    pub weapon: WeaponId,
    pub start: FramePos,
    pub duration: Rational,
    pub kind: WeaponAction,
    pub events_emitted: bool,
}

impl ActionRecord {
    pub fn new(
        id: ActionId,
        participant: ParticipantId,
        weapon: WeaponId,
        start: FramePos,
        duration: Rational,
        kind: WeaponAction,
    ) -> Self {
        Self { id, participant, weapon, start, duration, kind, events_emitted: false }
    }
}

/// Combat participant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Participant {
    pub id: ParticipantId,
    pub entity: NodeId,
    pub rig: RigDefinitionId,
    pub root_override: Option<anim_character::motion::RootTransform>,
}

impl Participant {
    pub fn new(id: ParticipantId, entity: NodeId, rig: RigDefinitionId) -> Self {
        Self { id, entity, rig, root_override: None }
    }
}

/// Combat sequence: participants, actions, contacts, timing links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatSequence {
    pub id: CombatSequenceId,
    pub participants: Vec<ParticipantId>,
    pub actions: BTreeMap<ActionId, ActionRecord>,
    pub contacts: BTreeMap<ContactMarkerId, ContactMarker>,
    pub timing_links: Vec<TimingLink>,
    pub auto_resolve: bool,
    pub correction_limits: Option<CorrectionLimits>,
}

impl CombatSequence {
    pub fn new(id: CombatSequenceId) -> Self {
        Self {
            id,
            participants: Vec::new(),
            actions: BTreeMap::new(),
            contacts: BTreeMap::new(),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        }
    }
}

/// Contact marker between attacker and defender.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactMarker {
    pub id: ContactMarkerId,
    pub at: FramePos,
    pub attacker: AttackerPoint,
    pub target: TargetPoint,
    pub duration: Rational,
    pub reaction: Option<ReactionEvent>,
    pub effect_cue: Option<EventDefinitionId>,
    pub audio_cue: Option<EventDefinitionId>,
}

impl ContactMarker {
    pub fn new(
        id: ContactMarkerId,
        at: FramePos,
        attacker: AttackerPoint,
        target: TargetPoint,
        duration: Rational,
    ) -> Self {
        Self {
            id,
            at,
            attacker,
            target,
            duration,
            reaction: None,
            effect_cue: None,
            audio_cue: None,
        }
    }
}

/// Attacker side of a contact marker.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AttackerPoint {
    pub weapon: WeaponId,
    pub bone: BoneId,
    pub position: glam::DVec2,
}

/// Target side of a contact marker.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TargetPoint {
    pub participant: ParticipantId,
    pub bone: BoneId,
    pub position: glam::DVec2,
}

/// Timing link between paired actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingLink {
    pub source: ActionId,
    pub target: ActionId,
    pub offset: Rational,
}

/// Reaction state of a participant.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum ReactionState {
    #[default]
    None,
    Hit {
        target: BoneId,
    },
    Block,
    Dodge {
        direction: glam::DVec2,
    },
    Knockback {
        impulse: glam::DVec2,
        duration: Rational,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CorrectionLimits {
    pub max_distance: f64,
    pub max_passes: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ReactionMotion {
    BoneAngles { offsets: BTreeMap<BoneId, f64> },
    Dodge { direction: glam::DVec2, distance: f64 },
    Knockback { impulse: glam::DVec2, duration: Rational },
}

/// Reaction event emitted on contact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReactionEvent {
    pub target: BoneId,
    pub kind: ReactionKind,
    pub intensity: f64,
    pub frame: FramePos,
    pub motion: Option<ReactionMotion>,
    pub recovery: Option<Rational>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReactionKind {
    Hit,
    Block,
    Dodge,
    Knockback,
}

/// Root alignment proposal (not applied until accepted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RootCorrectionProposal {
    pub contact: ContactMarkerId,
    pub delta: glam::DVec2,
    pub window: Rational,
    pub accepted: bool,
}

impl RootCorrectionProposal {
    pub fn new(contact: ContactMarkerId, delta: glam::DVec2, window: Rational) -> Self {
        Self { contact, delta, window, accepted: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArcKey {
    pub at: FramePos,
    pub angle: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrajectoryKey {
    pub at: FramePos,
    pub pose: anim_character::pose::LocalTransform,
    pub scale: glam::DVec2,
}
