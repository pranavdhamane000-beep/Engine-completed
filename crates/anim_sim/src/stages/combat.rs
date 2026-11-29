//! Compile authored choreography once and evaluate it on the canonical sim clock.

use super::character::{self, CharacterFrame, CompiledCharacter};
use crate::error::SimResult;
use crate::state::SimulationContext;
use crate::{SimError, SimTick};
use anim_character::pose::{matrix_to_world_transform_with_depth, WorldTransform};
use anim_character::{BoneId, CharacterState, IkTarget, ResolvedCharacter, SocketId};
use anim_combat::combat::{CompiledTimeline, TriggerKind};
use anim_combat::types::*;
use anim_combat::weapon::attachment::{
    blend_attachment, resolve_weapon_attachment_with_free_pose,
};
use anim_core::{FrameRate, NodeId};
use anim_project::schema::combat::*;
use anim_scene::SceneSnapshot;
use glam::DVec2;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub struct PropFrame {
    pub weapon: Uuid,
    pub entity: NodeId,
    /// Rotation, XY scale, XY translation, depth.
    pub affine: [f64; 6],
    pub tip: [f64; 2],
    /// Oldest to newest (tick, scene X, scene Y, layer depth).
    pub trail: Vec<(SimTick, [f64; 3])>,
    pub trail_spec: Option<TrailSpec>,
    pub attached: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropTrailPoint {
    pub position: [f64; 3],
    pub width: f64,
    pub opacity: f64,
}

struct PosedProp {
    world: WorldTransform,
    attached: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReactionFrame {
    pub contact: Uuid,
    pub participant: Uuid,
    pub weight: f64,
    pub recovering: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Penetration {
    pub contact: Uuid,
    pub depth: f64,
    /// Unit direction in which to move the target.
    pub direction: [f64; 2],
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CombatFrame {
    pub props: Vec<PropFrame>,
    pub participants: BTreeMap<Uuid, NodeId>,
    pub actions: Vec<Uuid>,
    pub contacts: Vec<Uuid>,
    pub reactions: Vec<ReactionFrame>,
    pub penetrations: Vec<Penetration>,
}

pub(crate) struct CompiledCombat {
    data: CombatData,
    rate: FrameRate,
    timelines: BTreeMap<Uuid, CompiledTimeline>,
    grips: BTreeMap<GripId, GripDefinition>,
}

pub(crate) struct ContactOnset<'a> {
    pub sequence: Uuid,
    pub action: ActionId,
    pub participant: ParticipantId,
    pub at: FramePos,
    pub marker: &'a WireContactMarker,
    pub occurrence: anim_core::EventOccurrenceId,
}

/// Read-only timing and bound scene actors for an effective combat beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatBeat {
    pub id: u128,
    pub at: FramePos,
    pub until: FramePos,
    pub actor: NodeId,
    pub target: Option<NodeId>,
}

fn fail(err: impl std::fmt::Display) -> SimError {
    SimError::MissingInput(format!("combat: {err}"))
}

fn world(w: WireLocalTransform, scale: [f64; 2]) -> WorldTransform {
    WorldTransform {
        translation: DVec2::new(w.x, w.y),
        rotation: w.rotation,
        scale: DVec2::from_array(scale),
        depth: w.depth,
    }
}

fn action(kind: &WireWeaponAction) -> WeaponAction {
    match *kind {
        WireWeaponAction::Idle => WeaponAction::Idle,
        WireWeaponAction::Draw { duration } => WeaponAction::Draw { duration },
        WireWeaponAction::Sheathe { duration } => WeaponAction::Sheathe { duration },
        WireWeaponAction::Ready => WeaponAction::Ready,
        WireWeaponAction::Swing { arc } => WeaponAction::Swing { arc: ArcId(arc) },
        WireWeaponAction::Thrust { arc } => WeaponAction::Thrust { arc: ArcId(arc) },
        WireWeaponAction::Block => WeaponAction::Block,
        WireWeaponAction::Clash { contact } => {
            WeaponAction::Clash { contact: ContactMarkerId(contact) }
        }
        WireWeaponAction::Throw { trajectory } => {
            WeaponAction::Throw { trajectory: TrajectoryId(trajectory) }
        }
        WireWeaponAction::Drop => WeaponAction::Drop,
        WireWeaponAction::Catch { attach_at } => WeaponAction::Catch { attach_at },
    }
}

impl CompiledCombat {
    pub(crate) fn beats(&self) -> SimResult<Vec<CombatBeat>> {
        let mut beats = Vec::new();
        for (&sequence, timeline) in &self.timelines {
            for action in &timeline.intervals {
                let mut id = [0; 32];
                id[..16].copy_from_slice(sequence.as_bytes());
                id[16..].copy_from_slice(action.action.0.as_bytes());
                let digest = anim_core::domain_hash("anim_sim.combat_action_beat.v1", &id);
                beats.push(CombatBeat {
                    id: u128::from_be_bytes(
                        digest[..16].try_into().expect("digest prefix"),
                    ),
                    at: action.start,
                    until: action.end,
                    actor: self.data.participants[&action.participant.0].entity,
                    target: None,
                });
            }
            // A contact remains relevant to choreography without an audio or
            // effect cue. Resolve its actor from the same effective intervals
            // that own the timeline's cue and reaction triggers.
            for contact in self.data.sequences[&sequence].contacts.values() {
                let Some(owner) = timeline.intervals.iter().find(|action| {
                    action.weapon.0 == contact.attacker.weapon
                        && action.start <= contact.at
                        && (contact.at < action.end
                            || action.start == action.end && action.start == contact.at)
                }) else {
                    continue;
                };
                let mut id = [0; 32];
                id[..16].copy_from_slice(sequence.as_bytes());
                id[16..].copy_from_slice(contact.id.as_bytes());
                let digest = anim_core::domain_hash("anim_sim.combat_contact_beat.v1", &id);
                let fractional_end =
                    contact.at.subframe().checked_add(contact.duration).map_err(fail)?;
                beats.push(CombatBeat {
                    id: u128::from_be_bytes(
                        digest[..16].try_into().expect("digest prefix"),
                    ),
                    at: contact.at,
                    until: FramePos::new(contact.at.frame(), fractional_end)
                        .map_err(fail)?,
                    actor: self.data.participants[&owner.participant.0].entity,
                    target: Some(
                        self.data.participants[&contact.target.participant].entity,
                    ),
                });
            }
        }
        beats.sort_by_key(|beat| (beat.at, beat.id));
        Ok(beats)
    }

    pub(crate) fn compile(
        scene: &anim_project::SceneData,
        rate: FrameRate,
    ) -> SimResult<Option<Self>> {
        let data = &scene.combat;
        if data.is_empty() {
            return Ok(None);
        }
        data.validate(scene).map_err(fail)?;
        let loaded = anim_combat::wire::load(data).map_err(fail)?;
        let mut timelines = BTreeMap::new();
        for (id, seq) in &loaded.sequences {
            let timeline = CompiledTimeline::compile(seq).map_err(fail)?;
            for contact in
                seq.contacts.values().filter(|contact| contact.reaction.is_some())
            {
                if timeline
                    .triggers
                    .iter()
                    .filter(|trigger| {
                        trigger.trigger == TriggerKind::Reaction
                            && trigger.contact == Some(contact.id)
                    })
                    .count()
                    != 1
                {
                    return Err(fail(format!(
                        "reaction contact {} needs one owning action at its marker",
                        contact.id
                    )));
                }
            }
            for contact in seq.contacts.values().filter(|contact| {
                contact.audio_cue.is_some() || contact.effect_cue.is_some()
            }) {
                if timeline
                    .triggers
                    .iter()
                    .filter(|trigger| {
                        trigger.trigger == TriggerKind::Contact
                            && trigger.contact == Some(contact.id)
                    })
                    .count()
                    != 1
                {
                    return Err(fail(format!(
                        "cue contact {} needs one owning action at its marker",
                        contact.id
                    )));
                }
            }
            timelines.insert(id.0, timeline);
        }
        let mut exclusive: BTreeMap<WeaponId, Vec<_>> = BTreeMap::new();
        for interval in timelines.values().flat_map(|timeline| &timeline.intervals) {
            if interval.start < interval.end {
                exclusive.entry(interval.weapon).or_default().push(interval);
            }
        }
        for (weapon, intervals) in &mut exclusive {
            intervals.sort_by_key(|interval| (interval.start, interval.action));
            if intervals.windows(2).any(|pair| pair[0].end > pair[1].start) {
                return Err(fail(format!("overlapping actions on weapon {weapon}")));
            }
        }
        for grip in loaded.grips.values() {
            let weapon = &data.weapons[&grip.weapon.0];
            let participant = &data.participants[&weapon.owner];
            let default = scene
                .characters
                .get(&participant.entity)
                .ok_or_else(|| fail(format!("grip {} owner character missing", grip.id)))?;
            let mut bindings = vec![default];
            if let Some(variants) = scene.character_variants.get(&participant.entity) {
                bindings.extend(variants.values());
            }
            for binding in bindings {
                let hand = data
                    .hand_socket_for_rig(participant.id, binding.rig_id, grip.hand.0)
                    .map_err(fail)?;
                if !binding.sockets.contains_key(&hand) {
                    return Err(fail(format!("grip {} has no hand {hand}", grip.id)));
                }
                if let Some(second) = grip.second_hand {
                    let socket_id = data
                        .hand_socket_for_rig(participant.id, binding.rig_id, second.0)
                        .map_err(fail)?;
                    let socket = binding.sockets.get(&socket_id).ok_or_else(|| {
                        fail(format!("grip {} off-hand socket missing", grip.id))
                    })?;
                    if binding
                        .chains
                        .values()
                        .filter(|chain| chain.effector == socket.bone)
                        .count()
                        != 1
                    {
                        return Err(fail(format!(
                            "grip {} needs exactly one off-hand chain",
                            grip.id
                        )));
                    }
                }
            }
        }
        let grips = loaded.grips;
        Ok(Some(Self { data: data.clone(), rate, timelines, grips }))
    }

    pub(crate) fn contact_onsets(&self) -> impl Iterator<Item = ContactOnset<'_>> {
        self.timelines.iter().flat_map(|(&sequence, timeline)| {
            let wire = &self.data.sequences[&sequence];
            timeline.triggers.iter().filter_map(move |trigger| {
                if trigger.trigger != TriggerKind::Contact {
                    return None;
                }
                let marker = wire.contacts.get(&trigger.contact?.0)?;
                Some(ContactOnset {
                    sequence,
                    action: trigger.action,
                    participant: timeline.interval(trigger.action)?.participant,
                    at: trigger.at,
                    marker,
                    occurrence: trigger.occurrence_id,
                })
            })
        })
    }

    fn elapsed(&self, at: FramePos, start: FramePos) -> SimResult<Rational> {
        self.rate
            .time_of(at)
            .and_then(|t| t.checked_sub(self.rate.time_of(start)?))
            .map_err(fail)
    }

    /// Convert authored **frame units** to exact seconds.
    ///
    /// `ActionRecord.duration`, `ContactMarker.duration`, `Draw`/`Sheathe`
    /// duration and timing-link offsets are frame units; `elapsed` and
    /// `tick_duration` are seconds. Convert before comparing.
    fn frames_to_seconds(&self, frames: Rational) -> SimResult<Rational> {
        let seconds_per_frame =
            Rational::new(self.rate.den as i128, self.rate.num as i128).map_err(fail)?;
        frames.checked_mul(seconds_per_frame).map_err(fail)
    }

    fn participant_for_owner(&self, owner: NodeId) -> SimResult<&WireParticipant> {
        self.data
            .participants
            .values()
            .find(|participant| participant.entity == owner)
            .ok_or_else(|| fail(format!("participant for character {owner} missing")))
    }

    fn rig_id_for_snapshot(
        &self,
        owner: NodeId,
        snapshot: &SceneSnapshot,
    ) -> SimResult<Uuid> {
        if let Some(rig) = snapshot.character_rigs.get(&owner) {
            return Ok(Uuid::from_u128(*rig));
        }
        Ok(self.participant_for_owner(owner)?.rig)
    }

    fn trajectory(&self, id: Uuid, at: FramePos) -> SimResult<WorldTransform> {
        let keys = &self.data.trajectories[&id];
        let next = keys.partition_point(|key| key.at <= at);
        let key = &keys[next.saturating_sub(1)];
        let first = world(key.pose, key.scale);
        let Some(end) = keys.get(next).filter(|_| next != 0) else { return Ok(first) };
        let p = fraction(self.elapsed(at, key.at)?, self.elapsed(end.at, key.at)?)?;
        blend_attachment(&first, &world(end.pose, end.scale), p).map_err(fail)
    }
}

fn fraction(elapsed: Rational, duration: Rational) -> SimResult<f64> {
    if duration == Rational::zero() || elapsed >= duration {
        return Ok(1.0);
    }
    if elapsed <= Rational::zero() {
        return Ok(0.0);
    }
    elapsed.checked_div(duration).map(|r| r.to_f64().clamp(0.0, 1.0)).map_err(fail)
}

#[derive(Default)]
struct PoseDelta {
    root: DVec2,
    angles: BTreeMap<BoneId, f64>,
}

struct TickPlan<'a> {
    frame: CombatFrame,
    deltas: BTreeMap<NodeId, PoseDelta>,
    active: BTreeMap<Uuid, &'a anim_combat::combat::ActionInterval>,
    contacts: Vec<(&'a WireCombatSequence, &'a WireContactMarker)>,
}

