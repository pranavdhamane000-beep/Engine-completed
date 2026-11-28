//! Canonical checkpoint encoding, capture, restore, hash-verify, and
//! CheckpointCache with cadence + capacity (spec §14.7, §14.10).
//!
//! Encoding is DETERMINISTIC and EXACT: all integers LE, all f32 as
//! raw bit patterns (u32 LE), all vectors sorted by stable ID, all
//! BigInts encoded as (sign_bit, magnitude_bytes_LE). Domain separators
//! are pinned here and in ADR-0009.

use crate::clock::SimTick;
use crate::error::{SimError, SimResult};
use crate::state::{
    FaceStreamState, Particle, SimState, Spring, SpringBody, SIM_ALGORITHM_VERSION,
};
use anim_assets::ContentHash;
use anim_core::domain_hash;
use std::collections::BTreeMap;

// Domain separator for checkpoint hashing is the literal
// "anim_sim/checkpoint_v1", used inline in encode_state_hash and
// verify/restore paths below (pinned; change = version bump).

/// A complete, self-contained checkpoint payload. All fields are canonical
/// and fully deterministically encoded. `hash` is the capture-time hash of
/// the canonical state encoding — verify_checkpoint recomputes from the
/// fields and compares, so ANY field corruption is detected.
#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    /// Absolute tick this checkpoint represents (the state AFTER step_once
    /// at this tick — i.e., state.tick points to the NEXT tick to execute).
    pub tick: SimTick,
    /// SIM_ALGORITHM_VERSION at capture time. Compared against the current
    /// value by [`restore_checkpoint`]; the hash cannot see it.
    pub algorithm_version: u32,
    /// SIMULATION_INPUT_VERSION at capture time (for cross-version
    /// detection). Compared against the current value by
    /// [`restore_checkpoint`]; the hash cannot see it.
    pub input_version: u32,
    /// Exact solver iteration count used.
    pub solver_iterations: u16,
    /// Capture-time canonical hash of the state encoding.
    pub hash: ContentHash,
    /// Sorted particles (by id asc).
    pub particles: Vec<Particle>,
    /// Sorted springs (by id asc).
    pub springs: Vec<Spring>,
    /// Sorted bodies (by NodeId asc).
    pub bodies: Vec<SpringBody>,
    /// Emission accumulators (NodeId -> exact Rational).
    pub emission: BTreeMap<anim_core::NodeId, anim_core::Rational>,
    /// Next generation per emitter.
    pub next_generation: BTreeMap<anim_core::NodeId, u32>,
    /// Next ordinal per emitter.
    pub next_ordinal: BTreeMap<anim_core::NodeId, u32>,
    /// Event cursor at capture.
    pub event_cursor: u64,
    /// Gravity at capture (f32 bit patterns).
    pub gravity: [u32; 3],
    /// The face stream position at capture (#29-R2); `None` for every
    /// pre-R2 and face-less drive, encoding ZERO payload bytes for it.
    pub face: Option<FaceStreamState>,
    /// Solved character frames at capture (task 07); `None` for no-rig
    /// documents, encoding ZERO payload bytes so legacy digests are unchanged.
    pub character: Option<Vec<crate::stages::character::CharacterFrame>>,
    pub combat: Option<crate::stages::combat::CombatFrame>,
}

