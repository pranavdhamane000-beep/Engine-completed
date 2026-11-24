//! Compiled action timeline (spec §27 Algorithms: Timing Links & Action Windows).
//!
//! This module compiles a validated `CombatSequence` into a canonical timeline
//! of action intervals and trigger events. Compilation is pure and
//! deterministic: the same sequence produces identical output regardless of
//! authoring/insertion order.
//!
//! Units: `ActionRecord.start` is an exact [`FramePos`]; `ActionRecord.duration`
//! and `TimingLink.offset` are exact **rational frame units**. No seconds and
//! no `f64` enter the timing arithmetic.
//!
//! Key concepts:
//! - **Action interval**: `[start, start + duration)` — the active window.
//! - **Timing link**: `effectiveStart(target) = effectiveStart(source) + offset`.
//! - **Trigger events**: entry (once at start), release (once at end), reaction
//!   (once at the authored reaction frame) and contact (once at the authored
//!   marker onset). A zero-duration action still owns a contact authored exactly
//!   at its start.
//! - **Canonical order**: intervals by `(start, participant, weapon, action)`;
//!   triggers by `(at, participant, action, role ordinal, marker)`.
//!
//! Each trigger carries a derived [`EventOccurrenceId`] built from fixed-size
//! UUID bytes, the role ordinal and the authored onset's canonical rational
//! numerator/denominator. No per-output-frame float bits are hashed.

use crate::error::{CombatError, CombatResult};
use crate::types::{
    ActionId, CombatSequence, CombatSequenceId, ContactMarkerId, EventDefinitionId,
    ParticipantId, WeaponAction, WeaponId,
};
use anim_core::{EventOccurrenceId, FramePos, Rational};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Compiled timeline entry for an action's active interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionInterval {
    pub action: ActionId,
    pub participant: ParticipantId,
    pub weapon: WeaponId,
    pub kind: WeaponAction,
    pub start: FramePos,
    pub end: FramePos,
}

/// Trigger event fired once at an exact `FramePos` within an action interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionTrigger {
    /// Owning combat sequence.
    pub sequence: CombatSequenceId,
    /// Source action record.
    pub action: ActionId,
    /// Owning participant.
    pub participant: ParticipantId,
    /// Weapon driven by the action.
    pub weapon: WeaponId,
    /// Authored action kind, so a record-aware consumer can enforce the
    /// `valid_transition` table without re-reading the sequence.
    pub kind: WeaponAction,
    /// Role of this occurrence.
    pub trigger: TriggerKind,
    /// Authored onset, exact.
    pub at: FramePos,
    /// For contact/reaction triggers: the marker that emitted it.
    pub contact: Option<ContactMarkerId>,
    /// For reaction triggers: the authored reaction kind.
    pub reaction_kind: Option<crate::types::ReactionKind>,
    /// For contact triggers: the authored audio cue definition.
    pub audio_cue: Option<EventDefinitionId>,
    /// For contact triggers: the authored effect cue definition.
    pub effect_cue: Option<EventDefinitionId>,
    /// Canonical, seek-reproducible occurrence identity.
    pub occurrence_id: EventOccurrenceId,
}

/// Kind of trigger emitted during an action interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TriggerKind {
    /// Action becomes active (fires once at start).
    Entry,
    /// Action becomes inactive (fires once at end).
    Release,
    /// Reaction fired from a contact marker within the interval.
    Reaction,
    /// A contact with authored audio or effects reaches its onset.
    Contact,
}

/// Complete compiled timeline for a combat sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledTimeline {
    /// Compilation algorithm version that produced this timeline.
    pub compilation_version: u32,
    /// Action intervals sorted by `(start, participant, weapon, action)`.
    pub intervals: Vec<ActionInterval>,
    /// Triggers sorted by `(at, participant, action, role ordinal, marker)`.
    pub triggers: Vec<ActionTrigger>,
    /// Map from `ActionId` to its interval index for O(1) lookup.
    #[serde(skip)]
    interval_index: BTreeMap<ActionId, usize>,
    /// Map from `ActionId` to its trigger indices for O(1) lookup.
    #[serde(skip)]
    trigger_index: BTreeMap<ActionId, Vec<usize>>,
}

/// Exact rational frame units for a position: `frame + subframe`.
pub(crate) fn frame_units(position: FramePos) -> CombatResult<Rational> {
    let whole = Rational::new(position.frame() as i128, 1)
        .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))?;
    whole
        .checked_add(*position.subframe())
        .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))
}