impl CompiledCombat {
    fn plan(&self, at: FramePos, tick_duration: Rational) -> SimResult<TickPlan<'_>> {
        let mut frame = CombatFrame {
            participants: self
                .data
                .participants
                .iter()
                .map(|(&id, p)| (id, p.entity))
                .collect(),
            ..CombatFrame::default()
        };
        let mut active = BTreeMap::new();
        let mut deltas = BTreeMap::<NodeId, PoseDelta>::new();
        let mut contacts = Vec::new();
        let accepted: BTreeMap<_, _> = self
            .data
            .correction_proposals
            .values()
            .filter(|p| p.accepted)
            .map(|p| (p.contact, p))
            .collect();
        for (&id, seq) in &self.data.sequences {
            let timeline = &self.timelines[&id];
            for a in timeline.intervals.iter().filter(|a| a.start <= at && at < a.end) {
                frame.actions.push(a.action.0);
                if active.insert(a.weapon.0, a).is_some() {
                    return Err(fail(format!(
                        "overlapping actions on weapon {}",
                        a.weapon
                    )));
                }
            }
            for marker in seq.contacts.values() {
                let since_contact = self.elapsed(at, marker.at)?;
                if since_contact < Rational::zero() {
                    continue;
                }
                let contact_hold = self.frames_to_seconds(marker.duration)?;
                if since_contact < contact_hold.max(tick_duration) {
                    frame.contacts.push(marker.id);
                    contacts.push((seq, marker));
                }
                let target = &self.data.participants[&marker.target.participant];
                if let Some(p) = accepted.get(&marker.id) {
                    if since_contact < p.window.max(tick_duration)
                        && target.root_override.is_none()
                    {
                        deltas.entry(target.entity).or_default().root +=
                            DVec2::from_array(p.delta);
                    }
                }
                let Some(r) = &marker.reaction else { continue };
                let trigger = timeline
                    .triggers
                    .iter()
                    .find(|t| {
                        t.trigger == TriggerKind::Reaction
                            && t.contact == Some(ContactMarkerId(marker.id))
                    })
                    .ok_or_else(|| {
                        fail(format!("missing compiled reaction {}", marker.id))
                    })?;
                let elapsed = self.elapsed(at, trigger.at)?;
                if elapsed < Rational::zero() {
                    continue;
                }
                let mut hold = contact_hold.max(tick_duration);
                if let Some(WireReactionMotion::Knockback { duration, .. }) = r.motion {
                    hold = hold.max(duration);
                }
                let recovery = r.recovery.unwrap_or(Rational::zero());
                let recovering = elapsed >= hold;
                let weight = if recovering {
                    r.intensity
                        * (1.0
                            - fraction(elapsed.checked_sub(hold).map_err(fail)?, recovery)?)
                } else {
                    r.intensity
                };
                if weight <= 0.0 {
                    continue;
                }
                frame.reactions.push(ReactionFrame {
                    contact: marker.id,
                    participant: target.id,
                    weight,
                    recovering,
                });
                let d = deltas.entry(target.entity).or_default();
                match &r.motion {
                    Some(WireReactionMotion::BoneAngles { offsets }) => {
                        for (&bone, &angle) in offsets {
                            *d.angles.entry(BoneId(NodeId(bone))).or_default() +=
                                angle * weight;
                        }
                    }
                    Some(WireReactionMotion::Dodge { direction, distance })
                        if target.root_override.is_none() =>
                    {
                        d.root += DVec2::from_array(*direction).normalize()
                            * (*distance * weight * fraction(elapsed, hold)?);
                    }
                    Some(WireReactionMotion::Knockback { impulse, duration })
                        if target.root_override.is_none() =>
                    {
                        d.root += DVec2::from_array(*impulse)
                            * (duration.to_f64() * weight * fraction(elapsed, *duration)?);
                    }
                    _ => {}
                }
            }
        }
        frame.actions.sort_unstable();
        frame.contacts.sort_unstable();
        frame.reactions.sort_by_key(|r| r.contact);
        Ok(TickPlan { frame, deltas, active, contacts })
    }
}

