//! Camera track and keyframes (spec §27 Data structures).
//!
//! Canonical rational keyframe tracks with easing. Before the first key
//! use pre-extrapolation; after the last use post-extrapolation. For
//! interpolation, u=(t-t0)/(t1-t1) exactly, apply versioned easing.

use crate::FramePos;
use serde::{Deserialize, Serialize};

/// A single keyframe on a camera track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraKeyframe {
    pub time: crate::FramePos,
    pub position: glam::Vec3,
    pub rotation: glam::Quat,
    pub roll: f64,
    pub fov_vertical: crate::Rational,
    pub easing: Easing,
}

/// Easing function for track interpolation.
///
/// Canonical vocabulary is `anim_project::Easing` = {Linear, Smooth,
/// Step}; these authored names MAP onto it (ADR-0022 T2.c, user
/// decision "Canonical 3 + mapping") - see [`apply_easing`] for the
/// table. `EaseInOut` is the camera name for canonical `Smooth`;
/// `EaseIn`/`EaseOut` are camera-internal pure-power curves with no
/// canonical counterpart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Easing {
    #[default]
    Linear,
    Step,
    EaseIn,
    EaseOut,
    EaseInOut,
}

/// Apply the camera's versioned easing curve to progress `u` (clamped
/// to [0, 1] here; callers passing an already-clamped value are
/// unaffected).
///
/// EASING VOCABULARY MAPPING (ADR-0022 T2.c). The document-level
/// canonical set is `anim_project::Easing` {Linear, Smooth, Step} at EASE v1
/// (Smooth = `u*u*(3-2*u)` on the exact interval fraction; the curve itself is
/// the version - `anim_scene::properties` no longer carries a reader-less
/// version constant, ADR-0023). The camera file format carries three extra
/// authored names; they are NOT a second easing system:
///
/// | camera name | canonical status | function           |
/// |-------------|------------------|--------------------|
/// | Linear      | Linear           | u                  |
/// | Step        | Step             | hold preceding key |
/// | EaseInOut   | Smooth           | u²(3−2u)           |
/// | EaseIn      | camera-internal  | u²                 |
/// | EaseOut     | camera-internal  | 1−(1−u)²           |
///
/// Before this pass `EaseInOut` was the piecewise quadratic
/// `u < 0.5 ? 2u² : 1 − 2(1−u)²`, which is not the canonical Smooth:
/// at u = 1/4 the camera produced 0.125 while the scene-property
/// evaluator produced 0.15625 (measured red,
/// `tests/easing_reconciliation.rs`). It is now the same expression as
/// canonical EASE v1 - same operand order, so bit-exact agreement -
/// and `ARC_PAN_VERSION`/`CRANE_VERSION` are bumped to 2 because their
/// "versioned easing curve" changed for authored EaseInOut documents.
pub fn apply_easing(easing: Easing, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    match easing {
        Easing::Linear => u,
        Easing::Step => {
            if u < 1.0 {
                0.0
            } else {
                1.0
            }
        }
        Easing::EaseIn => u * u,
        Easing::EaseOut => 1.0 - (1.0 - u) * (1.0 - u),
        // Canonical Smooth (EASE v1): operand order identical to
        // anim_scene::properties::apply_easing_f64 so the two agree
        // bit-for-bit on the same fraction.
        Easing::EaseInOut => u * u * (3.0 - 2.0 * u),
    }
}

/// Camera track: sorted keyframes with extrapolation modes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraTrack {
    pub keys: Vec<CameraKeyframe>,
    pub pre_extrapolation: ExtrapolationMode,
    pub post_extrapolation: ExtrapolationMode,
}

/// Extrapolation mode for track ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtrapolationMode {
    Hold,
    Linear,
    Cycle,
}