/// Convert exact rational frame units back to a normalized position.
fn from_frame_units(units: Rational) -> CombatResult<FramePos> {
    let whole = units
        .floor_to_i64()
        .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))?;
    let whole_rational = Rational::new(whole as i128, 1)
        .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))?;
    let fraction = units
        .checked_sub(whole_rational)
        .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))?;
    FramePos::new(whole, fraction)
        .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))
}

/// Add exact rational **frame** units to a position.
fn add_frames(position: FramePos, frames: Rational) -> CombatResult<FramePos> {
    let total = frame_units(position)?
        .checked_add(frames)
        .map_err(|error| CombatError::InvalidCombatSequence(error.to_string()))?;
    from_frame_units(total)
}

/// Stable role ordinal used by canonical trigger ordering and hashing.
fn role_ordinal(kind: TriggerKind) -> u8 {
    match kind {
        TriggerKind::Entry => 0,
        TriggerKind::Release => 1,
        TriggerKind::Reaction => 2,
        TriggerKind::Contact => 3,
    }
}

/// Derive a trigger occurrence ID from fixed-size authored bytes only.
fn trigger_occurrence_id(
    sequence: CombatSequenceId,
    participant: ParticipantId,
    action: ActionId,
    contact: Option<ContactMarkerId>,
    role: TriggerKind,
    onset: FramePos,
) -> EventOccurrenceId {
    let mut payload = Vec::with_capacity(1 + 16 * 4 + 1 + 8 + 16 + 16);
    payload.push(1u8);
    payload.extend_from_slice(&sequence.0.as_u128().to_le_bytes());
    payload.extend_from_slice(&participant.0.as_u128().to_le_bytes());
    payload.extend_from_slice(&action.0.as_u128().to_le_bytes());
    payload.extend_from_slice(&contact.map_or(0u128, |id| id.0.as_u128()).to_le_bytes());
    payload.push(role_ordinal(role));
    payload.extend_from_slice(&onset.frame().to_le_bytes());
    payload.extend_from_slice(&onset.subframe().num().to_le_bytes());
    payload.extend_from_slice(&onset.subframe().den().to_le_bytes());
    let digest = anim_core::domain_hash("anim_engine/combat_trigger_v1", &payload);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    EventOccurrenceId(Uuid::from_u128(u128::from_le_bytes(bytes)))
}

