//! Project wire data to runtime combat domain types.

use crate::error::{CombatError, CombatResult};
use crate::types::*;
use anim_character::pose::LocalTransform;
use anim_core::{EventDefinitionId, NodeId};
use anim_project::schema::combat::{
    CombatData, WireAttachState, WireAttackerPoint, WireCombatSequence, WireContactMarker,
    WireCorrectionLimits, WireGripDefinition, WireLocalTransform, WireParticipant,
    WireReactionEvent, WireReactionKind, WireReactionMotion, WireRootCorrectionProposal,
    WireRootTransform, WireTargetPoint, WireTimingLink, WireWeapon, WireWeaponAction,
    WireWeaponAnchor, WireWeaponTrack, COMBAT_SCHEMA_VERSION,
};
use glam::DVec2;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedCombat {
    pub participants: BTreeMap<ParticipantId, Participant>,
    pub weapons: BTreeMap<WeaponId, Weapon>,
    pub grips: BTreeMap<GripId, GripDefinition>,
    pub sequences: BTreeMap<CombatSequenceId, CombatSequence>,
    pub weapon_tracks: BTreeMap<WeaponId, WeaponTrack>,
    pub correction_proposals: BTreeMap<ContactMarkerId, RootCorrectionProposal>,
    pub trajectories: BTreeMap<TrajectoryId, Vec<TrajectoryKey>>,
    pub arcs: BTreeMap<ArcId, Vec<ArcKey>>,
    pub body_capsules: BTreeMap<NodeId, Vec<Capsule2>>,
}

pub fn load(data: &CombatData) -> CombatResult<LoadedCombat> {
    if data.version != COMBAT_SCHEMA_VERSION {
        return Err(CombatError::InvalidCombatSequence(format!(
            "unsupported combat schema version {}",
            data.version
        )));
    }
    Ok(LoadedCombat {
        participants: data
            .participants
            .iter()
            .map(|(id, participant)| (ParticipantId(*id), participant_data(participant)))
            .collect(),
        weapons: data
            .weapons
            .iter()
            .map(|(id, weapon)| (WeaponId(*id), weapon_data(weapon)))
            .collect(),
        grips: data
            .grips
            .iter()
            .map(|(id, grip)| Ok((GripId(*id), grip_data(grip, &data.weapons)?)))
            .collect::<CombatResult<_>>()?,
        sequences: data
            .sequences
            .iter()
            .map(|(id, sequence)| (CombatSequenceId(*id), sequence_data(sequence)))
            .collect(),
        weapon_tracks: data
            .weapon_tracks
            .iter()
            .map(|(id, track)| (WeaponId(*id), track_data(track)))
            .collect(),
        correction_proposals: data
            .correction_proposals
            .iter()
            .map(|(id, proposal)| (ContactMarkerId(*id), proposal_data(proposal)))
            .collect(),
        trajectories: data
            .trajectories
            .iter()
            .map(|(id, keys)| {
                (
                    TrajectoryId(*id),
                    keys.iter()
                        .map(|key| TrajectoryKey {
                            at: key.at,
                            pose: local(&key.pose),
                            scale: DVec2::from_array(key.scale),
                        })
                        .collect(),
                )
            })
            .collect(),
        arcs: data
            .arcs
            .iter()
            .map(|(id, keys)| {
                (
                    ArcId(*id),
                    keys.iter()
                        .map(|key| ArcKey { at: key.at, angle: key.angle })
                        .collect(),
                )
            })
            .collect(),
        body_capsules: data
            .body_capsules
            .iter()
            .map(|(bone, capsules)| (*bone, capsules.iter().map(capsule).collect()))
            .collect(),
    })
}

fn local(value: &WireLocalTransform) -> LocalTransform {
    LocalTransform::new(value.x, value.y, value.rotation, 1.0, 1.0, value.depth)
}

fn participant_data(value: &WireParticipant) -> Participant {
    Participant {
        id: ParticipantId(value.id),
        entity: value.entity,
        rig: RigDefinitionId(value.rig),
        root_override: value.root_override.as_ref().map(root),
    }
}

fn root(value: &WireRootTransform) -> crate::RootTransform {
    crate::RootTransform {
        position: DVec2::from_array(value.position),
        rotation: value.rotation,
        depth: value.depth,
    }
}

