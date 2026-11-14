//! Root motion generation (spec §42).
//!
//! "Integrate authored velocity/acceleration curves on canonical ticks. Use
//! checked integer/rational time and one fixed floating-point step per
//! tick. Emit sparse keys at direction, speed or phase boundaries, plus
//! contact points."
//!
//! The accumulation is a NAIVE ORDERED f64 summation. Changing the
//! summation technique is an algorithm version change.

use crate::types::{ActionPhase, RootKey, RootMotionLeg};
use anim_core::{FramePos, FrameRate, Rational};

/// The root-motion integration algorithm version.
pub const ROOT_MOTION_ALGORITHM_VERSION: u32 = 1;

/// Integrate the root-motion profile into sparse root keys.
///
/// The profile is per leg; the legs are traversed in phase order. The keys
/// are emitted at the phase boundaries, whenever the speed changes sign and
/// at the contact phases.
pub fn integrate(
    profile: &[RootMotionLeg],
    phases: &[ActionPhase],
    frame_rate: FrameRate,
    anchor: FramePos,
) -> Vec<RootKey> {
    let mut keys: Vec<RootKey> = Vec::new();
    if phases.is_empty() {
        return keys;
    }
    // The fixed step is one frame of the project grid, in seconds.
    let fps = frame_rate.num as f64 / frame_rate.den as f64;
    if fps <= 0.0 {
        return keys;
    }
    let dt = 1.0 / fps;

    let mut position = [0.0_f64, 0.0_f64];
    let mut velocity = [0.0_f64, 0.0_f64];
    let mut previous_sign = 0.0_f64;

    for phase in phases {
        let leg = profile
            .iter()
            .find(|p| p.leg == phase.leg)
            .copied()
            .unwrap_or(RootMotionLeg { leg: phase.leg, speed: 0.0, acceleration: 0.0 });
        // The leg starts at the profile speed.
        velocity[0] = leg.speed;
        velocity[1] = 0.0;
        let frames = phase.frames();
        for index in 0..frames {
            velocity[0] += leg.acceleration * dt;
            position[0] += velocity[0] * dt;
            position[1] += velocity[1] * dt;
            let sign = if velocity[0] > 0.0 {
                1.0
            } else if velocity[0] < 0.0 {
                -1.0
            } else {
                0.0
            };
            let boundary = index == 0 || index == frames - 1;
            let direction_change =
                sign != 0.0 && previous_sign != 0.0 && sign != previous_sign;
            let contact = matches!(
                phase.leg,
                crate::types::ActionPhaseLeg::Contact
                    | crate::types::ActionPhaseLeg::Settle
            );
            if boundary || direction_change || contact {
                let frame = phase.start.frame() + index;
                keys.push(RootKey { time: time_of(anchor, frame), position, velocity });
            }
            previous_sign = sign;
        }
    }
    keys
}

/// The exact time of a frame relative to the anchor.
fn time_of(anchor: FramePos, frame: i64) -> Rational {
    let offset = frame - anchor.frame();
    Rational::new(offset as i128, 1).unwrap_or_else(|_| Rational::zero())
}