impl CompiledTimeline {
    /// Compile a validated `CombatSequence` into a canonical timeline.
    ///
    /// Steps:
    /// 1. Refuse timing-link cycles (`apply_timing_links` runs the real DFS).
    /// 2. Propagate effective starts in topological order with an id-sorted
    ///    ready set, in exact rational frame units. Multiple incoming links
    ///    must agree or the compile fails with
    ///    [`CombatError::ConflictingEffectiveStart`].
    /// 3. Build half-open intervals and once-only triggers.
    /// 4. Enforce the weapon `valid_transition` table per `(participant,
    ///    weapon)` in effective-time order.
    /// 5. Sort and index the result canonically.
    pub fn compile(sequence: &CombatSequence) -> CombatResult<Self> {
        let timing_pairs = crate::combat::paired_tracks::apply_timing_links(
            sequence.timing_links.as_slice(),
        )?;

        let mut effective: BTreeMap<ActionId, Rational> = BTreeMap::new();
        for (&action_id, action) in &sequence.actions {
            effective.insert(action_id, frame_units(action.start)?);
        }

        let mut adjacency: BTreeMap<ActionId, Vec<(ActionId, Rational)>> = BTreeMap::new();
        let mut indegree: BTreeMap<ActionId, usize> =
            sequence.actions.keys().map(|&id| (id, 0)).collect();
        for &(source, target, offset) in &timing_pairs {
            if !sequence.actions.contains_key(&source) {
                return Err(CombatError::ActionNotFound(source));
            }
            if !sequence.actions.contains_key(&target) {
                return Err(CombatError::ActionNotFound(target));
            }
            adjacency.entry(source).or_default().push((target, offset));
            *indegree.entry(target).or_insert(0) += 1;
        }

        let mut ready: BTreeSet<ActionId> =
            indegree.iter().filter(|(_, &degree)| degree == 0).map(|(&id, _)| id).collect();
        let mut incoming: BTreeMap<ActionId, Rational> = BTreeMap::new();
        let mut visited: BTreeSet<ActionId> = BTreeSet::new();

        while let Some(source) = ready.pop_first() {
            visited.insert(source);
            let source_units =
                *effective.get(&source).ok_or(CombatError::ActionNotFound(source))?;
            if let Some(links) = adjacency.get(&source) {
                for &(target, offset) in links {
                    let candidate = source_units.checked_add(offset).map_err(|error| {
                        CombatError::InvalidCombatSequence(error.to_string())
                    })?;
                    match incoming.get(&target) {
                        Some(&existing) if existing != candidate => {
                            return Err(CombatError::ConflictingEffectiveStart {
                                action: target,
                                existing: from_frame_units(existing)?,
                                incoming: from_frame_units(candidate)?,
                            });
                        }
                        Some(_) => {}
                        None => {
                            incoming.insert(target, candidate);
                            effective.insert(target, candidate);
                        }
                    }
                    let degree = indegree
                        .get_mut(&target)
                        .ok_or(CombatError::ActionNotFound(target))?;
                    *degree = degree.saturating_sub(1);
                    if *degree == 0 {
                        ready.insert(target);
                    }
                }
            }
        }

        if visited.len() != sequence.actions.len() {
            let member = sequence
                .actions
                .keys()
                .find(|id| !visited.contains(id))
                .copied()
                .unwrap_or_default();
            return Err(CombatError::TimingLinkCycle(member));
        }

        let mut intervals = Vec::with_capacity(sequence.actions.len());
        let mut triggers = Vec::new();

        for (&action_id, action) in &sequence.actions {
            let start_units =
                *effective.get(&action_id).ok_or(CombatError::ActionNotFound(action_id))?;
            let start = from_frame_units(start_units)?;
            let end = add_frames(start, action.duration)?;
            let end_units = frame_units(end)?;

            intervals.push(ActionInterval {
                action: action_id,
                participant: action.participant,
                weapon: action.weapon,
                kind: action.kind.clone(),
                start,
                end,
            });

            triggers.push(ActionTrigger {
                sequence: sequence.id,
                action: action_id,
                participant: action.participant,
                weapon: action.weapon,
                kind: action.kind.clone(),
                trigger: TriggerKind::Entry,
                at: start,
                contact: None,
                reaction_kind: None,
                audio_cue: None,
                effect_cue: None,
                occurrence_id: trigger_occurrence_id(
                    sequence.id,
                    action.participant,
                    action_id,
                    None,
                    TriggerKind::Entry,
                    start,
                ),
            });

            for (&contact_id, contact) in &sequence.contacts {
                if contact.attacker.weapon != action.weapon {
                    continue;
                }
                let contact_units = frame_units(contact.at)?;
                // Half-open ownership. A zero-duration action owns a marker
                // authored exactly at its start; it owns nothing after it.
                let owns = if start_units == end_units {
                    contact_units == start_units
                } else {
                    start_units <= contact_units && contact_units < end_units
                };
                if !owns {
                    continue;
                }
                if contact.audio_cue.is_some() || contact.effect_cue.is_some() {
                    triggers.push(ActionTrigger {
                        sequence: sequence.id,
                        action: action_id,
                        participant: action.participant,
                        weapon: action.weapon,
                        kind: action.kind.clone(),
                        trigger: TriggerKind::Contact,
                        at: contact.at,
                        contact: Some(contact_id),
                        reaction_kind: None,
                        audio_cue: contact.audio_cue,
                        effect_cue: contact.effect_cue,
                        occurrence_id: trigger_occurrence_id(
                            sequence.id,
                            action.participant,
                            action_id,
                            Some(contact_id),
                            TriggerKind::Contact,
                            contact.at,
                        ),
                    });
                }
                if let Some(reaction) = &contact.reaction {
                    triggers.push(ActionTrigger {
                        sequence: sequence.id,
                        action: action_id,
                        participant: action.participant,
                        weapon: action.weapon,
                        kind: action.kind.clone(),
                        trigger: TriggerKind::Reaction,
                        at: reaction.frame,
                        contact: Some(contact_id),
                        reaction_kind: Some(reaction.kind),
                        audio_cue: None,
                        effect_cue: None,
                        occurrence_id: trigger_occurrence_id(
                            sequence.id,
                            action.participant,
                            action_id,
                            Some(contact_id),
                            TriggerKind::Reaction,
                            reaction.frame,
                        ),
                    });
                }
            }

            triggers.push(ActionTrigger {
                sequence: sequence.id,
                action: action_id,
                participant: action.participant,
                weapon: action.weapon,
                kind: action.kind.clone(),
                trigger: TriggerKind::Release,
                at: end,
                contact: None,
                reaction_kind: None,
                audio_cue: None,
                effect_cue: None,
                occurrence_id: trigger_occurrence_id(
                    sequence.id,
                    action.participant,
                    action_id,
                    None,
                    TriggerKind::Release,
                    end,
                ),
            });
        }

        // Enforce the explicit weapon transition table in effective-time order.
        let mut grouped: BTreeMap<(ParticipantId, WeaponId), Vec<&ActionInterval>> =
            BTreeMap::new();
        for interval in &intervals {
            grouped
                .entry((interval.participant, interval.weapon))
                .or_default()
                .push(interval);
        }
        for ((_participant, weapon), mut actions) in grouped {
            actions.sort_by(|left, right| {
                left.start.cmp(&right.start).then_with(|| left.action.cmp(&right.action))
            });
            for pair in actions.windows(2) {
                if !crate::weapon::actions::valid_transition(&pair[0].kind, &pair[1].kind) {
                    return Err(CombatError::InvalidWeaponActionTransition {
                        weapon,
                        from: format!("{:?}", pair[0].kind),
                        to: format!("{:?}", pair[1].kind),
                    });
                }
            }
        }

        intervals.sort_by(|left, right| {
            left.start
                .cmp(&right.start)
                .then_with(|| left.participant.cmp(&right.participant))
                .then_with(|| left.weapon.cmp(&right.weapon))
                .then_with(|| left.action.cmp(&right.action))
        });

        triggers.sort_by(|left, right| {
            left.at
                .cmp(&right.at)
                .then_with(|| left.participant.cmp(&right.participant))
                .then_with(|| left.action.cmp(&right.action))
                .then_with(|| role_ordinal(left.trigger).cmp(&role_ordinal(right.trigger)))
                .then_with(|| left.contact.cmp(&right.contact))
        });

        let mut interval_index = BTreeMap::new();
        for (index, interval) in intervals.iter().enumerate() {
            interval_index.insert(interval.action, index);
        }

        let mut trigger_index: BTreeMap<ActionId, Vec<usize>> = BTreeMap::new();
        for (index, trigger) in triggers.iter().enumerate() {
            trigger_index.entry(trigger.action).or_default().push(index);
        }

        Ok(Self {
            compilation_version: TIMELINE_COMPILATION_VERSION,
            intervals,
            triggers,
            interval_index,
            trigger_index,
        })
    }

