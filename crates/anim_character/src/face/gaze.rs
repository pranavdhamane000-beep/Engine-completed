//! Gaze: fixation, saccade, convergence and head-look requests (spec §41,
//! `crates/anim_character/src/face/gaze.rs`).
//!
//! The face solver never rotates the head. It publishes a
//! [`HeadLookRequest`] that WP12's neck mechanics consume.
//!
//! Gaze evaluation is a pure function of the authored fixation list, the
//! head state and the tick — there is no accumulated gaze state beyond the
//! published checkpoint.

use crate::face::error::{FaceError, FaceResult};
use anim_core::FramePos;
use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

pub use anim_project::schema::face_gaze::{GazeFixation, GazeTarget};

/// The maximum eye yaw, in radians (crossed eyes are clamped).
pub const MAX_EYE_YAW: f64 = std::f64::consts::FRAC_PI_4; // 45 degrees

/// The maximum eye pitch, in radians.
pub const MAX_EYE_PITCH: f64 = std::f64::consts::FRAC_PI_3; // 60 degrees

/// The default interpupillary distance, in millimetres.
pub const DEFAULT_IPD_MM: f64 = 64.0;

/// The default saccade speed, in radians per frame.
pub const DEFAULT_SACCADE_SPEED: f64 = 0.12;

/// The head-local position of an authored gaze target.
fn local_of(target: &GazeTarget) -> DVec3 {
    DVec3::new(target.local[0], target.local[1], target.local[2])
}

/// A saccade in progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saccade {
    pub start: FramePos,
    pub duration_frames: u32,
    /// The starting eye angles (yaw, pitch) in radians.
    pub from: DVec2,
    /// The target eye angles (yaw, pitch) in radians.
    pub to: DVec2,
}

impl Saccade {
    /// The interpolated eye angles at a frame.
    pub fn angles_at(&self, at: FramePos) -> DVec2 {
        let elapsed = at.to_f64() - self.start.to_f64();
        if elapsed <= 0.0 {
            return self.from;
        }
        let u = if self.duration_frames == 0 {
            1.0
        } else {
            (elapsed / self.duration_frames as f64).clamp(0.0, 1.0)
        };
        // Smoothstep keeps the saccade velocity continuous.
        let s = u * u * (3.0 - 2.0 * u);
        self.from + (self.to - self.from) * s
    }
}

/// The published gaze state (spec §41 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GazeState {
    pub fixation: Option<GazeFixation>,
    pub saccade: Option<Saccade>,
    pub convergence_mm: f64,
}

impl Default for GazeState {
    fn default() -> Self {
        Self { fixation: None, saccade: None, convergence_mm: 0.0 }
    }
}

/// A request for WP12 to turn the head (spec §41 Internal logic).
///
/// WP19 requests a head gaze direction; WP12 owns the actual head and neck
/// motion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeadLookRequest {
    /// The requested direction in world space.
    pub direction: DVec3,
    /// The largest angle the head may turn for this request.
    pub max_angle_rad: f64,
    /// The priority of the request.
    pub priority: u8,
}

/// The saccade duration for an angular distance.
///
/// The duration is quantized from the angular distance so that the same
/// distance always produces the same frame count.
pub fn saccade_duration_frames(
    angular_distance: f64,
    speed_rad_per_frame: f64,
    min_frames: u32,
    max_frames: u32,
    quantum: u32,
) -> u32 {
    let speed =
        if speed_rad_per_frame > 0.0 { speed_rad_per_frame } else { DEFAULT_SACCADE_SPEED };
    let raw = (angular_distance.abs() / speed).ceil().max(1.0);
    let quantum = quantum.max(1);
    let quantized = ((raw as u64).div_ceil(quantum as u64) * quantum as u64) as u32;
    quantized.clamp(min_frames.max(1), max_frames.max(min_frames.max(1)))
}

/// The eye angles (yaw, pitch) for a target, and the per-eye yaws.
///
/// The yaw of each eye is derived from the target position and the
/// interpupillary distance. Crossed-eye and extreme pitch values are
/// clamped.
pub fn eye_angles(target_local: DVec3, ipd_mm: f64) -> (f64, f64, f64) {
    let half = ipd_mm * 0.5;
    let left = (target_local.x + half).atan2(target_local.z);
    let right = (target_local.x - half).atan2(target_local.z);
    let horizontal =
        (target_local.x * target_local.x + target_local.z * target_local.z).sqrt();
    let pitch = target_local.y.atan2(horizontal);
    (
        left.clamp(-MAX_EYE_YAW, MAX_EYE_YAW),
        right.clamp(-MAX_EYE_YAW, MAX_EYE_YAW),
        pitch.clamp(-MAX_EYE_PITCH, MAX_EYE_PITCH),
    )
}