fn capsule(value: &anim_project::schema::combat::WireCapsule2) -> Capsule2 {
    Capsule2::new(
        DVec2::from_array(value.point1),
        DVec2::from_array(value.point2),
        value.radius,
    )
}

fn weapon_data(value: &WireWeapon) -> Weapon {
    Weapon {
        id: WeaponId(value.id),
        entity: value.entity,
        owner: ParticipantId(value.owner),
        anchors: value.anchors.iter().map(anchor).collect(),
        collision: value.collision.iter().map(capsule).collect(),
        trail: TrailSpec {
            enabled: value.trail.enabled,
            width: value.trail.width,
            fade: value.trail.fade,
            max_points: value.trail.max_points,
            clear_on_detach: value.trail.clear_on_detach,
            break_distance: value.trail.break_distance,
        },
        tip: DVec2::from_array(value.tip),
    }
}

fn anchor(value: &WireWeaponAnchor) -> WeaponAnchor {
    WeaponAnchor { socket: SocketId(value.socket), offset: local(&value.offset) }
}

fn grip_data(
    value: &WireGripDefinition,
    weapons: &BTreeMap<uuid::Uuid, WireWeapon>,
) -> CombatResult<GripDefinition> {
    let weapon = weapons
        .get(&value.weapon)
        .ok_or(CombatError::WeaponNotFound(WeaponId(value.weapon)))?;
    let anchor = weapon.anchors.iter().find(|anchor| anchor.socket == value.anchor).ok_or(
        CombatError::SocketNotFound {
            grip: GripId(value.id),
            socket: SocketId(value.anchor),
        },
    )?;
    let inverse = anim_character::pose::invert_affine(&local(&anchor.offset).to_matrix())
        .ok_or_else(|| CombatError::InvalidGrip {
        grip: GripId(value.id),
        reason: "singular prop anchor".into(),
    })?;
    let offset = local(&value.offset);
    let matrix = anim_character::pose::mat_mul(&offset.to_matrix(), &inverse);
    let (rotation, sx, sy, x, y) = anim_character::pose::decompose_trs(&matrix);
    Ok(GripDefinition {
        id: GripId(value.id),
        weapon: WeaponId(value.weapon),
        anchor: SocketId(value.anchor),
        hand: SocketId(value.hand),
        offset: LocalTransform::new(
            x,
            y,
            rotation,
            sx,
            sy,
            offset.depth - anchor.offset.depth,
        ),
        hand_pose: value.hand_pose.map(PoseId),
        second_hand: value.second_hand.map(SocketId),
        second_anchor: value.second_anchor.map(SocketId),
        blend: value.blend,
    })
}

fn attach_state(value: &WireAttachState) -> AttachState {
    match value {
        WireAttachState::Attached { grip } => AttachState::Attached(GripId(*grip)),
        WireAttachState::Blending { grip, progress } => {
            AttachState::Blending { grip: GripId(*grip), progress: *progress }
        }
        WireAttachState::Detached { trajectory } => {
            AttachState::Detached { trajectory: trajectory.map(TrajectoryId) }
        }
    }
}

fn weapon_action(value: &WireWeaponAction) -> WeaponAction {
    match value {
        WireWeaponAction::Idle => WeaponAction::Idle,
        WireWeaponAction::Draw { duration } => WeaponAction::Draw { duration: *duration },
        WireWeaponAction::Sheathe { duration } => {
            WeaponAction::Sheathe { duration: *duration }
        }
        WireWeaponAction::Ready => WeaponAction::Ready,
        WireWeaponAction::Swing { arc } => WeaponAction::Swing { arc: ArcId(*arc) },
        WireWeaponAction::Thrust { arc } => WeaponAction::Thrust { arc: ArcId(*arc) },
        WireWeaponAction::Block => WeaponAction::Block,
        WireWeaponAction::Clash { contact } => {
            WeaponAction::Clash { contact: ContactMarkerId(*contact) }
        }
        WireWeaponAction::Throw { trajectory } => {
            WeaponAction::Throw { trajectory: TrajectoryId(*trajectory) }
        }
        WireWeaponAction::Drop => WeaponAction::Drop,
        WireWeaponAction::Catch { attach_at } => {
            WeaponAction::Catch { attach_at: *attach_at }
        }
    }
}

