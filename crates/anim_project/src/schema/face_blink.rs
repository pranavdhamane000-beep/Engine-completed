//! Authored blink data and the deterministic blink generator (spec §41).
//!
//! The blink profile, the generated blink schedule and the generator itself
//! are SAVED PROJECT DATA: the command layer stores a generated schedule as
//! part of the transaction, so a redo never silently re-runs the generator
//! (spec §41: "Regeneration/import commands store the resulting cue list as
//! part of the transaction").
//!
//! The generator is pure and versioned: a versioned Philox stream keyed by
//! character ID and blink epoch.

use anim_core::{domain_hash, FramePos};
use serde::{Deserialize, Serialize};

/// The domain separator of the face blink stream. Changing it re-keys every
/// blink — a version bump, never an edit.
pub const BLINK_STREAM_DOMAIN: &str = "anim_engine/face_blink/v1";

/// Version of the blink stream derivation.
pub const BLINK_STREAM_VERSION: u32 = 1;

/// The kind of blink.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BlinkKind {
    /// A full blink.
    Full,
    /// A half blink.
    Half,
    /// A micro blink (a partial lid flick).
    Micro,
}

/// A single blink event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlinkEvent {
    /// The frame the blink starts on.
    pub start: FramePos,
    pub kind: BlinkKind,
    /// The maximum lid closure, 0..1.
    pub amplitude: f64,
    /// Frames spent closing the lids.
    pub close_frames: u32,
    /// Frames spent fully closed.
    pub hold_frames: u32,
    /// Frames spent opening the lids.
    pub open_frames: u32,
}

impl BlinkEvent {
    /// The total number of frames the blink occupies.
    pub fn total_frames(&self) -> u32 {
        self.close_frames + self.hold_frames + self.open_frames
    }

    /// The frame the blink ends on.
    pub fn end(&self) -> FramePos {
        FramePos::from_f64(self.start.to_f64() + self.total_frames() as f64)
    }

    /// The lid closure at a frame, 0..1.
    pub fn amount_at(&self, at: FramePos) -> f64 {
        let elapsed = at.to_f64() - self.start.to_f64();
        if elapsed < 0.0 {
            return 0.0;
        }
        let close = self.close_frames as f64;
        let hold = self.hold_frames as f64;
        let open = self.open_frames as f64;
        let raw = if close > 0.0 && elapsed < close {
            elapsed / close
        } else if elapsed < close + hold {
            1.0
        } else if open > 0.0 && elapsed < close + hold + open {
            1.0 - (elapsed - close - hold) / open
        } else {
            0.0
        };
        (raw.clamp(0.0, 1.0) * self.amplitude).clamp(0.0, 1.0)
    }
}

/// The authored blink profile (project data, never editor state).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BlinkProfile {
    /// The base number of frames between blinks.
    pub base_interval_frames: f64,
    /// The fractional jitter applied to the interval.
    pub interval_jitter: f64,
    /// Frames spent closing the lids.
    pub close_frames: u32,
    /// Frames spent fully closed.
    pub hold_frames: u32,
    /// Frames spent opening the lids.
    pub open_frames: u32,
    /// The delay before the first blink.
    pub first_delay_frames: u64,
}

impl Default for BlinkProfile {
    fn default() -> Self {
        Self {
            base_interval_frames: 96.0,
            interval_jitter: 0.35,
            close_frames: 2,
            hold_frames: 1,
            open_frames: 3,
            first_delay_frames: 48,
        }
    }
}

/// The Philox key of a character's blink stream.
///
/// The key is derived from the character id and the blink epoch, so two
/// characters (or two epochs of one character) never share a sequence.
pub fn blink_key(character_id: u64, epoch: u32) -> [u32; 2] {
    let mut buf = Vec::with_capacity(16);
    buf.extend_from_slice(&character_id.to_le_bytes());
    buf.extend_from_slice(&epoch.to_le_bytes());
    buf.extend_from_slice(&BLINK_STREAM_VERSION.to_le_bytes());
    let digest = domain_hash(BLINK_STREAM_DOMAIN, &buf);
    anim_core::philox::key_words(u64::from_le_bytes(
        digest[0..8].try_into().expect("slice"),
    ))
}

/// The signature of a blink stream — a mismatch forces a checkpoint replay.
pub fn blink_stream_signature(character_id: u64, epoch: u32) -> u64 {
    let words = blink_key(character_id, epoch);
    u64::from_le_bytes([
        words[0].to_le_bytes()[0],
        words[0].to_le_bytes()[1],
        words[0].to_le_bytes()[2],
        words[0].to_le_bytes()[3],
        words[1].to_le_bytes()[0],
        words[1].to_le_bytes()[1],
        words[1].to_le_bytes()[2],
        words[1].to_le_bytes()[3],
    ])
}

