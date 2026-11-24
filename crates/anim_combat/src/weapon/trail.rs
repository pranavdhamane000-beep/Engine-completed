//! Deterministic trail generation from weapon paths (spec §27 Algorithms).
//!
//! Samples weapon path across subframes using fixed ticks. Removes duplicate
//! points, computes deterministic width/opacity from quantized speed and
//! generates a stable draw packet. Trail points are simulation output data,
//! not editor gizmos.

use crate::error::{CombatError, CombatResult};
use crate::types::TrailSpec;
use crate::types::{TrailDrawPacket, TrailPoint, WeaponId};
use anim_core::{FramePos, FrameRate, Rational};

/// XY samples within this distance are considered coincident.
pub const SAMPLE_EPSILON: f64 = 1e-6;

/// Sample a weapon trail from position samples.
///
/// Legacy width uses distance per frame and index-based fading. Production
/// scenes call `sample_trail_at_rate` for physical speed and age.
pub fn sample_trail(
    weapon: WeaponId,
    samples: &[(glam::DVec2, FramePos)],
    spec: &crate::types::TrailSpec,
) -> TrailDrawPacket {
    if !spec.enabled || !valid_width(spec.width) || samples.is_empty() {
        return TrailDrawPacket::new(weapon, Vec::new());
    }

    let mut points: Vec<TrailPoint> = Vec::new();
    let mut last_pos: Option<glam::DVec2> = None;

    for (i, (pos, time)) in samples.iter().enumerate() {
        // Remove duplicate points (within epsilon)
        if let Some(last) = last_pos {
            if (pos - last).length() < SAMPLE_EPSILON {
                continue;
            }
        }
        last_pos = Some(*pos);

        // Compute width based on speed (quantized)
        let width = if i > 0 {
            let prev_time = &samples[i - 1].1;
            // The 1/60 floor (item 24, disclosed-named-debt): at the
            // engine's canonical 24 fps every real sample dt (1/24) is
            // ABOVE the floor, so it only ever masks a zero span.
            // Making dt fully authored needs the project frame rate
            // plumbed into trail generation; recorded in ADR-0022.
            let dt = (time.to_f64() - prev_time.to_f64()).max(1.0 / 60.0);
            let speed = (pos - samples[i - 1].0).length() / dt;
            width_at_speed(spec.width, speed)
        } else {
            spec.width
        };

        // Opacity fades from head to tail
        let opacity = 1.0 - (i as f64 / samples.len().max(1) as f64) * spec.fade;
        let opacity = opacity.clamp(0.0, 1.0);

        points.push(TrailPoint::new(*pos, width, opacity, *time));
    }

    // Cap to max_points, keeping most recent
    if points.len() > spec.max_points {
        let offset = points.len() - spec.max_points;
        points.drain(..offset);
    }

    TrailDrawPacket::new(weapon, points)
}

fn width_at_speed(width: f64, speed: f64) -> f64 {
    // The width is capped at 3× once speed reaches 20 units/second.
    // Capping before quantization keeps the calculation bounded.
    let quantized = (speed.min(20.0) * 10.0).round() / 10.0;
    (width * (1.0 + quantized * 0.1)).clamp(width.min(0.01), width * 3.0)
}

fn validate_spec(spec: &TrailSpec) -> CombatResult<()> {
    if !valid_width(spec.width)
        || !spec.fade.is_finite()
        || spec.fade <= 0.0
        || !(2..=4096).contains(&spec.max_points)
    {
        return Err(CombatError::InvalidCombatSequence(
            "invalid trail width, fade or point limit".into(),
        ));
    }
    Ok(())
}

fn valid_width(width: f64) -> bool {
    width > 0.0 && (width * 3.0).is_finite()
}

