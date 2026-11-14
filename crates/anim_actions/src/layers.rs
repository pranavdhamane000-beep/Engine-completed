//! Layered clip sampling and the versioned pose mixer (spec §42).
//!
//! "For each leg, map local phase time to the bound animation clip through
//! clamp, loop, ping-pong or authored rate. Sample in fixed layer-slot
//! order. Weight and blend channels using a versioned pose mixer. Missing
//! clips fail before mutation."

use crate::types::{
    ActionClip, BlendMode, ClipKey, LayerRequirement, LoopMode, ResolvedParams,
};
use anim_core::Rational;
use std::collections::BTreeMap;

/// The pose mixer algorithm version.
///
/// Changing the blending or sampling rules is an algorithm version change.
pub const POSE_MIXER_VERSION: u32 = 1;

/// Map a local phase time into the clip's own time.
///
/// The authored rate converts action frames into clip frames; the loop mode
/// decides what happens past the end of the clip.
pub fn clip_time(clip: &ActionClip, local: Rational) -> Rational {
    let scaled = local.checked_mul(clip.rate).unwrap_or_else(|_| Rational::zero());
    let duration = clip.duration;
    if duration.num() == 0 {
        return Rational::zero();
    }
    match clip.loop_mode {
        LoopMode::Clamp => {
            if scaled > duration {
                duration
            } else if scaled < Rational::zero() {
                Rational::zero()
            } else {
                scaled
            }
        }
        LoopMode::Loop => {
            let mut t = scaled;
            while t >= duration {
                t = t.checked_sub(duration).unwrap_or_else(|_| Rational::zero());
            }
            while t < Rational::zero() {
                t = t.checked_add(duration).unwrap_or_else(|_| Rational::zero());
            }
            t
        }
        LoopMode::PingPong => {
            let period = duration
                .checked_mul(Rational::new(2, 1).unwrap_or_else(|_| Rational::zero()))
                .unwrap_or_else(|_| Rational::zero());
            let mut t = scaled;
            while t >= period {
                t = t.checked_sub(period).unwrap_or_else(|_| Rational::zero());
            }
            while t < Rational::zero() {
                t = t.checked_add(period).unwrap_or_else(|_| Rational::zero());
            }
            if t > duration {
                duration
                    .checked_mul(Rational::new(2, 1).unwrap_or_else(|_| Rational::zero()))
                    .and_then(|p| p.checked_sub(t))
                    .unwrap_or_else(|_| Rational::zero())
            } else {
                t
            }
        }
    }
}

/// Sample one channel of a clip at a time.
///
/// Outside the key range the value is HELD — the sampler never
/// extrapolates.
pub fn sample_channel(keys: &[ClipKey], time: Rational) -> f64 {
    match keys.split_first() {
        None => 0.0,
        Some((first, rest)) => {
            if time <= first.time {
                return first.value;
            }
            let last = rest.last().unwrap_or(first);
            if time >= last.time {
                return last.value;
            }
            // Find the bracketing pair.
            for pair in keys.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                if time >= a.time && time <= b.time {
                    let span =
                        b.time.checked_sub(a.time).unwrap_or_else(|_| Rational::zero());
                    if span.num() == 0 {
                        return a.value;
                    }
                    let offset =
                        time.checked_sub(a.time).unwrap_or_else(|_| Rational::zero());
                    let u = offset.to_f64() / span.to_f64();
                    return a.value + (b.value - a.value) * u;
                }
            }
            last.value
        }
    }
}

/// Sample every channel of a clip at a time.
pub fn sample_clip(clip: &ActionClip, time: Rational) -> BTreeMap<String, f64> {
    let t = clip_time(clip, time);
    clip.channels
        .iter()
        .map(|(name, keys)| (name.clone(), sample_channel(keys, t)))
        .collect()
}

/// Blend one layer value onto the accumulated pose.
pub fn blend_value(base: f64, layer: f64, weight: f64, mode: BlendMode) -> f64 {
    let w = weight.clamp(0.0, 1.0);
    match mode {
        BlendMode::Replace => base + (layer - base) * w,
        BlendMode::Add => base + layer * w,
    }
}

/// The weight of a layer (the parameter value, or 1 when the layer has
/// no weight parameter).
pub fn layer_weight(layer: &LayerRequirement, resolved: &ResolvedParams) -> f64 {
    match layer.weight_param {
        Some(id) => resolved.float(id).unwrap_or(1.0).clamp(0.0, 1.0),
        None => 1.0,
    }
}

/// The layers of a template in the fixed slot order.
///
/// The slot order is part of the contract: the same template always
/// samples its layers in the same order.
pub fn ordered_layers(layers: &[LayerRequirement]) -> Vec<&LayerRequirement> {
    let mut ordered: Vec<&LayerRequirement> = layers.iter().collect();
    ordered.sort_by_key(|l| l.slot);
    ordered
}