/// Evaluate a camera track at a given FramePos.
/// Returns the interpolated parameters or None if the track is empty.
pub fn evaluate_track(track: &CameraTrack, at: crate::FramePos) -> Option<CameraKeyframe> {
    if track.keys.is_empty() {
        return None;
    }

    if let Ok(index) = track.keys.binary_search_by_key(&at, |key| key.time) {
        return track.keys.get(index).cloned();
    }

    // Before first key: pre-extrapolation
    if at < track.keys[0].time {
        return match track.pre_extrapolation {
            ExtrapolationMode::Hold => Some(track.keys[0].clone()),
            ExtrapolationMode::Linear => {
                if track.keys.len() < 2 {
                    Some(track.keys[0].clone())
                } else {
                    Some(extrapolate_linear(&track.keys[0], &track.keys[1], at))
                }
            }
            ExtrapolationMode::Cycle => {
                let cycle_len =
                    track.keys.last()?.time.to_f64() - track.keys[0].time.to_f64();
                if cycle_len == 0.0 {
                    Some(track.keys[0].clone())
                } else {
                    // rem_euclid, NOT `%`: before the first key the offset
                    // is NEGATIVE and Rust's `%` keeps the sign, landing
                    // target_time below keys[0] where interp_at finds no
                    // segment — the camera vanished before its first key
                    // (ADR-0022 T2.d item 16).
                    let offset =
                        (at.to_f64() - track.keys[0].time.to_f64()).rem_euclid(cycle_len);
                    let target_time =
                        FramePos::from_f64(track.keys[0].time.to_f64() + offset);
                    interp_at(track, target_time)
                }
            }
        };
    }

    // After last key: post-extrapolation
    if at > track.keys.last()?.time {
        return match track.post_extrapolation {
            ExtrapolationMode::Hold => Some(track.keys.last()?.clone()),
            ExtrapolationMode::Linear => {
                if track.keys.len() < 2 {
                    Some(track.keys.last()?.clone())
                } else {
                    let last = track.keys.last()?;
                    let prev = &track.keys[track.keys.len() - 2];
                    Some(extrapolate_linear(prev, last, at))
                }
            }
            ExtrapolationMode::Cycle => {
                let cycle_len =
                    track.keys.last()?.time.to_f64() - track.keys[0].time.to_f64();
                if cycle_len == 0.0 {
                    Some(track.keys[0].clone())
                } else {
                    let offset =
                        (at.to_f64() - track.keys[0].time.to_f64()).rem_euclid(cycle_len);
                    let target_time =
                        FramePos::from_f64(track.keys[0].time.to_f64() + offset);
                    interp_at(track, target_time)
                }
            }
        };
    }

    // Interpolation: find bracketing keys
    interp_at(track, at)
}

/// Interpolate between two bracketing keyframes at time `at`.
fn interp_at(track: &CameraTrack, at: crate::FramePos) -> Option<CameraKeyframe> {
    let next = track.keys.partition_point(|key| key.time < at);
    match (next.checked_sub(1).and_then(|i| track.keys.get(i)), track.keys.get(next)) {
        (Some(left), Some(right)) => Some(interpolate_camera_keys(left, right, at)),
        (_, Some(first)) => Some(first.clone()),
        _ => track.keys.last().cloned(),
    }
}

/// Sample one interval between strictly ordered camera keys.
pub fn interpolate_camera_keys(
    k0: &CameraKeyframe,
    k1: &CameraKeyframe,
    at: crate::FramePos,
) -> CameraKeyframe {
    if at <= k0.time {
        return k0.clone();
    }
    if at >= k1.time {
        return k1.clone();
    }
    let frame_delta = |end: crate::FramePos| {
        (i128::from(end.frame()) - i128::from(k0.time.frame())) as f64
            + (end.subframe().to_f64() - k0.time.subframe().to_f64())
    };
    let u = frame_delta(at) / frame_delta(k1.time);
    let eased = apply_easing(k0.easing, u);
    CameraKeyframe {
        time: at,
        position: k0.position.lerp(k1.position, eased as f32),
        rotation: k0.rotation.slerp(k1.rotation, eased as f32),
        roll: k0.roll + (k1.roll - k0.roll) * eased,
        fov_vertical: interpolate_rational(k0.fov_vertical, k1.fov_vertical, eased).clamp(
            k0.fov_vertical.min(k1.fov_vertical),
            k0.fov_vertical.max(k1.fov_vertical),
        ),
        easing: Easing::Linear,
    }
}