fn affine(pose: &WorldTransform) -> [f64; 6] {
    [
        pose.rotation,
        pose.scale.x,
        pose.scale.y,
        pose.translation.x,
        pose.translation.y,
        pose.depth,
    ]
}

fn point(pose: &WorldTransform, xy: DVec2) -> DVec2 {
    let (s, c) = pose.rotation.sin_cos();
    let p = pose.scale * xy;
    pose.translation + DVec2::new(c * p.x - s * p.y, s * p.x + c * p.y)
}

impl PropFrame {
    pub fn contact_point(&self, xy: [f64; 2]) -> [f32; 3] {
        let [rotation, sx, sy, x, y, depth] = self.affine;
        let (s, c) = rotation.sin_cos();
        let local_x = sx * xy[0];
        let local_y = sy * xy[1];
        [
            (x + c * local_x - s * local_y) as f32,
            (y + s * local_x + c * local_y) as f32,
            // The renderer maps scene depth to negative world Z in perspective.
            -depth as f32,
        ]
    }
}

fn capsule(pose: &WorldTransform, c: &WireCapsule2) -> SimResult<Capsule2> {
    if pose.scale.x <= 0.0 || (pose.scale.x - pose.scale.y).abs() > 1e-6 {
        return Err(fail("combat capsules require positive uniform scale"));
    }
    Ok(Capsule2::new(
        point(pose, DVec2::from_array(c.point1)),
        point(pose, DVec2::from_array(c.point2)),
        c.radius * pose.scale.x,
    ))
}