/// The checkpointed face stream position (spec §41 line 2429: "Only blink
/// scheduling has a stream position. Its seed, epoch and consumed draw count
/// are checkpointed. A seek restores those fields and replays forward").
///
/// Plain data, owned by `anim_project`, so BOTH the solver (`anim_character`)
/// and the simulation that checkpoints it (`anim_sim`) can name it without a
/// dependency edge between them (ADR-0030 D1). `BlinkEvent` and the signature
/// function are authored data in this module, so this struct reuses them
/// rather than mirroring them; the LOD tier crosses as its `u8` discriminant
/// because `FaceLod` is a solver type and the checkpoint stores a number.
///
/// `stream_signature` is `blink_stream_signature(character_id, epoch)`
/// captured at snapshot time; [`FaceStreamState::verify_blink_stream`]
/// recomputes it, which is what makes §41:2470's "Blink stream mismatch"
/// a DETECTABLE condition rather than a hope — a checkpoint whose epoch was
/// corrupted (or taken for another character) fails here BEFORE its weights
/// are trusted, and the holder responds by replaying forward from a position
/// it does trust.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceStreamState {
    /// Layout version of this block inside the checkpoint payload.
    pub version: u32,
    /// The character the blink stream is keyed to (Philox seed material).
    pub character_id: u64,
    /// The blink epoch — bumping it re-keys the whole sequence.
    pub epoch: u32,
    /// Blink events drawn from the stream so far.
    pub draws: u32,
    /// The blink in progress at the snapshot, if any.
    pub active: Option<BlinkEvent>,
    /// The rate multiplier applied to intervals.
    pub rate_multiplier: f64,
    /// The frame the next blink starts on.
    pub next_start: FramePos,
    /// The solver's LOD hysteresis input (0 = L0 … 3 = L3).
    pub lod: u8,
    /// `blink_stream_signature(character_id, epoch)` at snapshot time.
    pub stream_signature: u64,
}

impl FaceStreamState {
    pub const VERSION: u32 = 1;

    /// Recompute and compare the stream signature (§41:2470's detectable
    /// condition). `false` means this snapshot's key material disagrees with
    /// itself — it was corrupted or taken from another character/epoch — and
    /// the caller MUST NOT resume the stream from it.
    pub fn verify_blink_stream(&self) -> bool {
        blink_stream_signature(self.character_id, self.epoch) == self.stream_signature
    }
}

fn counter(draw: u32) -> [u32; 4] {
    [draw, 0, 0, 0]
}

fn draw_f32(character_id: u64, epoch: u32, draw: u32, lane: u8) -> f64 {
    let key = blink_key(character_id, epoch);
    anim_core::philox::philox_f32(counter(draw), key, lane) as f64
}

/// The number of frames between the previous blink and the next one.
pub fn interval_frames(
    character_id: u64,
    epoch: u32,
    draw: u32,
    profile: &BlinkProfile,
    rate_multiplier: f64,
) -> f64 {
    let jitter = draw_f32(character_id, epoch, draw, 0);
    let scaled = profile.base_interval_frames
        * (1.0 + profile.interval_jitter * (2.0 * jitter - 1.0));
    let rate = if rate_multiplier.is_finite() && rate_multiplier > 0.0 {
        rate_multiplier
    } else {
        1.0
    };
    (scaled / rate).max(1.0)
}

/// The blink event for a draw index, placed at a start frame.
pub fn blink_event(
    character_id: u64,
    epoch: u32,
    draw: u32,
    start: FramePos,
    profile: &BlinkProfile,
) -> BlinkEvent {
    let amplitude = (0.6 + 0.4 * draw_f32(character_id, epoch, draw, 1)).clamp(0.0, 1.0);
    let kind_draw = draw_f32(character_id, epoch, draw, 2);
    let kind = if kind_draw < 0.15 {
        BlinkKind::Micro
    } else if kind_draw < 0.35 {
        BlinkKind::Half
    } else {
        BlinkKind::Full
    };
    let scale = match kind {
        BlinkKind::Full => 1.0,
        BlinkKind::Half => 0.5,
        BlinkKind::Micro => 0.25,
    };
    BlinkEvent {
        start,
        kind,
        amplitude: amplitude * scale,
        close_frames: ((profile.close_frames as f64 * scale).round() as u32).max(1),
        hold_frames: profile.hold_frames,
        open_frames: ((profile.open_frames as f64 * scale).round() as u32).max(1),
    }
}

/// Regenerate a blink sequence from the epoch and draw count.
///
/// The result is identical for identical inputs — the sequence depends only
/// on `(character_id, epoch, profile)`.
pub fn regenerate_blinks(
    character_id: u64,
    epoch: u32,
    profile: &BlinkProfile,
    count: usize,
) -> Vec<BlinkEvent> {
    let mut out = Vec::with_capacity(count);
    let mut start = FramePos::from_f64(profile.first_delay_frames as f64);
    for index in 0..count as u32 {
        let event = blink_event(character_id, epoch, index, start, profile);
        out.push(event);
        start = FramePos::from_f64(
            start.to_f64() + interval_frames(character_id, epoch, index + 1, profile, 1.0),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blink_sequence_regenerates_exactly() {
        let p = BlinkProfile::default();
        let a = regenerate_blinks(42, 7, &p, 64);
        let b = regenerate_blinks(42, 7, &p, 64);
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        assert_ne!(a, regenerate_blinks(42, 8, &p, 64));
        assert_ne!(a, regenerate_blinks(43, 7, &p, 64));
    }

    #[test]
    fn the_stream_signature_detects_a_mismatch() {
        assert_ne!(blink_stream_signature(1, 1), blink_stream_signature(1, 2));
        assert_eq!(blink_stream_signature(1, 1), blink_stream_signature(1, 1));
    }

    #[test]
    fn the_blink_shape_is_a_close_hold_open_cycle() {
        let event = BlinkEvent {
            start: FramePos::from_f64(10.0),
            kind: BlinkKind::Full,
            amplitude: 1.0,
            close_frames: 2,
            hold_frames: 1,
            open_frames: 3,
        };
        assert!(event.amount_at(FramePos::from_f64(10.0)).abs() < 1e-12);
        assert!((event.amount_at(FramePos::from_f64(11.0)) - 0.5).abs() < 1e-12);
        assert!((event.amount_at(FramePos::from_f64(12.0)) - 1.0).abs() < 1e-12);
        assert!((event.amount_at(FramePos::from_f64(14.0)) - 2.0 / 3.0).abs() < 1e-12);
        assert!(event.amount_at(FramePos::from_f64(16.0)).abs() < 1e-12);
    }
}
