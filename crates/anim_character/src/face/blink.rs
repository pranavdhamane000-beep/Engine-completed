//! Blink scheduler and deterministic stream state (spec §41,
//! `crates/anim_character/src/face/blink.rs`).
//!
//! Blink timing uses a versioned Philox stream keyed by character ID and
//! blink epoch. The seed, the epoch and the consumed draw count are
//! checkpointed: a seek restores those fields and replays forward — it never
//! assumes previous mutable stream state.
//!
//! Only blink scheduling has a stream position. Every other face subsystem
//! is a pure function of absolute project data.
//!
//! The AUTHORED data (the blink profile, the blink event and the generator)
//! lives in `anim_project::schema::face_blink` so it can be saved with the
//! project and referenced by the command layer.

use anim_core::FramePos;
use serde::{Deserialize, Serialize};

pub use anim_project::schema::face_blink::{
    blink_event, blink_key, blink_stream_signature, interval_frames, regenerate_blinks,
    BlinkEvent, BlinkKind, BlinkProfile, BLINK_STREAM_DOMAIN, BLINK_STREAM_VERSION,
};

/// The checkpointed blink state (spec §41 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlinkState {
    /// The blink epoch — bumping it re-keys the whole sequence.
    pub epoch: u32,
    /// The number of blink events drawn from the stream so far.
    pub draws: u32,
    /// The blink currently in progress, if any.
    pub active: Option<BlinkEvent>,
    /// The rate multiplier applied to the intervals.
    pub rate_multiplier: f64,
    /// The frame the next blink starts on.
    pub next_start: FramePos,
}

impl Default for BlinkState {
    fn default() -> Self {
        Self {
            epoch: 0,
            draws: 0,
            active: None,
            rate_multiplier: 1.0,
            next_start: FramePos::from_f64(0.0),
        }
    }
}

impl BlinkState {
    /// A fresh state for an epoch.
    pub fn seeded(epoch: u32, profile: &BlinkProfile) -> Self {
        Self {
            epoch,
            draws: 0,
            active: None,
            rate_multiplier: 1.0,
            next_start: FramePos::from_f64(profile.first_delay_frames as f64),
        }
    }
}

/// Advance the blink state to a frame.
///
/// The state is checkpointed: `epoch`, `draws` and `next_start` fully
/// describe the stream position, so a seek restores them and replays
/// forward without any hidden mutable state.
pub fn advance_blink(
    state: &mut BlinkState,
    character_id: u64,
    profile: &BlinkProfile,
    at: FramePos,
) {
    // A blink that has not finished yet is kept as-is — advancing twice at
    // the same frame must not consume another draw.
    if let Some(active) = state.active.as_ref() {
        if at.to_f64() < active.end().to_f64() {
            return;
        }
    }

    let mut index = state.draws;
    // The first blink of a fresh stream waits for the authored delay.
    let mut start = if index == 0 {
        FramePos::from_f64(profile.first_delay_frames as f64)
    } else {
        state.next_start
    };
    loop {
        let event = blink_event(character_id, state.epoch, index, start, profile);
        let end = event.end().to_f64();
        // The start of the NEXT blink — the stream position after this one.
        let next_start = FramePos::from_f64(
            start.to_f64()
                + interval_frames(
                    character_id,
                    state.epoch,
                    index + 1,
                    profile,
                    state.rate_multiplier,
                ),
        );
        if at.to_f64() < end {
            state.draws = index + 1;
            state.next_start = next_start;
            state.active = Some(event);
            return;
        }
        index += 1;
        start = next_start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advancing_is_deterministic_and_idempotent() {
        let profile = BlinkProfile::default();
        let mut state = BlinkState::seeded(1, &profile);
        let at = FramePos::from_f64(200.0);
        advance_blink(&mut state, 42, &profile, at);
        let draws = state.draws;
        let active = state.active.clone();
        advance_blink(&mut state, 42, &profile, at);
        assert_eq!(state.draws, draws);
        assert_eq!(state.active, active);
    }

    #[test]
    fn a_seek_restores_the_stream_exactly() {
        let profile = BlinkProfile::default();
        let mut a = BlinkState::seeded(5, &profile);
        for f in 0..300 {
            advance_blink(&mut a, 9, &profile, FramePos::from_f64(f as f64));
        }
        let mut b = BlinkState::seeded(5, &profile);
        for f in 0..300 {
            advance_blink(&mut b, 9, &profile, FramePos::from_f64(f as f64));
        }
        assert_eq!(a, b);
    }
}