fn authored_prop(snapshot: &SceneSnapshot, entity: NodeId) -> SimResult<WorldTransform> {
    let node = snapshot
        .nodes
        .iter()
        .find(|n| n.id == entity)
        .ok_or_else(|| fail(format!("missing prop node {entity}")))?;
    Ok(matrix_to_world_transform_with_depth(
        &node.world_transform,
        node.physical_depth.unwrap_or(node.z),
    ))
}

fn solve_rigs(
    combat: &CompiledCombat,
    rigs: &[CompiledCharacter],
    snapshot: &SceneSnapshot,
    at: FramePos,
    deltas: &BTreeMap<NodeId, PoseDelta>,
) -> SimResult<BTreeMap<NodeId, ResolvedCharacter>> {
    let overrides: BTreeMap<_, _> = combat
        .data
        .participants
        .values()
        .filter_map(|p| p.root_override.map(|root| (p.entity, root)))
        .collect();
    rigs.iter()
        .map(|rig| {
            let active = rig.active_for_snapshot(snapshot).map_err(fail)?;
            let mut seeded = character::seed_frame(rig, snapshot).map_err(fail)?;
            if let Some(d) = deltas.get(&rig.owner) {
                let participant = combat.participant_for_owner(rig.owner)?;
                seeded.root_transform.position += d.root;
                for (&logical, &angle) in &d.angles {
                    let actual = combat
                        .data
                        .bone_for_rig(participant.id, active.rig_id, logical.0)
                        .map_err(fail)?;
                    let bone = BoneId(actual);
                    let mut local =
                        seeded.current_pose.get(bone).copied().ok_or_else(|| fail(bone))?;
                    let updated = local.rotation + angle;
                    if !updated.is_finite() {
                        return Err(fail(format!("non-finite reaction on bone {bone}")));
                    }
                    local.rotation = anim_character::normalize_angle(
                        updated.rem_euclid(std::f64::consts::TAU),
                    );
                    seeded
                        .skeleton
                        .bone(bone)
                        .map_err(fail)?
                        .limit
                        .apply_to_local(&mut local);
                    seeded.current_pose.set(bone, local);
                }
            }
            if let Some(root) = overrides.get(&rig.owner) {
                seeded.root_transform.position = DVec2::from_array(root.position);
                seeded.root_transform.rotation = root.rotation;
                seeded.root_transform.depth = root.depth;
            }
            let solved = anim_character::solve_full_body(&seeded, at).map_err(fail)?;
            Ok((rig.owner, solved))
        })
        .collect()
}