    /// Get an action's interval by its ID.
    pub fn interval(&self, action: ActionId) -> Option<&ActionInterval> {
        self.interval_index.get(&action).map(|&index| &self.intervals[index])
    }

    /// Get triggers for an action by its ID, in canonical order.
    pub fn triggers(&self, action: ActionId) -> Vec<&ActionTrigger> {
        self.trigger_index
            .get(&action)
            .map(|indices| indices.iter().map(|&index| &self.triggers[index]).collect())
            .unwrap_or_default()
    }

    /// Find all intervals active at a given exact position.
    pub fn active_at(&self, at: FramePos) -> Vec<&ActionInterval> {
        self.intervals
            .iter()
            .filter(|interval| interval.start <= at && at < interval.end)
            .collect()
    }

    /// Find all triggers at a given exact position.
    pub fn triggers_at(&self, at: FramePos) -> Vec<&ActionTrigger> {
        self.triggers.iter().filter(|trigger| trigger.at == at).collect()
    }

    /// Get all intervals in canonical order.
    pub fn all_intervals(&self) -> &[ActionInterval] {
        &self.intervals
    }

    /// Get all triggers in canonical order.
    pub fn all_triggers(&self) -> &[ActionTrigger] {
        &self.triggers
    }
}

/// Version of the timeline compilation algorithm.
///
/// v4: exact rational frame units for durations/offsets, canonical trigger
/// occurrence IDs with participant/weapon/cue metadata, canonical ordering by
/// `(at, participant, action, role, marker)`, and compiler-enforced weapon
/// transitions.
pub const TIMELINE_COMPILATION_VERSION: u32 = 4;