/// Sample a replayable path at the project rate. Time intervals are exact
/// rational seconds until the speed and opacity calculation. Process samples
/// oldest to newest. Coincident samples never refresh the older sample.
pub fn sample_trail_at_rate(
    weapon: WeaponId,
    samples: &[(glam::DVec2, FramePos)],
    spec: &TrailSpec,
    rate: FrameRate,
    current: FramePos,
) -> CombatResult<TrailDrawPacket> {
    if !spec.enabled {
        return Ok(TrailDrawPacket::new(weapon, Vec::new()));
    }
    validate_spec(spec)?;
    let time_error =
        |e: anim_core::CoreError| CombatError::InvalidCombatSequence(e.to_string());
    let now = rate.time_of(current).map_err(time_error)?;
    let mut points: Vec<TrailPoint> = Vec::new();
    let mut previous_time = None;
    let mut previous_sample: Option<(glam::DVec2, Rational)> = None;
    for &(position, at) in samples {
        if !position.is_finite() || at > current || previous_time.is_some_and(|t| at <= t) {
            return Err(CombatError::InvalidCombatSequence("trail samples must be finite and strictly increasing through the current frame".into()));
        }
        previous_time = Some(at);
        let seconds = rate.time_of(at).map_err(time_error)?;
        let mut width = spec.width;
        if let Some((previous, time)) = previous_sample {
            let distance = (position - previous).length();
            if distance <= SAMPLE_EPSILON {
                continue;
            }
            let dt = seconds.checked_sub(time).map_err(time_error)?.to_f64();
            width = width_at_speed(spec.width, distance / dt);
        }
        previous_sample = Some((position, seconds));
        let age = now.checked_sub(seconds).map_err(time_error)?.to_f64();
        let opacity = (1.0 - age / spec.fade).clamp(0.0, 1.0);
        if opacity > 0.0 {
            points.push(TrailPoint::new(position, width, opacity, at));
        }
    }
    if points.len() > spec.max_points {
        points.drain(..points.len() - spec.max_points);
    }
    if let [first, second, ..] = points.as_mut_slice() {
        first.width = second.width;
    }
    Ok(TrailDrawPacket::new(weapon, points))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TrailSpec;
    use anim_core::{FramePos, Rational};

    #[test]
    fn production_width_agrees_at_two_fixed_tick_rates() {
        let rate = FrameRate::new(24, 1).unwrap();
        let spec = TrailSpec { width: 0.04, fade: 1.0, ..Default::default() };
        let sample = |ticks_per_frame: u32| {
            let count = 2 * ticks_per_frame;
            let path: Vec<_> = (0..=count)
                .map(|tick| {
                    let time = FramePos::new(
                        i64::from(tick / ticks_per_frame),
                        Rational::new(
                            i128::from(tick % ticks_per_frame),
                            i128::from(ticks_per_frame),
                        )
                        .unwrap(),
                    )
                    .unwrap();
                    let x = 6.0 * rate.time_of(time).unwrap().to_f64();
                    (glam::DVec2::new(x, 0.0), time)
                })
                .collect();
            sample_trail_at_rate(
                WeaponId::from_u128(1),
                &path,
                &spec,
                rate,
                test_frame_pos(2),
            )
            .unwrap()
        };
        let a = sample(2);
        let b = sample(4);
        let width = |packet: &TrailDrawPacket| packet.points.last().unwrap().width;
        assert!((width(&a) - 0.064).abs() < 1e-12);
        assert_eq!(width(&a).to_bits(), width(&b).to_bits());
        assert_eq!(b.points.last().unwrap().opacity, 1.0);
    }

    #[test]
    fn production_trail_rejects_reverse_time_and_ages_out() {
        let rate = FrameRate::new(24, 1).unwrap();
        let spec = TrailSpec { width: 0.001, fade: 0.10, ..Default::default() };
        let weapon = WeaponId::from_u128(1);
        let path =
            [(glam::DVec2::ZERO, test_frame_pos(0)), (glam::DVec2::X, test_frame_pos(1))];
        assert!(sample_trail_at_rate(
            weapon,
            &[path[1], path[0]],
            &spec,
            rate,
            test_frame_pos(1)
        )
        .is_err());
        let live =
            sample_trail_at_rate(weapon, &path, &spec, rate, test_frame_pos(1)).unwrap();
        assert_eq!(live.points.len(), 2);
        assert!(live.points.iter().all(|p| p.width <= 0.003));
        let expired =
            sample_trail_at_rate(weapon, &path, &spec, rate, test_frame_pos(4)).unwrap();
        assert!(expired.points.is_empty());
    }

    fn test_frame_pos(frame: i64) -> FramePos {
        FramePos::new(frame, Rational::zero()).unwrap()
    }

    #[test]
    fn sample_trail_disabled_returns_empty() {
        let spec = TrailSpec { enabled: false, ..Default::default() };
        let samples = vec![(glam::DVec2::ZERO, test_frame_pos(0))];
        let packet = sample_trail(crate::types::WeaponId::from_u128(1), &samples, &spec);
        assert!(packet.points.is_empty());
    }

    #[test]
    fn sample_trail_removes_duplicates() {
        let spec = TrailSpec::default();
        let samples = vec![
            (glam::DVec2::new(0.0, 0.0), test_frame_pos(0)),
            (glam::DVec2::new(0.0, 0.0), test_frame_pos(1)), // duplicate
            (glam::DVec2::new(1.0, 0.0), test_frame_pos(2)),
        ];
        let packet = sample_trail(crate::types::WeaponId::from_u128(1), &samples, &spec);
        assert_eq!(packet.points.len(), 2);
    }

    #[test]
    fn sample_trail_caps_to_max() {
        let spec = TrailSpec { max_points: 2, ..Default::default() };
        let samples = vec![
            (glam::DVec2::new(0.0, 0.0), test_frame_pos(0)),
            (glam::DVec2::new(1.0, 0.0), test_frame_pos(1)),
            (glam::DVec2::new(2.0, 0.0), test_frame_pos(2)),
        ];
        let packet = sample_trail(crate::types::WeaponId::from_u128(1), &samples, &spec);
        assert_eq!(packet.points.len(), 2);
    }
}