impl CompiledCombat {
    fn resolve_props(
        &self,
        context: &mut SimulationContext,
        snapshot: &SceneSnapshot,
        at: FramePos,
        active: &BTreeMap<Uuid, &anim_combat::combat::ActionInterval>,
        rigs: &mut BTreeMap<NodeId, ResolvedCharacter>,
    ) -> SimResult<BTreeMap<Uuid, PosedProp>> {
        let mut props = BTreeMap::new();
        let mut dominant_hands = BTreeMap::<NodeId, BTreeSet<Uuid>>::new();
        let mut offhand_jobs = BTreeMap::new();
        for (&id, weapon) in &self.data.weapons {
            let fallback = WireWeaponTrack {
                weapon: id,
                state: WireAttachState::Detached { trajectory: None },
                action: WireWeaponAction::Idle,
                override_pose: None,
                blend_start: None,
                blend_trajectory: None,
            };
            let track = self.data.weapon_tracks.get(&id).unwrap_or(&fallback);
            let interval = active.get(&id).copied();
            let kind =
                interval.map(|a| a.kind.clone()).unwrap_or_else(|| action(&track.action));
            let mut state = match track.state {
                WireAttachState::Attached { grip } => AttachState::Attached(GripId(grip)),
                WireAttachState::Blending { grip, progress } => {
                    AttachState::Blending { grip: GripId(grip), progress }
                }
                WireAttachState::Detached { trajectory } => {
                    AttachState::Detached { trajectory: trajectory.map(TrajectoryId) }
                }
            };
            let mut blend_start = track.blend_start;
            match kind {
                WeaponAction::Throw { trajectory } => {
                    state = AttachState::Detached { trajectory: Some(trajectory) }
                }
                WeaponAction::Drop => state = AttachState::Detached { trajectory: None },
                WeaponAction::Catch { attach_at } if at < attach_at => {
                    state = AttachState::Detached {
                        trajectory: track.blend_trajectory.map(TrajectoryId),
                    };
                }
                WeaponAction::Draw { duration } if duration > Rational::zero() => {
                    if let (AttachState::Attached(grip), Some(interval)) =
                        (&state, interval)
                    {
                        let elapsed = self.elapsed(at, interval.start)?;
                        let blend = self.frames_to_seconds(duration)?;
                        if elapsed < blend {
                            state = AttachState::Blending {
                                grip: *grip,
                                progress: elapsed.checked_div(blend).map_err(fail)?,
                            };
                            blend_start = Some(interval.start);
                        }
                    }
                }
                _ => {}
            }
            if matches!(state, AttachState::Blending { .. })
                && blend_start.is_some_and(|start| at < start)
            {
                state = AttachState::Detached {
                    trajectory: track.blend_trajectory.map(TrajectoryId),
                };
            }
            let attached = track.override_pose.is_none()
                && !matches!(state, AttachState::Detached { .. });
            let pose = if let Some(manual) = track.override_pose {
                let scale = authored_prop(snapshot, weapon.entity)?.scale.to_array();
                world(manual, scale)
            } else if let AttachState::Detached { trajectory } = state {
                match trajectory {
                    Some(id) => self.trajectory(id.0, at)?,
                    None => authored_prop(snapshot, weapon.entity)?,
                }
            } else {
                let (grip_id, blend) = match state {
                    AttachState::Attached(grip) => (grip, None),
                    AttachState::Blending { grip, progress } => {
                        (grip, Some(progress.to_f64()))
                    }
                    AttachState::Detached { .. } => unreachable!(),
                };
                let saved = &self.data.grips[&grip_id.0];
                let weapon_owner = &self.data.weapons[&saved.weapon];
                let participant = &self.data.participants[&weapon_owner.owner];
                let owner = participant.entity;
                let participant_id = participant.id;
                if let Some(interval) = interval {
                    if self.data.participants[&interval.participant.0].entity != owner {
                        return Err(fail(format!(
                            "action {} does not own grip {}",
                            interval.action, grip_id
                        )));
                    }
                }
                let free = if blend.is_some() {
                    let start = blend_start
                        .ok_or_else(|| fail(format!("weapon {id} missing blend start")))?;
                    if let Some(trajectory) = track.blend_trajectory {
                        self.trajectory(trajectory, start)?
                    } else {
                        let source = context
                            .frame_cache
                            .get_or_evaluate(&context.document, context.scene, start)
                            .map_err(fail)?;
                        authored_prop(&source, weapon.entity)?
                    }
                } else {
                    authored_prop(snapshot, weapon.entity)?
                };
                let rig = context
                    .compiled_characters
                    .iter()
                    .find(|r| r.owner == owner)
                    .ok_or_else(|| fail(format!("missing rig {owner}")))?
                    .active_for_snapshot(snapshot)
                    .map_err(fail)?;
                let solved = rigs
                    .get(&owner)
                    .ok_or_else(|| fail(format!("missing pose {owner}")))?;
                let hand = self
                    .data
                    .hand_socket_for_rig(participant_id, rig.rig_id, saved.hand)
                    .map_err(fail)?;
                let second = saved
                    .second_hand
                    .map(|socket| {
                        self.data
                            .hand_socket_for_rig(participant_id, rig.rig_id, socket)
                            .map_err(fail)
                    })
                    .transpose()?;
                let mut grip = self.grips[&grip_id].clone();
                grip.hand = SocketId(hand);
                grip.second_hand = second.map(SocketId);
                let domain_track = WeaponTrack {
                    weapon: WeaponId(id),
                    state,
                    action: kind,
                    override_pose: None,
                    blend_start: track.blend_start,
                    blend_trajectory: track.blend_trajectory.map(TrajectoryId),
                    events_emitted: false,
                };
                let posed = resolve_weapon_attachment_with_free_pose(
                    &solved.world_pose,
                    &rig.state.skeleton,
                    &domain_track,
                    &std::collections::BTreeMap::from([(grip_id, grip)]),
                    &rig.state.sockets,
                    &free,
                )
                .map_err(fail)?
                .ok_or_else(|| fail(format!("weapon {id} has no attached pose")))?;
                let weight = blend.unwrap_or(1.0);
                if weight > 0.0 {
                    dominant_hands.entry(owner).or_default().insert(hand);
                }
                if let (Some(second), Some(anchor)) =
                    (second.filter(|_| weight > 0.0), saved.second_anchor)
                {
                    let anchor = weapon
                        .anchors
                        .iter()
                        .find(|a| a.socket == anchor)
                        .ok_or_else(|| fail(format!("missing prop anchor {anchor}")))?;
                    if offhand_jobs
                        .insert(owner, (id, second, anchor.offset, weight))
                        .is_some()
                    {
                        return Err(fail(format!(
                            "rig {owner} has conflicting two-handed grips"
                        )));
                    }
                }
                posed
            };
            if !affine(&pose).iter().all(|v| v.is_finite()) {
                return Err(fail(format!("weapon {id} has non-finite pose")));
            }
            props.insert(id, PosedProp { world: pose, attached });
        }
        for (owner, (prop, second, anchor, weight)) in offhand_jobs {
            let rig = context
                .compiled_characters
                .iter()
                .find(|r| r.owner == owner)
                .ok_or_else(|| fail(format!("missing rig {owner}")))?
                .active_for_snapshot(snapshot)
                .map_err(fail)?;
            let solved = rigs
                .get_mut(&owner)
                .ok_or_else(|| fail(format!("missing pose {owner}")))?;
            solve_offhand(
                &rig.state,
                solved,
                &dominant_hands[&owner],
                second,
                &props[&prop].world,
                anchor,
                weight,
            )?;
        }
        Ok(props)
    }
}

