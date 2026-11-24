//! Flat event schedule, canonical ordering, SIMULATION_INPUT_VERSION
//! (spec §14.5, §14.7 "Simulation input version").
//!
//! The schedule is a FLAT Vec of (tick, event_kind, event_payload) sorted
//! by the canonical order: (tick ASC, priority ASC, source ASC, local_seq
//! ASC, EventOccurrenceId ASC). This is a COMPILED artifact — the ONLY
//! authoritative source at runtime; evaluator output is never consulted
//! again. Building it is a pure function of the project document + scene +
//! clock settings (§14.5).

use crate::clock::{SimTick, SimulationClock};
use crate::error::{SimError, SimResult};
use crate::stages::combat::{CompiledCombat, ContactOnset};
use anim_core::{EventDefinitionId, EventOccurrenceId, NodeId, Rational, SceneId};
use anim_project::{EventKind, ProjectDocument, PropertyValue};
use anim_scene::snapshot::ContactPlayback;
use anim_scene::AudioCue;
use std::collections::{BTreeMap, BTreeSet};

/// Version of the compiled simulation input schema. Bump ONLY when the
/// canonical sort key, payload encoding or emitted event set changes —
/// never for internal optimizations.
///
/// v2 (ADR-0022): the occurrence tick is `ceil(t × rate)`, computed on the
/// exact rational. v1's expression divided by the rate (`ceil(t ÷ rate)`),
/// collapsing nearly every event toward tick 0 at 24 fps — a wrong-but-
/// deterministic schedule, so hash equality never exposed it.
pub const SIMULATION_INPUT_VERSION: u32 = 5;

/// One entry in the flat compiled schedule. `tick` is the ABSOLUTE tick
/// this event fires (ceil(t·rate) for the event's time). `priority` is
/// the event's priority (lower = earlier). `source` is the defining node's
/// NodeId (for stable tiebreak). `local_seq` is the index of this event
/// within its definition (definition emits multiple occurrences over time).
/// The id is the occurrence's BLAKE3-derived EventOccurrenceId (§14.5
/// canonical occurrence identity).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduledEvent {
    pub tick: SimTick,
    pub kind: EventKind,
    pub priority: i32,
    pub source: NodeId,
    pub local_seq: u32,
    pub occurrence_id: EventOccurrenceId,
    /// Kind-specific payload (versioned with SIMULATION_INPUT_VERSION).
    pub payload: EventPayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventPayload {
    Spawn { emitter: NodeId },
    ContactSpawn { emitter: NodeId, prop: Option<uuid::Uuid>, local_point_bits: [u64; 2] },
    Cue { cue_id: u32 },
    Note { text_hash: [u8; 16] },
}

/// The complete flat schedule for one scene + clock setting.
#[derive(Debug, Clone, PartialEq)]
pub struct TickSchedule {
    /// All events sorted by canonical order.
    pub events: Vec<ScheduledEvent>,
    /// Tick at which the first event occurs (for fast-forward bounds).
    pub first_tick: Option<SimTick>,
    /// Tick past the last event (for early-exit bounds).
    pub last_tick_plus_one: Option<SimTick>,
    /// Map from EventDefinitionId → (first local_seq, occurrence count)
    /// for fast cursor management. Not in canonical ordering — bookkeeping.
    pub definition_index: BTreeMap<EventDefinitionId, (u32, u32)>,
    /// Contact audio retains exact authored time independently of the spawn tick.
    pub contact_audio: Vec<AudioCue>,
}

impl TickSchedule {
    /// Compile the flat schedule from a project document + scene + clock.
    /// Pure function — no side effects, no random draws, no wall clock.
    pub fn compile(
        document: &ProjectDocument,
        scene_id: SceneId,
        clock: SimulationClock,
    ) -> SimResult<Self> {
        let scene = document
            .scenes
            .get(&scene_id)
            .ok_or_else(|| SimError::UnknownEventTarget(format!("scene {scene_id}")))?;
        let combat = CompiledCombat::compile(scene, document.frame_rate)?;
        Self::compile_with_combat(document, scene_id, clock, combat.as_ref())
    }

