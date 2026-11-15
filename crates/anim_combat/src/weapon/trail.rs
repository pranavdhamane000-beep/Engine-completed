//! Deterministic trail generation from weapon paths (spec §27 Algorithms).
//!
//! Samples weapon path across subframes using fixed ticks. Removes duplicate
//! points, computes deterministic width/opacity from quantized speed and
//! generates a stable draw packet. Trail points are simulation output data,
//! not editor gizmos.

use crate::types::{TrailDrawPacket, TrailPoint, WeaponId};
use anim_core::FramePos;

/// Convert FramePos to f64 seconds.
fn frame_pos_to_f64(fp: &FramePos) -> f64 {
    fp.frame() as f64 + fp.subframe().num() as f64 / fp.subframe().den() as f64
}

/// Sample a weapon trail from position samples.
///
/// Removes duplicate points and computes deterministic width/opacity.
pub fn sample_trail(
    weapon: WeaponId,
    samples: &[(glam::DVec2, FramePos)],
    spec: &crate::types::TrailSpec,
) -> TrailDrawPacket {
    if !spec.enabled || samples.is_empty() {
        return TrailDrawPacket::new(weapon, Vec::new());
    }

    let mut points: Vec<TrailPoint> = Vec::new();
    let mut last_pos: Option<glam::DVec2> = None;

    for (i, (pos, time)) in samples.iter().enumerate() {
        // Remove duplicate points (within epsilon)
        if let Some(last) = last_pos {
            if (pos - last).length() < 1e-6 {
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
            let dt = (frame_pos_to_f64(time) - frame_pos_to_f64(prev_time)).max(1.0 / 60.0);
            let speed = (pos - samples[i - 1].0).length() / dt;
            let quantized = (speed * 10.0).round() / 10.0;
            (spec.width * (1.0 + quantized * 0.1)).clamp(0.01, spec.width * 3.0)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TrailSpec;
    use anim_core::{FramePos, Rational};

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