fn solve_offhand(
    character: &CharacterState,
    solved: &mut ResolvedCharacter,
    dominant: &BTreeSet<Uuid>,
    secondary: Uuid,
    prop: &WorldTransform,
    anchor: WireLocalTransform,
    weight: f64,
) -> SimResult<()> {
    let hand = &character.sockets[&SocketId(secondary)];
    let chain = character
        .active_chains
        .values()
        .find(|c| c.effector == hand.bone)
        .ok_or_else(|| fail(format!("missing off-hand IK chain {secondary}")))?;
    let mut protected: Vec<_> =
        solved.contacts.values().filter(|c| c.active).map(|c| c.bone).collect();
    protected.extend(dominant.iter().map(|&id| character.sockets[&SocketId(id)].bone));
    for mut bone in protected {
        loop {
            if chain.bones.contains(&bone) || chain.effector == bone {
                return Err(fail(format!(
                    "off-hand chain {0} moves a protected bone {bone}",
                    chain.id
                )));
            }
            let Some(parent) = character.skeleton.bone(bone).map_err(fail)?.parent else {
                break;
            };
            bone = parent;
        }
    }
    let rotation = prop.rotation + anchor.rotation - hand.local.rotation;
    let (s, c) = rotation.sin_cos();
    let scale = solved.world_pose.get(hand.bone).ok_or_else(|| fail(hand.bone))?.scale;
    let offset = hand.local.translation * scale;
    let target = point(prop, DVec2::new(anchor.x, anchor.y))
        - DVec2::new(c * offset.x - s * offset.y, s * offset.x + c * offset.y);
    let mut input = character.clone();
    input.current_pose = solved.pose.clone();
    input.root_transform = solved.root_transform.clone();
    input.contact_locks = solved.contacts.clone();
    input.active_chains.retain(|id, _| *id == chain.id);
    input.targets.clear();
    input.targets.insert(
        chain.id,
        vec![IkTarget { chain: chain.id, position: target, orientation: 0.0, weight }],
    );
    let mut next = anim_character::solve_full_body(&input, solved.frame).map_err(fail)?;
    let before = next.world_pose.get(hand.bone).ok_or_else(|| fail(hand.bone))?;
    let mut local = next.pose.get(hand.bone).copied().ok_or_else(|| fail(hand.bone))?;
    let delta = anim_character::normalize_angle(
        (rotation - before.rotation).rem_euclid(std::f64::consts::TAU),
    );
    local.rotation = anim_character::normalize_angle(
        (local.rotation + delta * weight * chain.blend).rem_euclid(std::f64::consts::TAU),
    );
    character.skeleton.bone(hand.bone).map_err(fail)?.limit.apply_to_local(&mut local);
    input.current_pose = next.pose;
    input.current_pose.set(hand.bone, local);
    input.active_chains.clear();
    let mut refreshed =
        anim_character::solve_full_body(&input, solved.frame).map_err(fail)?;
    refreshed.diagnostics.append(&mut solved.diagnostics);
    refreshed.diagnostics.append(&mut next.diagnostics);
    *solved = refreshed;
    Ok(())
}

