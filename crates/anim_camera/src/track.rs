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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Easing {
    #[default]
    Linear,
    Step,
    EaseIn,
    EaseOut,
    EaseInOut,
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

    // Before first key: pre-extrapolation
    if at.to_f64() <= track.keys[0].time.to_f64() {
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
    if at.to_f64() >= track.keys.last()?.time.to_f64() {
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
    // Find the segment containing `at`
    for i in 0..track.keys.len().saturating_sub(1) {
        let k0 = &track.keys[i];
        let k1 = &track.keys[i + 1];
        if at.to_f64() >= k0.time.to_f64() && at.to_f64() <= k1.time.to_f64() {
            let dt = k1.time.to_f64() - k0.time.to_f64();
            if dt == 0.0 {
                return Some(k0.clone());
            }
            let u = (at.to_f64() - k0.time.to_f64()) / dt;
            let u_f64 = u.clamp(0.0, 1.0);
            let u_eased = match k0.easing {
                Easing::Linear => u_f64,
                Easing::Step => {
                    if u_f64 < 1.0 {
                        0.0
                    } else {
                        1.0
                    }
                }
                Easing::EaseIn => u_f64 * u_f64,
                Easing::EaseOut => 1.0 - (1.0 - u_f64) * (1.0 - u_f64),
                Easing::EaseInOut => {
                    if u_f64 < 0.5 {
                        2.0 * u_f64 * u_f64
                    } else {
                        1.0 - (-2.0 * u_f64 + 2.0).powi(2) / 2.0
                    }
                }
            };
            return Some(CameraKeyframe {
                time: at,
                position: k0.position + (k1.position - k0.position) * u_eased as f32,
                rotation: k0.rotation.slerp(k1.rotation, u_eased as f32),
                roll: k0.roll + (k1.roll - k0.roll) * u_eased,
                fov_vertical: interpolate_rational(
                    k0.fov_vertical,
                    k1.fov_vertical,
                    u_eased,
                ),
                easing: Easing::Linear,
            });
        }
    }
    None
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
    crate::Rational::new(result as i128, 1).unwrap_or(a)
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
