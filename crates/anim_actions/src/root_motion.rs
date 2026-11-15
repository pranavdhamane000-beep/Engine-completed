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
///
/// VERSION 2 (ADR-0022 T2.f item 11) fixes the unit contract:
/// * `RootKey.time` is EXACT RATIONAL SECONDS (frames converted
///   through the frame rate once, at the stamp), not frame counts
///   wearing a seconds type while the integration ran in seconds;
/// * the profile binds POSITIONALLY to the phase list, validated
///   against each phase's leg kind — repeated phase kinds get their
///   OWN entries (version 1's find-by-kind reused the first entry for
///   every repeat and silently integrated unmatched phases at speed
///   0.0);
/// * a zero frame rate is a typed refusal, not an empty Vec.
///
/// Bakes carry this number (`BakeRecord.root_motion_version`, T2.a):
/// records stamped 1 were produced by the mixed-unit integrator and
/// can be found and rebaked.
pub const ROOT_MOTION_ALGORITHM_VERSION: u32 = 2;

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
) -> crate::error::ActionResult<Vec<RootKey>> {
    let mut keys: Vec<RootKey> = Vec::new();
    if frame_rate.num == 0 || frame_rate.den == 0 {
        // Version 1 returned an EMPTY Vec here: the bake "succeeded"
        // with no root motion, hiding an unusable document.
        return Err(crate::error::ActionError::InvalidTemplate(format!(
            "root motion needs a positive frame rate, got {frame_rate:?}"
        )));
    }
    if profile.len() != phases.len() {
        // Positional binding (version 2) makes the profile and the
        // phase list exact-length contracts; the silent speed-0
        // fallback leg is gone.
        return Err(crate::error::ActionError::InvalidTemplate(format!(
            "root-motion profile binds positionally to phases: {} profile entries              for {} phases",
            profile.len(),
            phases.len()
        )));
    }
    if phases.is_empty() {
        return Ok(keys);
    }
    // The fixed step is one frame of the project grid, in seconds.
    let dt = frame_rate.den as f64 / frame_rate.num as f64;

    let mut position = [0.0_f64, 0.0_f64];
    let mut velocity = [0.0_f64, 0.0_f64];
    let mut previous_sign = 0.0_f64;

    for (phase, leg) in phases.iter().zip(profile) {
        // Positional binding, KIND-VALIDATED: the leg field stays
        // meaningful (a profile entry in the wrong slot is a typed
        // refusal, not a silent cross-wire).
        if leg.leg != phase.leg {
            return Err(crate::error::ActionError::InvalidTemplate(format!(
                "root-motion profile entry at slot {} declares {:?} but that phase is {:?}",
                keys_debug_index(phases, phase),
                leg.leg,
                phase.leg
            )));
        }
        let leg = *leg;
        // The leg starts at the profile speed. The 1-D contract
        // (version 2, disclosed): speed/acceleration act ALONG the
        // phase axis; velocity[1] is always 0.0 (RootKey.velocity
        // stays two-wide for document compatibility).
        velocity[0] = leg.speed;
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
                keys.push(RootKey {
                    time: key_time(anchor, frame, frame_rate)?,
                    position,
                    velocity,
                });
            }
            previous_sign = sign;
        }
    }
    Ok(keys)
}

/// The exact time of a frame relative to the anchor, in SECONDS:
/// offset frames x (den/num) kept as one exact rational (version 1
/// stamped the raw frame count into the seconds field).
fn key_time(
    anchor: FramePos,
    frame: i64,
    frame_rate: FrameRate,
) -> crate::error::ActionResult<Rational> {
    let offset = (frame - anchor.frame()) as i128;
    Rational::new(offset * frame_rate.den as i128, frame_rate.num as i128).map_err(|e| {
        crate::error::ActionError::InvalidTemplate(format!(
            "root key time overflow at frame offset {offset}: {e}"
        ))
    })
}

/// Index helper for the positional-mismatch diagnostic (first phase
/// with this identity, which is the slot the author should see).
fn keys_debug_index(phases: &[ActionPhase], phase: &ActionPhase) -> usize {
    phases.iter().position(|p| p.leg == phase.leg && p.start == phase.start).unwrap_or(0)
}