impl CompiledCombat {
    fn contacts(
        &self,
        contacts: &[(&WireCombatSequence, &WireContactMarker)],
        rigs: &BTreeMap<NodeId, ResolvedCharacter>,
        props: &BTreeMap<Uuid, PosedProp>,
        snapshot: &SceneSnapshot,
    ) -> SimResult<Vec<Penetration>> {
        let mut penetrations = Vec::new();
        for (_, marker) in contacts {
            let target = &self.data.participants[&marker.target.participant];
            let rig_id = self.rig_id_for_snapshot(target.entity, snapshot)?;
            let id = self
                .data
                .bone_for_rig(target.id, rig_id, NodeId(marker.target.bone))
                .map_err(fail)?;
            let Some(body) = self.data.body_capsules.get(&id) else { continue };
            let bone =
                rigs[&target.entity].world_pose.get(BoneId(id)).ok_or_else(|| fail(id))?;
            let weapon_world = &props[&marker.attacker.weapon].world;
            let mut deepest: Option<Penetration> = None;
            for w in &self.data.weapons[&marker.attacker.weapon].collision {
                let w = capsule(weapon_world, w)?;
                for b in body {
                    let b = capsule(bone, b)?;
                    if let Some((depth, direction)) =
                        anim_combat::combat::anti_penetration::penetration_with_direction(
                            &w, &b,
                        )
                        .map_err(fail)?
                    {
                        if deepest.as_ref().is_none_or(|p| depth > p.depth) {
                            deepest = Some(Penetration {
                                contact: marker.id,
                                depth,
                                direction: direction.to_array(),
                            });
                        }
                    }
                }
            }
            penetrations.extend(deepest);
        }
        Ok(penetrations)
    }
}

pub(crate) fn sample(
    combat: &CompiledCombat,
    context: &mut SimulationContext,
    tick: SimTick,
    clock: crate::clock::SimulationClock,
    previous: Option<&CombatFrame>,
) -> SimResult<(Vec<CharacterFrame>, CombatFrame)> {
    let at = combat.rate.frame_containing(clock.time_of_tick(tick)?).map_err(fail)?;
    let snapshot = context
        .frame_cache
        .get_or_evaluate(&context.document, context.scene, at)
        .map_err(fail)?;
    let mut plan = combat.plan(at, clock.time_of_tick(SimTick(1))?)?;
    let mut applied = BTreeMap::<NodeId, f64>::new();
    let max_passes = plan
        .contacts
        .iter()
        .filter_map(|(seq, _)| seq.correction_limits.filter(|_| seq.auto_resolve))
        .map(|l| l.max_passes)
        .max()
        .unwrap_or(0);
    let mut rig_frames =
        solve_rigs(combat, &context.compiled_characters, &snapshot, at, &plan.deltas)?;
    let mut poses =
        combat.resolve_props(context, &snapshot, at, &plan.active, &mut rig_frames)?;
    let mut diagnostics = BTreeMap::new();
    for pass in 0..=max_passes {
        let hits = combat.contacts(&plan.contacts, &rig_frames, &poses, &snapshot)?;
        let mut changed = false;
        for hit in hits {
            diagnostics.insert(hit.contact, hit.clone());
            let (seq, marker) = plan
                .contacts
                .iter()
                .find(|(_, marker)| marker.id == hit.contact)
                .ok_or_else(|| fail(hit.contact))?;
            let Some(limits) =
                seq.correction_limits.filter(|l| seq.auto_resolve && pass < l.max_passes)
            else {
                continue;
            };
            let target = &combat.data.participants[&marker.target.participant];
            if target.root_override.is_some()
                || rig_frames[&target.entity].contacts.values().any(|lock| lock.active)
                || combat
                    .data
                    .correction_proposals
                    .values()
                    .any(|p| p.accepted && p.contact == marker.id)
            {
                continue;
            }
            let used = applied.entry(target.entity).or_default();
            let distance = hit.depth.min((limits.max_distance - *used).max(0.0));
            if distance <= 1e-9 {
                continue;
            }
            *used += distance;
            plan.deltas.entry(target.entity).or_default().root +=
                DVec2::from_array(hit.direction) * distance;
            changed = true;
        }
        if !changed {
            break;
        }
        rig_frames =
            solve_rigs(combat, &context.compiled_characters, &snapshot, at, &plan.deltas)?;
        poses =
            combat.resolve_props(context, &snapshot, at, &plan.active, &mut rig_frames)?;
    }
    plan.frame.penetrations = diagnostics.into_values().collect();
    for (id, PosedProp { world: pose, attached }) in poses {
        let weapon = &combat.data.weapons[&id];
        let local_tip = weapon.tip;
        let tip = point(&pose, DVec2::from_array(local_tip)).to_array();
        if !tip.iter().all(|v| v.is_finite()) {
            return Err(fail(format!("weapon {id} has non-finite tip")));
        }
        let prior = previous.and_then(|frame| frame.props.iter().find(|p| p.weapon == id));
        let style = &weapon.trail;
        let trail = update_trail(
            style,
            prior,
            attached,
            tick,
            clock,
            [tip[0], tip[1], pose.depth],
        )?;
        plan.frame.props.push(PropFrame {
            weapon: id,
            entity: weapon.entity,
            affine: affine(&pose),
            tip,
            trail,
            trail_spec: style.enabled.then_some(TrailSpec {
                enabled: true,
                width: style.width,
                fade: style.fade,
                max_points: style.max_points,
                clear_on_detach: style.clear_on_detach,
                break_distance: style.break_distance,
            }),
            attached,
        });
    }
    let characters = rig_frames
        .iter()
        .map(|(&owner, r)| {
            let rig_id =
                snapshot.character_rigs.get(&owner).map(|rig| uuid::Uuid::from_u128(*rig));
            CharacterFrame::from_resolved(owner, rig_id, r)
        })
        .collect();
    Ok((characters, plan.frame))
}