fn track_data(value: &WireWeaponTrack) -> WeaponTrack {
    WeaponTrack {
        weapon: WeaponId(value.weapon),
        state: attach_state(&value.state),
        action: weapon_action(&value.action),
        override_pose: value.override_pose.as_ref().map(local),
        blend_start: value.blend_start,
        blend_trajectory: value.blend_trajectory.map(TrajectoryId),
        events_emitted: false,
    }
}

fn sequence_data(value: &WireCombatSequence) -> CombatSequence {
    CombatSequence {
        id: CombatSequenceId(value.id),
        participants: value.participants.iter().copied().map(ParticipantId).collect(),
        actions: value
            .actions
            .iter()
            .map(|(id, action)| {
                (
                    ActionId(*id),
                    ActionRecord {
                        id: ActionId(action.id),
                        participant: ParticipantId(action.participant),
                        weapon: WeaponId(action.weapon),
                        start: action.start,
                        duration: action.duration,
                        kind: weapon_action(&action.kind),
                        events_emitted: false,
                    },
                )
            })
            .collect(),
        contacts: value
            .contacts
            .iter()
            .map(|(id, contact)| (ContactMarkerId(*id), contact_data(contact)))
            .collect(),
        timing_links: value.timing_links.iter().map(timing_link).collect(),
        auto_resolve: value.auto_resolve,
        correction_limits: value.correction_limits.map(correction_limits),
    }
}

fn attacker(value: &WireAttackerPoint) -> AttackerPoint {
    AttackerPoint {
        weapon: WeaponId(value.weapon),
        bone: BoneId(NodeId(value.bone)),
        position: DVec2::from_array(value.position),
    }
}

fn target(value: &WireTargetPoint) -> TargetPoint {
    TargetPoint {
        participant: ParticipantId(value.participant),
        bone: BoneId(NodeId(value.bone)),
        position: DVec2::from_array(value.position),
    }
}

fn contact_data(value: &WireContactMarker) -> ContactMarker {
    ContactMarker {
        id: ContactMarkerId(value.id),
        at: value.at,
        attacker: attacker(&value.attacker),
        target: target(&value.target),
        duration: value.duration,
        reaction: value.reaction.as_ref().map(reaction),
        effect_cue: value.effect_cue.map(EventDefinitionId),
        audio_cue: value.audio_cue.map(EventDefinitionId),
    }
}

fn reaction(value: &WireReactionEvent) -> ReactionEvent {
    ReactionEvent {
        target: BoneId(NodeId(value.target)),
        kind: match value.kind {
            WireReactionKind::Hit => ReactionKind::Hit,
            WireReactionKind::Block => ReactionKind::Block,
            WireReactionKind::Dodge => ReactionKind::Dodge,
            WireReactionKind::Knockback => ReactionKind::Knockback,
        },
        intensity: value.intensity,
        frame: value.frame,
        motion: value.motion.as_ref().map(reaction_motion),
        recovery: value.recovery,
    }
}

pub fn reaction_motion(value: &WireReactionMotion) -> ReactionMotion {
    match value {
        WireReactionMotion::BoneAngles { offsets } => ReactionMotion::BoneAngles {
            offsets: offsets
                .iter()
                .map(|(bone, angle)| (BoneId(NodeId(*bone)), *angle))
                .collect(),
        },
        WireReactionMotion::Dodge { direction, distance } => ReactionMotion::Dodge {
            direction: DVec2::from_array(*direction),
            distance: *distance,
        },
        WireReactionMotion::Knockback { impulse, duration } => ReactionMotion::Knockback {
            impulse: DVec2::from_array(*impulse),
            duration: *duration,
        },
    }
}

fn timing_link(value: &WireTimingLink) -> TimingLink {
    TimingLink {
        source: ActionId(value.source),
        target: ActionId(value.target),
        offset: value.offset,
    }
}

fn correction_limits(value: WireCorrectionLimits) -> CorrectionLimits {
    CorrectionLimits { max_distance: value.max_distance, max_passes: value.max_passes }
}

fn proposal_data(value: &WireRootCorrectionProposal) -> RootCorrectionProposal {
    RootCorrectionProposal {
        contact: ContactMarkerId(value.contact),
        delta: DVec2::from_array(value.delta),
        window: value.window,
        accepted: value.accepted,
    }
}