/// Encode a SimState into the canonical byte sequence for hashing/checkpointing.
/// This is the EXACT payload that goes into the checkpoint (minus the envelope
/// fields tick/algorithm_version/input_version/solver_iterations which are
/// added by capture_checkpoint).
pub fn encode_state(state: &SimState) -> Vec<u8> {
    let mut buf = Vec::new();

    // particles: count (u32 LE) then each particle
    buf.extend_from_slice(&(state.particles.len() as u32).to_le_bytes());
    for p in &state.particles {
        // id (u128 LE)
        buf.extend_from_slice(&p.id.to_le_bytes());
        // emitter (NodeId = uuid -> u128 LE)
        buf.extend_from_slice(&p.emitter.0.as_u128().to_le_bytes());
        // generation (u32 LE)
        buf.extend_from_slice(&p.generation.to_le_bytes());
        // spawn_ordinal (u32 LE)
        buf.extend_from_slice(&p.spawn_ordinal.to_le_bytes());
        // position (3 f32 -> u32 LE each)
        for v in p.position {
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        // previous_position (3 f32)
        for v in p.previous_position {
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        // velocity (3 f32)
        for v in p.velocity {
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        // age_ticks (u64 LE)
        buf.extend_from_slice(&p.age_ticks.to_le_bytes());
        // lifetime_ticks (u64 LE)
        buf.extend_from_slice(&p.lifetime_ticks.to_le_bytes());
        // size (f32)
        buf.extend_from_slice(&p.size.to_bits().to_le_bytes());
        // rotation (f32)
        buf.extend_from_slice(&p.rotation.to_bits().to_le_bytes());
    }

    // springs: count then each
    buf.extend_from_slice(&(state.springs.len() as u32).to_le_bytes());
    for s in &state.springs {
        buf.extend_from_slice(&s.id.to_le_bytes());
        buf.extend_from_slice(&s.a.0.as_u128().to_le_bytes());
        buf.extend_from_slice(&s.b.0.as_u128().to_le_bytes());
        buf.extend_from_slice(&s.rest_length.to_bits().to_le_bytes());
        buf.extend_from_slice(&s.stiffness.to_bits().to_le_bytes());
    }

    // bodies: count then each
    buf.extend_from_slice(&(state.bodies.len() as u32).to_le_bytes());
    for b in &state.bodies {
        buf.extend_from_slice(&b.id.0.as_u128().to_le_bytes());
        for v in b.position {
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        for v in b.previous_position {
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        for v in b.velocity {
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        buf.extend_from_slice(&b.inverse_mass.to_bits().to_le_bytes());
        for v in b.force {
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
    }

    // emission: count then (node_id, rational)
    // Rational encoded as two i128 LE (num, den)
    buf.extend_from_slice(&(state.emission.len() as u32).to_le_bytes());
    for (node, rat) in &state.emission {
        buf.extend_from_slice(&node.0.as_u128().to_le_bytes());
        // numerator (i128 LE)
        buf.extend_from_slice(&rat.num().to_le_bytes());
        // denominator (i128 LE)
        buf.extend_from_slice(&rat.den().to_le_bytes());
    }

    // next_generation
    buf.extend_from_slice(&(state.next_generation.len() as u32).to_le_bytes());
    for (node, gen) in &state.next_generation {
        buf.extend_from_slice(&node.0.as_u128().to_le_bytes());
        buf.extend_from_slice(&gen.to_le_bytes());
    }

    // next_ordinal
    buf.extend_from_slice(&(state.next_ordinal.len() as u32).to_le_bytes());
    for (node, ord) in &state.next_ordinal {
        buf.extend_from_slice(&node.0.as_u128().to_le_bytes());
        buf.extend_from_slice(&ord.to_le_bytes());
    }

    // event_cursor
    buf.extend_from_slice(&state.event_cursor.to_le_bytes());

    // gravity (3 f32 -> u32)
    for v in state.gravity {
        buf.extend_from_slice(&v.to_bits().to_le_bytes());
    }

    // #29-R2 GATED APPEND (ADR-0032): the face-stream block exists ONLY when
    // this drive carries a face stream. Pre-R2 payloads end after gravity, so
    // for every face-less state the bytes — and with them the §20.7 pins and
    // the G4 seek-path digests — are unchanged. This is a RULE, not an
    // accident: an unconditional presence byte here would move every pinned
    // hash in the repo (the cross_process test is the canary that says so
    // within seconds). The 0xF1 marker labels the block for any future
    // reader; nothing decodes this stream today (verification RE-ENCODES from
    // typed fields), so there is no length discipline to satisfy — a fact
    // ADR-0032 records as the known limitation if Checkpoint is ever
    // persisted.
    if let Some(face) = &state.face {
        buf.push(0xF1);
        buf.extend_from_slice(&face.version.to_le_bytes());
        buf.extend_from_slice(&face.character_id.to_le_bytes());
        buf.extend_from_slice(&face.epoch.to_le_bytes());
        buf.extend_from_slice(&face.draws.to_le_bytes());
        buf.extend_from_slice(&face.rate_multiplier.to_bits().to_le_bytes());
        buf.extend_from_slice(&face.next_start.frame().to_le_bytes());
        buf.extend_from_slice(&face.next_start.subframe().num().to_le_bytes());
        buf.extend_from_slice(&face.next_start.subframe().den().to_le_bytes());
        buf.push(face.lod);
        match &face.active {
            None => buf.push(0),
            Some(ev) => {
                buf.push(1);
                buf.extend_from_slice(&ev.start.frame().to_le_bytes());
                buf.extend_from_slice(&ev.start.subframe().num().to_le_bytes());
                buf.extend_from_slice(&ev.start.subframe().den().to_le_bytes());
                let kind = match ev.kind {
                    anim_project::schema::face_blink::BlinkKind::Full => 0u8,
                    anim_project::schema::face_blink::BlinkKind::Half => 1,
                    anim_project::schema::face_blink::BlinkKind::Micro => 2,
                };
                buf.push(kind);
                buf.extend_from_slice(&ev.amplitude.to_bits().to_le_bytes());
                for v in [ev.close_frames, ev.hold_frames, ev.open_frames] {
                    buf.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        buf.extend_from_slice(&face.stream_signature.to_le_bytes());
    }

    // TASK 07 GATED APPEND: the character-frame block exists ONLY for
    // rig-bearing scenes. No-rig payloads end after the face block, so every
    // legacy G4 digest is unchanged. Marker 0xF2 labels the block for readers.
    // Each frame encodes: owner (u128 LE), counts + ordered IDs/floats.
    if let Some(frames) = &state.character {
        buf.push(0xF2);
        buf.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        for f in frames {
            buf.extend_from_slice(&f.owner.0.as_u128().to_le_bytes());
            // local_rotations: (u128 id, f64 rot, [f64;2] translation)
            buf.extend_from_slice(&(f.local_rotations.len() as u32).to_le_bytes());
            for (id, rot, tr) in &f.local_rotations {
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&rot.to_bits().to_le_bytes());
                buf.extend_from_slice(&tr[0].to_bits().to_le_bytes());
                buf.extend_from_slice(&tr[1].to_bits().to_le_bytes());
            }
            // world_translations
            buf.extend_from_slice(&(f.world_translations.len() as u32).to_le_bytes());
            for (id, tr) in &f.world_translations {
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&tr[0].to_bits().to_le_bytes());
                buf.extend_from_slice(&tr[1].to_bits().to_le_bytes());
            }
            // world_affines: (u128 id, [f64;6])
            buf.extend_from_slice(&(f.world_affines.len() as u32).to_le_bytes());
            for (id, a) in &f.world_affines {
                buf.extend_from_slice(&id.to_le_bytes());
                for v in a {
                    buf.extend_from_slice(&v.to_bits().to_le_bytes());
                }
            }
            // socket_translations
            buf.extend_from_slice(&(f.socket_translations.len() as u32).to_le_bytes());
            for (id, tr) in &f.socket_translations {
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&tr[0].to_bits().to_le_bytes());
                buf.extend_from_slice(&tr[1].to_bits().to_le_bytes());
            }
            // pins
            buf.extend_from_slice(&(f.pins.len() as u32).to_le_bytes());
            for (id, tr) in &f.pins {
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&tr[0].to_bits().to_le_bytes());
                buf.extend_from_slice(&tr[1].to_bits().to_le_bytes());
            }
            buf.extend_from_slice(&(f.diagnostic_count as u64).to_le_bytes());
        }
    }

    if state
        .character
        .as_ref()
        .is_some_and(|frames| frames.iter().any(|frame| frame.rig_id.is_some()))
    {
        buf.push(0xF4);
        let identified: Vec<_> = state
            .character
            .iter()
            .flatten()
            .filter_map(|frame| frame.rig_id.map(|rig| (frame.owner, rig)))
            .collect();
        buf.extend_from_slice(&(identified.len() as u32).to_le_bytes());
        for (owner, rig) in identified {
            buf.extend_from_slice(&owner.0.as_u128().to_le_bytes());
            buf.extend_from_slice(&rig.as_u128().to_le_bytes());
        }
    }

    if let Some(frame) = &state.combat {
        buf.push(0xF3);
        encode_combat(&mut buf, frame);
    }
    buf
}

fn encode_combat(buf: &mut Vec<u8>, frame: &crate::stages::combat::CombatFrame) {
    fn floats(buf: &mut Vec<u8>, values: &[f64]) {
        for value in values {
            buf.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    fn count(buf: &mut Vec<u8>, length: usize) {
        buf.extend_from_slice(&(length as u64).to_le_bytes());
    }
    count(buf, frame.props.len());
    for prop in &frame.props {
        buf.extend_from_slice(prop.weapon.as_bytes());
        buf.extend_from_slice(prop.entity.0.as_bytes());
        floats(buf, &prop.affine);
        floats(buf, &prop.tip);
        buf.push(u8::from(prop.attached));
        buf.push(u8::from(prop.trail_spec.is_some()));
        if let Some(spec) = prop.trail_spec {
            buf.push(u8::from(spec.enabled));
            floats(buf, &[spec.width, spec.fade]);
            count(buf, spec.max_points);
            buf.push(u8::from(spec.clear_on_detach));
            buf.push(u8::from(spec.break_distance.is_some()));
            if let Some(distance) = spec.break_distance {
                floats(buf, &[distance]);
            }
        }
        count(buf, prop.trail.len());
        for (tick, point) in &prop.trail {
            buf.extend_from_slice(&tick.0.to_le_bytes());
            floats(buf, point);
        }
    }
    count(buf, frame.participants.len());
    for (id, owner) in &frame.participants {
        buf.extend_from_slice(id.as_bytes());
        buf.extend_from_slice(owner.0.as_bytes());
    }
    for ids in [&frame.actions, &frame.contacts] {
        count(buf, ids.len());
        for id in ids {
            buf.extend_from_slice(id.as_bytes());
        }
    }
    count(buf, frame.reactions.len());
    for r in &frame.reactions {
        buf.extend_from_slice(r.contact.as_bytes());
        buf.extend_from_slice(r.participant.as_bytes());
        floats(buf, &[r.weight]);
        buf.push(u8::from(r.recovering));
    }
    count(buf, frame.penetrations.len());
    for p in &frame.penetrations {
        buf.extend_from_slice(p.contact.as_bytes());
        floats(buf, &[p.depth]);
        floats(buf, &p.direction);
    }
}

/// Canonical state hash for ad-hoc verification (spec §14.7).
pub fn encode_state_hash(state: &SimState) -> SimResult<ContentHash> {
    let payload = encode_state(state);
    let digest = domain_hash("anim_sim/checkpoint_v1", &payload);
    Ok(ContentHash(digest))
}

/// Capture a full checkpoint from the current state.
pub fn capture_checkpoint(state: &SimState) -> SimResult<Checkpoint> {
    let hash = encode_state_hash(state)?;
    Ok(Checkpoint {
        tick: state.tick,
        algorithm_version: SIM_ALGORITHM_VERSION,
        input_version: crate::events::SIMULATION_INPUT_VERSION,
        solver_iterations: state.solver_iterations,
        hash,
        particles: state.particles.clone(),
        springs: state.springs.clone(),
        bodies: state.bodies.clone(),
        emission: state.emission.clone(),
        next_generation: state.next_generation.clone(),
        next_ordinal: state.next_ordinal.clone(),
        event_cursor: state.event_cursor,
        gravity: state.gravity.map(|v| v.to_bits()),
        face: state.face.clone(),
        character: state.character.clone(),
        combat: state.combat.clone(),
    })
}

/// Verify a checkpoint's hash matches its payload (real corruption
/// detection: recomputes from the FIELDS and compares against the
/// capture-time hash stored IN the checkpoint).
pub fn verify_checkpoint(chk: &Checkpoint) -> SimResult<()> {
    // §41:2470 ("Blink stream mismatch forces checkpoint replay") lands
    // HERE, at the one gate every consumer already passes through —
    // restore, the cache, and seek's corrupted-suffix discards. A face
    // block whose signature disagrees with its own key material fails
    // BEFORE its state can be trusted; the holder then replays from a
    // position that does verify, which is what the sentence obliges.
    if let Some(face) = &chk.face {
        if !face.verify_blink_stream() {
            return Err(SimError::BlinkStreamMismatch {
                tick: chk.tick.0,
                epoch: face.epoch,
            });
        }
    }
    // Reconstruct a minimal SimState for hashing — the hash deliberately
    // EXCLUDES the clock (it is configuration, not evolving state; the
    // clock is revalidated from context at restore). Only the evolve-
    // able fields participate, exactly as in encode_state.
    let state = SimState {
        tick: chk.tick,
        clock: crate::clock::SimulationClock {
            frame_rate: anim_core::FrameRate::new(1, 1).unwrap(), // dummy; not in hash
            ticks_per_frame: 1,
            rate: anim_core::FrameRate::new(1, 1).unwrap(),
        },
        particles: chk.particles.clone(),
        springs: chk.springs.clone(),
        bodies: chk.bodies.clone(),
        emission: chk.emission.clone(),
        next_generation: chk.next_generation.clone(),
        next_ordinal: chk.next_ordinal.clone(),
        event_cursor: chk.event_cursor,
        solver_iterations: chk.solver_iterations,
        gravity: [
            f32::from_bits(chk.gravity[0]),
            f32::from_bits(chk.gravity[1]),
            f32::from_bits(chk.gravity[2]),
        ],
        face: chk.face.clone(),
        character: chk.character.clone(),
        combat: chk.combat.clone(),
    };
    let actual = encode_state_hash(&state)?;
    if chk.hash != actual {
        return Err(SimError::CheckpointHashMismatch(chk.tick.0));
    }
    Ok(())
}

/// The versions [`capture_checkpoint`] stamps, compared against the ones this
/// build compiles.
///
/// The envelope is EXCLUDED from the checkpoint hash by design (the hash
/// covers only the evolving state — see [`verify_checkpoint`]), so a stale
/// capture verifies cleanly and NOTHING else detects it. Without this
/// comparison the `SIMULATION_INPUT_VERSION` 1 → 2 bump in 85fea7b records a
/// version no reader consults, which is the guarantee that bump claimed.
fn check_checkpoint_versions(chk: &Checkpoint) -> SimResult<()> {
    let axes = [
        ("algorithm_version", chk.algorithm_version, SIM_ALGORITHM_VERSION),
        ("input_version", chk.input_version, crate::events::SIMULATION_INPUT_VERSION),
    ];
    for (field, found, expected) in axes {
        if found != expected {
            return Err(SimError::CheckpointVersionMismatch {
                tick: chk.tick.0,
                field,
                found,
                expected,
            });
        }
    }
    Ok(())
}

/// Restore state from a checkpoint. The clock is supplied by the caller (the
/// SimulationContext owns the canonical configuration; a checkpoint never
/// carries it). A capture from a different simulation version is refused
/// BEFORE its hash is trusted, so a stale checkpoint is reported as stale
/// rather than silently replayed under new semantics.
pub fn restore_checkpoint(
    chk: &Checkpoint,
    clock: crate::clock::SimulationClock,
) -> SimResult<SimState> {
    check_checkpoint_versions(chk)?;
    verify_checkpoint(chk)?;
    Ok(SimState {
        tick: chk.tick,
        clock,
        particles: chk.particles.clone(),
        springs: chk.springs.clone(),
        bodies: chk.bodies.clone(),
        emission: chk.emission.clone(),
        next_generation: chk.next_generation.clone(),
        next_ordinal: chk.next_ordinal.clone(),
        event_cursor: chk.event_cursor,
        solver_iterations: chk.solver_iterations,
        gravity: [
            f32::from_bits(chk.gravity[0]),
            f32::from_bits(chk.gravity[1]),
            f32::from_bits(chk.gravity[2]),
        ],
        face: chk.face.clone(),
        character: chk.character.clone(),
        combat: chk.combat.clone(),
    })
}

/// Checkpoint cache with cadence + capacity + eviction (spec §14.7).
#[derive(Debug)]
pub struct CheckpointCache {
    cadence_ticks: u64, // 0 = disabled
    capacity: usize,
    /// Sorted by tick asc; we keep the OLDEST when over capacity.
    entries: BTreeMap<i64, Checkpoint>,
}

impl CheckpointCache {
    pub fn new(cadence_ticks: u64, capacity: usize) -> Self {
        Self { cadence_ticks, capacity: capacity.max(1), entries: BTreeMap::new() }
    }

    /// Should we capture a checkpoint at this tick?
    pub fn should_capture(&self, tick: SimTick) -> bool {
        if self.cadence_ticks == 0 {
            return false;
        }
        tick.0 % self.cadence_ticks as i64 == 0
    }

    /// Insert a checkpoint; evict oldest if over capacity.
    pub fn insert(&mut self, tick: SimTick, checkpoint: Checkpoint) {
        self.entries.insert(tick.0, checkpoint);
        if self.entries.len() > self.capacity {
            // Remove oldest (first key)
            if let Some(first_key) = self.entries.keys().next().copied() {
                self.entries.remove(&first_key);
            }
        }
    }

    /// Get the latest checkpoint at or before target tick.
    pub fn get_latest(&self, target: SimTick) -> Option<&Checkpoint> {
        self.entries.range(..=target.0).next_back().map(|(_, v)| v)
    }

    /// Remove ALL entries at or after `from_tick` (a corrupted checkpoint
    /// invalidates itself AND everything newer — verify walks newest→oldest
    /// and discards the corrupted suffix). Returns how many were removed.
    pub fn remove_before_strict(&mut self, from_tick: i64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|&k, _| k < from_tick);
        before - self.entries.len()
    }

    /// Remove all entries beyond the new latest tick (for truncation on replay).
    pub fn truncate_after(&mut self, tick: SimTick) {
        self.entries.retain(|&k, _| k <= tick.0);
    }

    /// Iterate all checkpoints in tick order.
    pub fn iter(&self) -> impl Iterator<Item = (&i64, &Checkpoint)> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