fn update_trail(
    style: &WireTrailSpec,
    prior: Option<&PropFrame>,
    attached: bool,
    tick: SimTick,
    clock: crate::SimulationClock,
    tip: [f64; 3],
) -> SimResult<Vec<(SimTick, [f64; 3])>> {
    use anim_combat::weapon::trail::SAMPLE_EPSILON;
    if !style.enabled {
        return Ok(Vec::new());
    }
    let prior = prior.filter(|p| {
        let old = glam::DVec3::new(p.tip[0], p.tip[1], p.affine[5]);
        let gap = (glam::DVec3::from_array(tip) - old).length();
        !(style.clear_on_detach && p.attached != attached)
            && !style.break_distance.is_some_and(|limit| gap > limit)
    });
    let Some(prior) = prior else {
        return Ok(vec![(tick, tip)]);
    };
    let mut trail = Vec::with_capacity(prior.trail.len().min(style.max_points) + 1);
    for &(time, position) in &prior.trail {
        let age = tick.0.checked_sub(time.0).ok_or_else(|| fail("trail tick overflow"))?;
        if age <= 0 {
            return Err(fail("non-increasing trail tick"));
        }
        if clock.time_of_tick(SimTick(age))?.to_f64() < style.fade {
            trail.push((time, position));
        }
    }
    let xy = DVec2::new(tip[0], tip[1]);
    // Compare against the last retained location, so repeated small moves
    // accumulate instead of being lost below the coincidence threshold.
    let reference = trail.last().map_or(prior.tip, |(_, p)| [p[0], p[1]]);
    if xy.distance(DVec2::from_array(reference)) > SAMPLE_EPSILON {
        trail.push((tick, tip));
    }
    if trail.len() > style.max_points {
        trail.drain(..trail.len() - style.max_points);
    }
    Ok(trail)
}

pub(crate) fn extract_trails(
    frame: Option<&CombatFrame>,
    clock: crate::SimulationClock,
    tick: SimTick,
) -> SimResult<BTreeMap<NodeId, Vec<PropTrailPoint>>> {
    let at =
        |tick| clock.frame_rate.frame_containing(clock.time_of_tick(tick)?).map_err(fail);
    let mut output = BTreeMap::new();
    for prop in
        frame.into_iter().flat_map(|frame| &frame.props).filter(|p| p.trail.len() >= 2)
    {
        let Some(spec) = &prop.trail_spec else { continue };
        let mut samples = Vec::with_capacity(prop.trail.len());
        let mut depths = BTreeMap::new();
        for &(tick, [x, y, z]) in &prop.trail {
            let t = at(tick)?;
            samples.push((DVec2::new(x, y), t));
            depths.insert(t, z);
        }
        let packet = anim_combat::weapon::trail::sample_trail_at_rate(
            WeaponId(prop.weapon),
            &samples,
            spec,
            clock.frame_rate,
            at(tick)?,
        )
        .map_err(fail)?;
        if packet.points.len() >= 2 {
            output.insert(
                prop.entity,
                packet
                    .points
                    .into_iter()
                    .map(|p| PropTrailPoint {
                        position: [p.position.x, p.position.y, depths[&p.time]],
                        width: p.width,
                        opacity: p.opacity,
                    })
                    .collect(),
            );
        }
    }
    Ok(output)
}