/// The vergence distance (convergence) of a target, in millimetres.
///
/// The convergence is the distance at which both eyes meet. A diverging
/// target (crossed eyes beyond the limit) converges at the clamped limit.
pub fn convergence_mm(target_local: DVec3, ipd_mm: f64) -> f64 {
    let (left, right, _) = eye_angles(target_local, ipd_mm);
    let angle = (left - right).abs();
    if angle <= 1e-9 {
        // Parallel gaze — no vergence point.
        return 0.0;
    }
    let half = angle * 0.5;
    let distance = ipd_mm / (2.0 * half.tan());
    if distance.is_finite() && distance > 0.0 {
        distance
    } else {
        f64::MAX
    }
}

/// The eye angles with the authored lead applied.
///
/// The eyes may lead the head rotation by an authored number of frames: the
/// target is rotated backwards by the head's angular velocity times the lead.
pub fn lead_adjusted_target(
    target_local: DVec3,
    head_angular_velocity: DVec3,
    lead_frames: u32,
) -> DVec3 {
    if lead_frames == 0 {
        return target_local;
    }
    let omega = head_angular_velocity;
    let angle = omega.length() * lead_frames as f64;
    if angle <= 0.0 {
        return target_local;
    }
    let rotation = DQuat::from_axis_angle(omega.normalize(), angle);
    rotation.inverse() * target_local
}

/// The world-space direction the head should turn toward.
pub fn head_look_direction(target_world: DVec3, head_pivot_world: DVec3) -> DVec3 {
    let d = target_world - head_pivot_world;
    if d.length_squared() <= f64::EPSILON {
        DVec3::Z
    } else {
        d.normalize()
    }
}

/// The angle between two directions, in radians.
pub fn angle_between(a: DVec3, b: DVec3) -> f64 {
    if a.length_squared() <= f64::EPSILON || b.length_squared() <= f64::EPSILON {
        return 0.0;
    }
    a.normalize().dot(b.normalize()).clamp(-1.0, 1.0).acos()
}

/// Evaluate the gaze state at a tick.
///
/// Returns the published gaze state and, when the target is far enough away
/// to warrant a head turn, a [`HeadLookRequest`] for WP12.
#[allow(clippy::too_many_arguments)]
pub fn eval_gaze(
    fixations: &[GazeFixation],
    at: FramePos,
    head_forward: DVec3,
    head_angular_velocity: DVec3,
    lead_frames: u32,
    ipd_mm: f64,
    head_pivot_world: DVec3,
    target_world: DVec3,
    head_look_threshold_rad: f64,
) -> (GazeState, Option<HeadLookRequest>) {
    let Some(fixation) = fixations.iter().find(|f| f.is_active(at)) else {
        return (GazeState::default(), None);
    };

    let led = lead_adjusted_target(
        local_of(&fixation.target),
        head_angular_velocity,
        lead_frames,
    );
    let (left, right, pitch) = eye_angles(led, ipd_mm);
    let yaw = (left + right) * 0.5;
    let to = DVec2::new(yaw, pitch);

    // The saccade starts at the onset of the fixation.
    let saccade = Saccade {
        start: fixation.onset,
        duration_frames: saccade_duration_frames(
            to.length(),
            DEFAULT_SACCADE_SPEED,
            1,
            60,
            1,
        ),
        from: DVec2::ZERO,
        to,
    };

    let state = GazeState {
        fixation: Some(*fixation),
        saccade: Some(saccade),
        convergence_mm: convergence_mm(led, ipd_mm),
    };

    // A large angular target produces a head-look request.
    let direction = head_look_direction(target_world, head_pivot_world);
    let angle = angle_between(head_forward, direction);
    let request = if angle > head_look_threshold_rad {
        Some(HeadLookRequest { direction, max_angle_rad: angle, priority: 1 })
    } else {
        None
    };

    (state, request)
}

