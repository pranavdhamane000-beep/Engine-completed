//! Authored gaze data (spec §41).
//!
//! A gaze fixation is AUTHORED data: the target, the onset and the hold.
//! Context modifiers must be explicit project data, never editor state.
//!
//! The solver-side gaze state (fixation in progress, saccade, convergence)
//! lives in `anim_character::face::gaze` — it is derived, not authored.

use anim_core::FramePos;
use serde::{Deserialize, Serialize};

/// A gaze target expressed in head-local space.
///
/// `local` is the offset from the head pivot: +X right, +Y up, +Z forward.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GazeTarget {
    pub local: [f64; 3],
    /// Whether the target is seen by both eyes.
    pub binocular: bool,
}

impl GazeTarget {
    pub fn new(local: [f64; 3], binocular: bool) -> Self {
        Self { local, binocular }
    }
}

/// An authored gaze fixation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GazeFixation {
    pub target: GazeTarget,
    /// The frame the fixation begins on.
    pub onset: FramePos,
    /// How long the fixation is held, in frames.
    pub hold_frames: u32,
}

impl GazeFixation {
    pub fn new(target: GazeTarget, onset: FramePos, hold_frames: u32) -> Self {
        Self { target, onset, hold_frames }
    }

    /// Whether the fixation is active at a frame.
    pub fn is_active(&self, at: FramePos) -> bool {
        let t = at.to_f64();
        t >= self.onset.to_f64() && t < self.onset.to_f64() + self.hold_frames as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixation_is_active_over_its_hold() {
        let f = GazeFixation::new(
            GazeTarget::new([0.0, 0.0, 1000.0], true),
            FramePos::from_f64(10.0),
            30,
        );
        assert!(f.is_active(FramePos::from_f64(10.0)));
        assert!(f.is_active(FramePos::from_f64(39.0)));
        assert!(!f.is_active(FramePos::from_f64(40.0)));
        assert!(!f.is_active(FramePos::from_f64(9.0)));
    }

    #[test]
    fn the_target_round_trips_through_json() {
        let t = GazeTarget::new([1.0, 2.0, 3.0], false);
        let json = serde_json::to_string(&t).unwrap();
        let back: GazeTarget = serde_json::from_str(&json).unwrap();
        assert_eq!(t, back);
        assert_eq!(back.local, [1.0, 2.0, 3.0]);
    }
}
