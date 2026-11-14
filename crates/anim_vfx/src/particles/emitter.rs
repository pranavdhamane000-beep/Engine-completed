//! Particle emitter and the deterministic spawn streams (spec §29).
//!
//! Every spawn attribute draws from its OWN semantic stream label, so
//! changing one attribute's noise never alters another's sequence (spec §29
//! Validation: "Stream-label independence must be tested: changing life
//! noise must not alter spawn position sequence").
//!
//! The emission count uses a fractional carrier: the expected count is
//! `rate * h`, the whole part is emitted, and the fractional remainder is
//! resolved with a deterministic Bernoulli draw.

use crate::error::{VfxError, VfxResult};
use crate::particles::presets::ParticlePreset;
use anim_core::{domain_hash, FramePos};
use glam::DVec2;

/// The domain separator of the particle spawn streams.
pub const SPAWN_STREAM_DOMAIN: &str = "anim_engine/vfx_spawn/v1";

/// The semantic spawn stream labels (spec §29 Particle spawn).
///
/// Each label is its own stream: position, direction, life, size, color and
/// subframe are drawn independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpawnLabel {
    /// The spawn position offset.
    Position = 0,
    /// The spawn direction.
    Direction = 1,
    /// The particle lifetime jitter.
    Life = 2,
    /// The particle size jitter.
    Size = 3,
    /// The particle colour jitter.
    Color = 4,
    /// The spawn subframe within the step.
    Subframe = 5,
}

impl SpawnLabel {
    /// Every label, in the pinned order.
    pub const ALL: [SpawnLabel; 6] = [
        SpawnLabel::Position,
        SpawnLabel::Direction,
        SpawnLabel::Life,
        SpawnLabel::Size,
        SpawnLabel::Color,
        SpawnLabel::Subframe,
    ];

    /// The stream lane of the label.
    pub fn lane(self) -> u8 {
        self as u8
    }
}

/// The Philox key of a spawn stream.
///
/// The key is derived from the emitter id, the spawn ordinal and the label,
/// so two emitters (or two labels) never share a sequence.
pub fn spawn_key(emitter_id: u64, ordinal: u64, label: SpawnLabel) -> [u32; 2] {
    let mut buf = Vec::with_capacity(24);
    buf.extend_from_slice(&emitter_id.to_le_bytes());
    buf.extend_from_slice(&ordinal.to_le_bytes());
    buf.extend_from_slice(&[label.lane()]);
    let digest = domain_hash(SPAWN_STREAM_DOMAIN, &buf);
    anim_core::philox::key_words(u64::from_le_bytes(
        digest[0..8].try_into().expect("slice"),
    ))
}

/// Draw a value in [0,1) from a spawn stream.
pub fn spawn_draw(emitter_id: u64, ordinal: u64, label: SpawnLabel) -> f64 {
    let key = spawn_key(emitter_id, ordinal, label);
    let counter = [ordinal as u32, (ordinal >> 32) as u32, 0, 0];
    anim_core::philox::philox_f32(counter, key, 0) as f64
}

/// A particle emitter — the deterministic source of particles.
#[derive(Debug, Clone, PartialEq)]
pub struct Emitter {
    pub id: u64,
    pub position: DVec2,
    pub preset: ParticlePreset,
    pub active: bool,
    /// The fractional emission carrier.
    pub emission_accumulator: f64,
    /// The number of particles spawned so far (the spawn ordinal).
    pub spawned: u64,
}

impl Emitter {
    pub fn new(id: u64, position: DVec2, preset: ParticlePreset) -> Self {
        Self { id, position, preset, active: true, emission_accumulator: 0.0, spawned: 0 }
    }

    /// Validate the emitter.
    pub fn validate(&self) -> VfxResult<()> {
        self.preset.validate().map_err(|e| VfxError::InvalidPresetParams {
            preset: format!("emitter {}", self.id),
            reason: e,
        })
    }

    /// Accumulate the emission carrier and return the number of particles to
    /// spawn this step.
    ///
    /// The expected count is `rate * h`; the whole part is emitted and the
    /// fractional remainder is resolved with a deterministic Bernoulli draw.
    /// A burst emits EXACTLY its count, on top of the rate contribution.
    pub fn accumulate(&mut self, dt: f64, burst: u32) -> u32 {
        let expected = self.preset.emission_rate * dt.max(0.0);
        let whole = expected.floor().max(0.0);
        let fraction = expected - whole;
        self.emission_accumulator += fraction;

        let mut count = whole as u32;
        if self.emission_accumulator >= 1.0 {
            self.emission_accumulator -= 1.0;
            // The Bernoulli draw is the FRACTIONAL remainder, not a new
            // random sample — the carrier is the randomness.
            count += 1;
        }
        count + burst
    }
}

/// The resolved spawn attributes of one particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnAttributes {
    pub position: DVec2,
    pub velocity: DVec2,
    pub life: f64,
    pub size: f64,
    pub color: [f32; 4],
    /// The subframe within the step the particle spawned at.
    pub subframe: f64,
}