    pub(crate) fn compile_with_combat(
        document: &ProjectDocument,
        scene_id: SceneId,
        clock: SimulationClock,
        combat: Option<&CompiledCombat>,
    ) -> SimResult<Self> {
        let scene = document
            .scenes
            .get(&scene_id)
            .ok_or_else(|| SimError::UnknownEventTarget(format!("scene {scene_id}")))?;

        let mut all: Vec<ScheduledEvent> = Vec::new();
        let mut def_index = BTreeMap::new();
        let mut contact_audio = Vec::new();
        let mut replaced = BTreeSet::new();
        if let Some(combat) = combat {
            for onset in combat.contact_onsets() {
                let at = clock.frame_rate.time_of(onset.at).map_err(schedule_time)?;
                let rate = Rational::new(clock.rate.num.into(), clock.rate.den.into())
                    .map_err(schedule_time)?;
                let tick = SimTick(
                    at.checked_mul(rate)
                        .and_then(|t| t.ceil_to_i64())
                        .map_err(schedule_time)?,
                );
                if at < Rational::zero() {
                    return Err(schedule_time(format!(
                        "contact {} starts before tick zero",
                        onset.marker.id
                    )));
                }
                for (kind, cue) in [
                    (EventKind::Cue, onset.marker.audio_cue),
                    (EventKind::Spawn, onset.marker.effect_cue),
                ] {
                    let Some(cue) = cue.map(EventDefinitionId) else { continue };
                    let def =
                        scene.events.get(&cue).filter(|def| def.kind == kind).ok_or_else(
                            || {
                                SimError::UnknownEventTarget(format!(
                                    "contact {} expects a {kind:?} definition {cue}",
                                    onset.marker.id
                                ))
                            },
                        )?;
                    let occurrence_id = contact_occurrence(&onset, cue, kind, at);
                    let payload = if kind == EventKind::Cue {
                        let asset = def
                            .asset
                            .filter(|id| {
                                document.assets.get(id).is_some_and(|a| {
                                    a.kind == anim_assets::AssetKind::Audio
                                })
                            })
                            .ok_or_else(|| {
                                SimError::MissingInput(format!(
                                    "contact audio cue {cue} has no audio asset"
                                ))
                            })?;
                        contact_audio.push(AudioCue {
                            definition: cue,
                            occurrence: occurrence_id,
                            name: def.name.clone(),
                            asset: Some(asset),
                            at: onset.at,
                            contact_playback: Some(contact_playback(cue, def)?),
                        });
                        EventPayload::Cue { cue_id: asset.0.as_u128() as u32 }
                    } else {
                        let event_flag = scene
                            .nodes
                            .get(&def.source)
                            .and_then(|n| {
                                n.properties
                                    .get(anim_project::property::PROPERTY_EVENT_EMITTER)
                            })
                            .and_then(|p| p.default.as_ref());
                        if !scene.emitters.contains_key(&def.source)
                            || event_flag != Some(&PropertyValue::Bool(true))
                        {
                            return Err(SimError::UnknownEventTarget(format!(
                                "contact effect {cue}: source {} is not an event emitter",
                                def.source
                            )));
                        }
                        let weapon = &scene.combat.weapons[&onset.marker.attacker.weapon];
                        let prop = node_under(scene, def.source, weapon.entity)
                            .then_some(weapon.id);
                        EventPayload::ContactSpawn {
                            emitter: def.source,
                            prop,
                            local_point_bits: onset
                                .marker
                                .attacker
                                .position
                                .map(f64::to_bits),
                        }
                    };
                    replaced.insert((cue, at));
                    all.push(ScheduledEvent {
                        tick,
                        kind,
                        priority: def.priority,
                        source: def.source,
                        local_seq: 0,
                        occurrence_id,
                        payload,
                    });
                }
            }
        }

        // Iterate event definitions in NodeId order (stable source order)
        for (def_id, def) in &scene.events {
            let priority = def.priority;
            let kind = def.kind;
            // Each definition generates occurrences at its scheduled times.
            // Occurrence i fires at time t_i = def.times[i].
            // tick = ceil(t_i * rate) — v2 exact-rational formula.
            let rate_num = clock.rate.num as i128;
            let rate_den = clock.rate.den as i128;

            for (local_seq, time) in def.times.iter().enumerate() {
                if replaced.contains(&(*def_id, *time)) {
                    continue;
                }
                // tick = ceil(t × rate) = ceil((t.num × rate.num) /
                // (t.den × rate.den)) on exact rationals, positive operands
                // throughout, ceiling bias added to the product NUMERATOR
                // against the product DENOMINATOR. Checked — no silent wrap.
                let num =
                    time.num().checked_mul(rate_num).ok_or(SimError::TickOverflow(
                        format!("tick numerator overflow from {time} × rate"),
                    ))?;
                let den =
                    time.den().checked_mul(rate_den).ok_or(SimError::TickOverflow(
                        format!("tick denominator overflow from {time} × rate"),
                    ))?;
                let tick_val = num.checked_add(den - 1).ok_or(SimError::TickOverflow(
                    format!("tick ceiling bias overflow from {time} × rate"),
                ))? / den;
                let tick = SimTick(tick_val.try_into().map_err(|_| {
                    SimError::TickOverflow(format!("tick from {time} × rate"))
                })?);
                let occurrence_id = derive_event_occurrence_id(def_id, local_seq as u32);

                let payload = match kind {
                    EventKind::Spawn => EventPayload::Spawn {
                        emitter: def.source, // emitter IS the source node
                    },
                    EventKind::Cue => EventPayload::Cue {
                        cue_id: def.asset.map(|a| a.0.as_u128() as u32).unwrap_or(0),
                    },
                    EventKind::Note => {
                        // stable 16-byte hash of the definition name
                        // (short names zero-padded; never panics)
                        let bytes = def.name.as_bytes();
                        let mut text_hash = [0u8; 16];
                        let n = bytes.len().min(16);
                        text_hash[..n].copy_from_slice(&bytes[..n]);
                        EventPayload::Note { text_hash }
                    }
                };

                all.push(ScheduledEvent {
                    tick,
                    kind,
                    priority,
                    source: def.source,
                    local_seq: local_seq as u32,
                    occurrence_id,
                    payload,
                });
            }
            def_index.insert(*def_id, (0, def.times.len() as u32));
        }

        // Canonical sort: (tick ASC, priority ASC, source ASC, local_seq ASC, id ASC)
        all.sort_by(|a, b| {
            a.tick
                .0
                .cmp(&b.tick.0)
                .then(a.priority.cmp(&b.priority))
                .then(a.source.0.as_u128().cmp(&b.source.0.as_u128()))
                .then(a.local_seq.cmp(&b.local_seq))
                .then(a.occurrence_id.0.as_u128().cmp(&b.occurrence_id.0.as_u128()))
        });

        let first_tick = all.first().map(|e| e.tick);
        let last_tick_plus_one = all
            .last()
            .map(|e| {
                e.tick
                    .0
                    .checked_add(1)
                    .map(SimTick)
                    .ok_or_else(|| schedule_time("last tick overflow"))
            })
            .transpose()?;
        contact_audio.sort_by_key(|cue| (cue.at, cue.occurrence));

        Ok(Self {
            events: all,
            first_tick,
            last_tick_plus_one,
            definition_index: def_index,
            contact_audio,
        })
    }