/// Validate a fixation list.
pub fn validate_fixations(fixations: &[GazeFixation]) -> FaceResult<()> {
    for f in fixations {
        if !local_of(&f.target).is_finite() {
            return Err(FaceError::non_finite("gaze target"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saccade_duration_is_quantized() {
        let a = saccade_duration_frames(0.5, 0.1, 1, 60, 1);
        let b = saccade_duration_frames(0.5, 0.1, 1, 60, 1);
        assert_eq!(a, b);
        assert_eq!(a, 5);
        assert_eq!(saccade_duration_frames(0.01, 0.1, 1, 60, 1), 1);
        assert_eq!(saccade_duration_frames(100.0, 0.1, 1, 60, 1), 60);
    }

    #[test]
    fn a_zero_speed_uses_the_default() {
        let a = saccade_duration_frames(0.5, 0.0, 1, 60, 1);
        assert_eq!(a, saccade_duration_frames(0.5, DEFAULT_SACCADE_SPEED, 1, 60, 1));
    }

    #[test]
    fn the_eye_angles_follow_the_analytic_reference() {
        // A target straight ahead at 1000 mm: both eyes converge inward by
        // atan(ipd/2 / distance).
        let (l, r, p) = eye_angles(DVec3::new(0.0, 0.0, 1000.0), 64.0);
        let expected = (32.0_f64).atan2(1000.0);
        assert!((l - expected).abs() < 1e-12);
        assert!((r + expected).abs() < 1e-12);
        assert!(p.abs() < 1e-9);
        // A target to the right: the left eye yaws further right than the right.
        let (l, r, _) = eye_angles(DVec3::new(100.0, 0.0, 1000.0), 64.0);
        assert!(l > r);
    }

    #[test]
    fn crossed_eyes_are_clamped() {
        let (l, r, _) = eye_angles(DVec3::new(0.0, 0.0, -1000.0), 64.0);
        assert!(l <= MAX_EYE_YAW + 1e-12);
        assert!(r >= -MAX_EYE_YAW - 1e-12);
    }

    #[test]
    fn extreme_pitch_is_clamped() {
        let (_, _, p) = eye_angles(DVec3::new(0.0, 10_000.0, 1.0), 64.0);
        assert!(p <= MAX_EYE_PITCH + 1e-12);
    }

    #[test]
    fn convergence_matches_the_analytic_reference() {
        // A target at 1000 mm on the midline has a vergence distance of
        // exactly 1000 mm.
        let target = DVec3::new(0.0, 0.0, 1000.0);
        assert!((convergence_mm(target, 64.0) - 1000.0).abs() < 1e-3);

        // An off-axis target converges at ipd / (2 * tan(theta/2)).
        let off = DVec3::new(32.0, 0.0, 1000.0);
        let (l, r, _) = eye_angles(off, 64.0);
        let expected = 64.0 / (2.0 * ((l - r).abs() * 0.5).tan());
        assert!((convergence_mm(off, 64.0) - expected).abs() < 1e-6);
    }

    #[test]
    fn parallel_gaze_at_infinity_has_no_vergence_point() {
        assert!(convergence_mm(DVec3::new(0.0, 0.0, 1e12), 64.0).abs() < 1e-12);
    }

    #[test]
    fn the_eyes_lead_the_head_by_the_authored_frames() {
        // A head turning at 0.1 rad/frame with a 5 frame lead rotates the
        // target by 0.5 rad about the turn axis.
        let omega = DVec3::Y * 0.1;
        let target = DVec3::new(0.0, 0.0, 1000.0);
        let led = lead_adjusted_target(target, omega, 5);
        assert!((led.x + 1000.0 * 0.5f64.sin()).abs() < 1e-6);
        // The target's distance from the head is preserved by the rotation.
        assert!((led.length() - target.length()).abs() < 1e-9);
    }

    #[test]
    fn a_large_target_produces_a_head_look_request() {
        let fixations = vec![GazeFixation::new(
            GazeTarget::new([500.0, 0.0, 500.0], true),
            FramePos::from_f64(0.0),
            100,
        )];
        let (state, request) = eval_gaze(
            &fixations,
            FramePos::from_f64(10.0),
            DVec3::Z,
            DVec3::ZERO,
            0,
            64.0,
            DVec3::ZERO,
            DVec3::new(500.0, 0.0, 500.0),
            0.3,
        );
        assert!(state.fixation.is_some());
        assert!(request.is_some());
        assert!(request.unwrap().max_angle_rad > 0.3);
    }

    #[test]
    fn a_small_target_produces_no_head_look_request() {
        let fixations = vec![GazeFixation::new(
            GazeTarget::new([0.0, 0.0, 1000.0], true),
            FramePos::from_f64(0.0),
            100,
        )];
        let (_, request) = eval_gaze(
            &fixations,
            FramePos::from_f64(10.0),
            DVec3::Z,
            DVec3::ZERO,
            0,
            64.0,
            DVec3::ZERO,
            DVec3::new(0.0, 0.0, 1000.0),
            0.3,
        );
        assert!(request.is_none());
    }

    #[test]
    fn no_fixation_yields_an_empty_state() {
        let (state, request) = eval_gaze(
            &[],
            FramePos::from_f64(10.0),
            DVec3::Z,
            DVec3::ZERO,
            0,
            64.0,
            DVec3::ZERO,
            DVec3::Z,
            0.3,
        );
        assert!(state.fixation.is_none());
        assert!(request.is_none());
    }
}