/// Linear extrapolation beyond the last segment.
fn extrapolate_linear(
    k0: &CameraKeyframe,
    k1: &CameraKeyframe,
    at: crate::FramePos,
) -> CameraKeyframe {
    let dt = k1.time.to_f64() - k0.time.to_f64();
    if dt == 0.0 {
        return k0.clone();
    }
    let u = (at.to_f64() - k0.time.to_f64()) / dt;
    let u_f64 = u;
    CameraKeyframe {
        time: at,
        position: k0.position + (k1.position - k0.position) * u_f64 as f32,
        rotation: k0.rotation.slerp(k1.rotation, u_f64 as f32),
        roll: k0.roll + (k1.roll - k0.roll) * u_f64,
        fov_vertical: interpolate_rational(k0.fov_vertical, k1.fov_vertical, u_f64),
        easing: Easing::Linear,
    }
}

/// Interpolate two Rationals by factor u.
fn interpolate_rational(a: crate::Rational, b: crate::Rational, u: f64) -> crate::Rational {
    let a_f = a.to_f64();
    let b_f = b.to_f64();
    let result = a_f + (b_f - a_f) * u;
    const PRECISION: i128 = 1_000_000;
    crate::Rational::new((result * PRECISION as f64).round() as i128, PRECISION)
        .unwrap_or(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FramePos;
    use anim_core::Rational;

    fn keyframe_at(t: i64) -> CameraKeyframe {
        CameraKeyframe {
            time: FramePos::new(t, Rational::zero()).unwrap(),
            position: glam::Vec3::new(t as f32, 0.0, 0.0),
            rotation: glam::Quat::IDENTITY,
            roll: 0.0,
            fov_vertical: Rational::new(45, 1).unwrap(),
            easing: Easing::Linear,
        }
    }

    #[test]
    fn evaluate_track_empty() {
        let track = CameraTrack {
            keys: Vec::new(),
            pre_extrapolation: ExtrapolationMode::Hold,
            post_extrapolation: ExtrapolationMode::Hold,
        };
        assert!(
            evaluate_track(&track, FramePos::new(0, Rational::zero()).unwrap()).is_none()
        );
    }

    #[test]
    fn evaluate_track_holds_before_first() {
        let track = CameraTrack {
            keys: vec![keyframe_at(10), keyframe_at(20)],
            pre_extrapolation: ExtrapolationMode::Hold,
            post_extrapolation: ExtrapolationMode::Hold,
        };
        let k =
            evaluate_track(&track, FramePos::new(0, Rational::zero()).unwrap()).unwrap();
        assert_eq!(k.position.x, 10.0);
    }

    #[test]
    fn evaluate_track_interpolates() {
        let track = CameraTrack {
            keys: vec![keyframe_at(0), keyframe_at(10)],
            pre_extrapolation: ExtrapolationMode::Hold,
            post_extrapolation: ExtrapolationMode::Hold,
        };
        // t=5 is halfway
        let k =
            evaluate_track(&track, FramePos::new(5, Rational::zero()).unwrap()).unwrap();
        assert!((k.position.x - 5.0).abs() < 1e-5);
    }

    #[test]
    fn evaluate_track_holds_after_last() {
        let track = CameraTrack {
            keys: vec![keyframe_at(0), keyframe_at(10)],
            pre_extrapolation: ExtrapolationMode::Hold,
            post_extrapolation: ExtrapolationMode::Hold,
        };
        let k =
            evaluate_track(&track, FramePos::new(100, Rational::zero()).unwrap()).unwrap();
        assert_eq!(k.position.x, 10.0);
    }
}