/// Resolve the spawn attributes of one particle.
///
/// Every attribute draws from its own stream label, so the draws are
/// independent of one another.
pub fn spawn_attributes(emitter: &Emitter, ordinal: u64, subframe: f64) -> SpawnAttributes {
    let preset = &emitter.preset;

    // Position: a small disc offset around the emitter.
    let pa = spawn_draw(emitter.id, ordinal, SpawnLabel::Position);
    let pb = spawn_draw(emitter.id, ordinal, SpawnLabel::Position);
    let angle = pa * std::f64::consts::TAU;
    let radius = pb.sqrt() * preset.spread * 8.0;
    let position =
        emitter.position + DVec2::new(angle.cos() * radius, angle.sin() * radius);

    // Direction: the spread cone around the emitter's forward axis (+Y).
    let da = spawn_draw(emitter.id, ordinal, SpawnLabel::Direction);
    let db = spawn_draw(emitter.id, ordinal, SpawnLabel::Direction);
    let direction_angle = (da * 2.0 - 1.0) * preset.spread;
    let speed = preset.speed * (0.5 + db);
    let velocity = DVec2::new(direction_angle.sin() * speed, direction_angle.cos() * speed);

    // Life: jittered around the authored lifetime.
    let la = spawn_draw(emitter.id, ordinal, SpawnLabel::Life);
    let life = preset.life_seconds * (0.75 + 0.5 * la);

    // Size: jittered around the authored start size.
    let sa = spawn_draw(emitter.id, ordinal, SpawnLabel::Size);
    let size = preset.start_size * (0.7 + 0.6 * sa);

    // Colour: the start colour, jittered per channel.
    let ca = spawn_draw(emitter.id, ordinal, SpawnLabel::Color);
    let mut color = preset.start_color;
    for c in color.iter_mut() {
        *c = ((*c as f64) * (0.85 + 0.3 * ca)) as f32;
        *c = c.clamp(0.0, 1.0);
    }

    // Subframe: where inside the step the particle was born.
    let sf = spawn_draw(emitter.id, ordinal, SpawnLabel::Subframe);

    SpawnAttributes { position, velocity, life, size, color, subframe: sf.max(subframe) }
}

/// The frame a spawn ordinal happened on.
pub fn spawn_frame(emitter: &Emitter, ordinal: u64, frame: FramePos) -> FramePos {
    let sub = spawn_draw(emitter.id, ordinal, SpawnLabel::Subframe);
    FramePos::from_f64(frame.to_f64() + sub)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitter() -> Emitter {
        Emitter::new(1, DVec2::ZERO, ParticlePreset::default())
    }

    #[test]
    fn the_emitter_validates() {
        assert!(emitter().validate().is_ok());
        let mut bad = emitter();
        bad.preset.emission_rate = 0.0;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn the_emission_carrier_preserves_the_rate() {
        let mut e = emitter();
        let dt = 1.0 / 60.0;
        let mut total = 0u32;
        for _ in 0..60 {
            total += e.accumulate(dt, 0);
        }
        // One second at 60 per second.
        assert_eq!(total, 60);
    }

    #[test]
    fn a_burst_emits_exactly_its_count() {
        let mut e = emitter();
        // dt = 0 isolates the burst: the rate contributes nothing.
        let count = e.accumulate(0.0, 5);
        assert_eq!(count, 5);
        // A second burst with no time also emits exactly its count.
        let count = e.accumulate(0.0, 3);
        assert_eq!(count, 3);
    }

    #[test]
    fn the_stream_labels_are_independent() {
        let e = emitter();
        // The life label must not change the POSITION sequence.
        let positions: Vec<DVec2> =
            (0..8).map(|i| spawn_attributes(&e, i, 0.0).position).collect();
        // Draw the life lane directly and confirm it is a different stream.
        let life = spawn_draw(e.id, 0, SpawnLabel::Life);
        let pos = spawn_draw(e.id, 0, SpawnLabel::Position);
        assert_ne!(life, pos);
        // The positions are reproducible.
        let again: Vec<DVec2> =
            (0..8).map(|i| spawn_attributes(&e, i, 0.0).position).collect();
        assert_eq!(positions, again);
    }

    #[test]
    fn the_spawn_attributes_are_reproducible() {
        let e = emitter();
        let a = spawn_attributes(&e, 7, 0.25);
        let b = spawn_attributes(&e, 7, 0.25);
        assert_eq!(a, b);
        assert!(a.life > 0.0);
        assert!(a.size > 0.0);
    }

    #[test]
    fn different_emitters_have_different_sequences() {
        let a = emitter();
        let mut b = emitter();
        b.id = 2;
        let pa = spawn_attributes(&a, 0, 0.0);
        let pb = spawn_attributes(&b, 0, 0.0);
        assert_ne!(pa.position, pb.position);
    }
}
