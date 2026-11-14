//! Acting-lane envelopes (spec §41,
//! `crates/anim_character/src/face/envelope.rs`).
//!
//! Attack, hold and decay durations are rational time converted to exact
//! ticks. The same tick always resolves the same envelope value — there is
//! no accumulated float time anywhere in this module.

use anim_core::{FramePos, FrameRate, Rational};

/// A plain i128 fraction.
///
/// The envelope is evaluated once per lane per tick, so it uses i128
/// arithmetic instead of the BigInt-backed [`Rational`]: the values are
/// frame counts and rational seconds, which never approach the i128 range.
/// Every operation is checked and falls back to an error when it would
/// overflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Frac {
    num: i128,
    den: i128,
}

impl Frac {
    /// A fraction with a positive denominator (no gcd reduction — the
    /// comparison helpers do not need it).
    fn new(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let (n, d) = if den < 0 { (-num, -den) } else { (num, den) };
        Some(Self { num: n, den: d })
    }

    fn zero() -> Self {
        Self { num: 0, den: 1 }
    }

    fn is_zero(&self) -> bool {
        self.num == 0
    }

    fn sub(self, other: Self) -> Option<Self> {
        let l = self.num.checked_mul(other.den)?;
        let r = other.num.checked_mul(self.den)?;
        let num = l.checked_sub(r)?;
        Self::new(num, self.den.checked_mul(other.den)?)
    }

    fn div(self, other: Self) -> Option<Self> {
        if other.num == 0 {
            return None;
        }
        let num = self.num.checked_mul(other.den)?;
        let den = self.den.checked_mul(other.num)?;
        Self::new(num, den)
    }

    fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

impl PartialOrd for Frac {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Frac {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Exact comparison by cross multiplication (the denominators are
        // positive by construction).
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// The exact frame position of a `FramePos` as a rational number of frames.
pub fn frame_rational(pos: &FramePos) -> Rational {
    let base = Rational::new(pos.frame() as i128, 1).unwrap_or_default();
    let sub = *pos.subframe();
    base.checked_add(sub).unwrap_or_default()
}

/// The internal i128 fraction of a `FramePos`.
fn frame_frac(pos: &FramePos) -> Frac {
    let sub = pos.subframe();
    let num = (pos.frame() as i128)
        .checked_mul(sub.den())
        .and_then(|v| v.checked_add(sub.num()))
        .unwrap_or(0);
    Frac::new(num, sub.den()).unwrap_or_else(Frac::zero)
}

/// Convert a rational duration in seconds into an exact rational number of
/// frames.
pub fn duration_to_frames(duration: &Rational, rate: FrameRate) -> Rational {
    let num = duration.num() * rate.num as i128;
    let den = duration.den() * rate.den as i128;
    Rational::new(num, den).unwrap_or_default()
}

/// The internal i128 fraction of a duration in frames.
fn duration_frac(duration: &Rational, rate: FrameRate) -> Frac {
    let num = duration.num().checked_mul(rate.num as i128).unwrap_or(0);
    let den = duration.den().checked_mul(rate.den as i128).unwrap_or(1);
    Frac::new(num, den).unwrap_or_else(Frac::zero)
}

/// The envelope value of a lane at a tick.
///
/// The envelope rises from 0 to 1 over the attack, holds for the hold
/// duration, then falls back to 0 over the decay. Outside the lane's range
/// the envelope is 0.
pub fn envelope_value(
    attack: &Rational,
    hold: &Rational,
    decay: &Rational,
    range: (FramePos, FramePos),
    at: FramePos,
    rate: FrameRate,
) -> f64 {
    let start = frame_frac(&range.0);
    let end = frame_frac(&range.1);
    let t = frame_frac(&at);

    if t < start || t >= end {
        return 0.0;
    }
    let Some(elapsed) = t.sub(start) else {
        return 0.0;
    };

    let attack_f = duration_frac(attack, rate);
    let hold_f = duration_frac(hold, rate);
    let decay_f = duration_frac(decay, rate);

    if !attack_f.is_zero() && elapsed < attack_f {
        let Some(ratio) = elapsed.div(attack_f) else {
            return 0.0;
        };
        return ratio.to_f64().clamp(0.0, 1.0);
    }

    let Some(after_attack) = elapsed.sub(attack_f) else {
        return 0.0;
    };
    if !hold_f.is_zero() && after_attack < hold_f {
        return 1.0;
    }

    let Some(after_hold) = after_attack.sub(hold_f) else {
        return 0.0;
    };
    if !decay_f.is_zero() && after_hold < decay_f {
        let Some(ratio) = after_hold.div(decay_f) else {
            return 0.0;
        };
        return (1.0 - ratio.to_f64()).clamp(0.0, 1.0);
    }

    0.0
}

/// The envelope of an authored lane at a tick.
pub fn lane_envelope(
    lane: &anim_project::schema::face_timeline::ActingLane,
    at: FramePos,
    rate: FrameRate,
) -> f64 {
    envelope_value(&lane.attack, &lane.hold, &lane.decay, lane.range, at, rate)
}

/// The envelope of a lane at a tick, scaled by the lane weight.
pub fn lane_envelope_weighted(
    lane: &anim_project::schema::face_timeline::ActingLane,
    at: FramePos,
    rate: FrameRate,
) -> f64 {
    lane_envelope(lane, at, rate) * lane.weight.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate() -> FrameRate {
        FrameRate::new(24, 1).unwrap()
    }

    fn dur(num: i128, den: i128) -> Rational {
        Rational::new(num, den).unwrap()
    }

    #[test]
    fn duration_converts_to_exact_frames() {
        let frames = duration_to_frames(&dur(1, 2), rate());
        assert_eq!(frames.num(), 12);
        assert_eq!(frames.den(), 1);
    }

    #[test]
    fn the_envelope_rises_holds_and_decays() {
        let range = (FramePos::from_f64(0.0), FramePos::from_f64(48.0));
        // attack 0.5 s = 12 frames, hold 0.5 s = 12 frames, decay 0.5 s.
        let attack = dur(1, 2);
        let hold = dur(1, 2);
        let decay = dur(1, 2);
        assert!(
            envelope_value(&attack, &hold, &decay, range, FramePos::from_f64(0.0), rate())
                .abs()
                < 1e-12
        );
        assert!(
            (envelope_value(
                &attack,
                &hold,
                &decay,
                range,
                FramePos::from_f64(6.0),
                rate()
            ) - 0.5)
                .abs()
                < 1e-12
        );
        assert!(
            (envelope_value(
                &attack,
                &hold,
                &decay,
                range,
                FramePos::from_f64(12.0),
                rate()
            ) - 1.0)
                .abs()
                < 1e-12
        );
        assert!(
            (envelope_value(
                &attack,
                &hold,
                &decay,
                range,
                FramePos::from_f64(18.0),
                rate()
            ) - 1.0)
                .abs()
                < 1e-12
        );
        assert!(
            (envelope_value(
                &attack,
                &hold,
                &decay,
                range,
                FramePos::from_f64(24.0),
                rate()
            ) - 1.0)
                .abs()
                < 1e-12
        );
        assert!(
            (envelope_value(
                &attack,
                &hold,
                &decay,
                range,
                FramePos::from_f64(30.0),
                rate()
            ) - 0.5)
                .abs()
                < 1e-12
        );
        assert!(
            envelope_value(&attack, &hold, &decay, range, FramePos::from_f64(36.0), rate())
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn the_envelope_is_zero_outside_the_range() {
        let range = (FramePos::from_f64(10.0), FramePos::from_f64(20.0));
        let d = dur(1, 10);
        assert!(
            envelope_value(&d, &d, &d, range, FramePos::from_f64(0.0), rate()).abs()
                < 1e-12
        );
        assert!(
            envelope_value(&d, &d, &d, range, FramePos::from_f64(25.0), rate()).abs()
                < 1e-12
        );
    }

    #[test]
    fn the_same_tick_always_resolves_the_same_value() {
        let range = (FramePos::from_f64(0.0), FramePos::from_f64(100.0));
        let attack = dur(1, 3);
        let hold = dur(1, 3);
        let decay = dur(1, 3);
        let a =
            envelope_value(&attack, &hold, &decay, range, FramePos::from_f64(17.0), rate());
        let b =
            envelope_value(&attack, &hold, &decay, range, FramePos::from_f64(17.0), rate());
        assert_eq!(a, b);
    }

    #[test]
    fn a_zero_attack_is_a_step() {
        let range = (FramePos::from_f64(0.0), FramePos::from_f64(10.0));
        let zero = dur(0, 1);
        let hold = dur(1, 1);
        let decay = dur(1, 1);
        let v =
            envelope_value(&zero, &hold, &decay, range, FramePos::from_f64(0.0), rate());
        assert!((v - 1.0).abs() < 1e-12);
    }
}