    /// Find the index of the first event with tick >= target (lower bound).
    /// Used by the step loop's event cursor.
    pub fn lower_bound_tick(&self, target: SimTick) -> usize {
        self.events.partition_point(|e| e.tick.0 < target.0)
    }

    /// Include cues that started before the requested range and can still play.
    pub fn audio_cues_before(
        &self,
        document: &ProjectDocument,
        scene_id: SceneId,
        end_frame: i64,
    ) -> anim_scene::error::SceneResult<Vec<AudioCue>> {
        let authored =
            anim_scene::events::audio_cues_before(document, scene_id, end_frame)?;
        Ok(anim_scene::events::merge_contact_audio(
            authored,
            &self.contact_audio,
            end_frame,
        ))
    }
}

fn schedule_time(error: impl std::fmt::Display) -> SimError {
    SimError::TickOverflow(error.to_string())
}

fn node_under(scene: &anim_project::SceneData, mut node: NodeId, ancestor: NodeId) -> bool {
    for _ in 0..scene.nodes.len() {
        if node == ancestor {
            return true;
        }
        let Some(parent) = scene.nodes.get(&node).and_then(|n| n.parent) else { break };
        node = parent;
    }
    false
}

fn contact_playback(
    cue: EventDefinitionId,
    def: &anim_project::EventDefinition,
) -> SimResult<ContactPlayback> {
    let gain = match def.params.get("gain") {
        None => 1.0,
        Some(PropertyValue::Float(gain)) if gain.is_finite() && *gain >= 0.0 => *gain,
        Some(PropertyValue::Int(gain)) if *gain >= 0 => *gain as f64,
        _ => {
            return Err(SimError::MissingInput(format!(
                "contact audio cue {cue}: invalid gain"
            )));
        }
    };
    let duration_samples = match def.params.get("duration_samples") {
        None => None,
        Some(PropertyValue::Int(samples)) if *samples > 0 => Some(*samples as u64),
        _ => {
            return Err(SimError::MissingInput(format!(
                "contact audio cue {cue}: invalid duration_samples"
            )));
        }
    };
    Ok(ContactPlayback { gain, duration_samples })
}

fn contact_occurrence(
    onset: &ContactOnset<'_>,
    cue: EventDefinitionId,
    kind: EventKind,
    at: Rational,
) -> EventOccurrenceId {
    let mut bytes = Vec::with_capacity(113);
    for id in [onset.sequence, onset.participant.0, onset.action.0, onset.marker.id, cue.0]
    {
        bytes.extend_from_slice(id.as_bytes());
    }
    bytes.push(if kind == EventKind::Cue { 0 } else { 1 });
    bytes.extend_from_slice(&at.num().to_le_bytes());
    bytes.extend_from_slice(&at.den().to_le_bytes());
    let hash = anim_core::domain_hash("anim_engine/contact_cue_v1", &bytes);
    EventOccurrenceId(uuid::Uuid::from_bytes(hash[..16].try_into().expect("16 bytes")))
}

/// Derive EventOccurrenceId from definition id + local sequence.
/// Domain: "anim_engine/event_occurrence_v1" ∥ EventDefinitionId ∥ u32 LE.
pub fn derive_event_occurrence_id(
    def_id: &EventDefinitionId,
    local_seq: u32,
) -> EventOccurrenceId {
    let mut buf: Vec<u8> = Vec::with_capacity(20);
    buf.extend_from_slice(def_id.0.as_bytes());
    buf.extend_from_slice(&local_seq.to_le_bytes());
    let digest = anim_core::domain_hash("anim_engine/event_occurrence_v1", &buf);
    EventOccurrenceId(uuid::Uuid::from_bytes(digest[..16].try_into().expect("16 bytes")))
}
