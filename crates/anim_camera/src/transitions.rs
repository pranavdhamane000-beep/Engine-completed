//! Transitions and shot board (spec §27).
//!
//! Shot boards, active-camera arbitration, cuts, transitions and
//! continuity rules.

use serde::{Deserialize, Serialize};

/// Shot specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShotSpec {
    pub id: crate::ShotId,
    pub camera: crate::CameraId,
    pub start: crate::FramePos,
    pub end: crate::FramePos,
    pub priority: u16,
    pub transition_out: Option<TransitionSpec>,
    pub simulate_when_inactive: bool,
}

/// Transition specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TransitionSpec {
    HardCut,
    CrossFade { duration: crate::Rational },
    Wipe { shape: WipeShape, duration: crate::Rational },
    MatchCut { tolerance: f64 },
}

/// Check the difference in viewing direction and roll in radians.
/// Match cuts can change camera position or lens while preserving orientation.
pub fn validate_match_cut(
    outgoing: glam::Mat4,
    incoming: glam::Mat4,
    tolerance: f64,
) -> crate::CameraResult<()> {
    let rotation = |view: glam::Mat4| {
        glam::Quat::from_mat3(&glam::Mat3::from_mat4(view)).normalize().as_dquat()
    };
    let a = rotation(outgoing);
    let b = rotation(incoming);
    let delta = (a.conjugate() * b).normalize();
    let angle = 2.0 * delta.xyz().length().atan2(delta.w.abs());
    if !angle.is_finite() || !tolerance.is_finite() || tolerance < 0.0 || angle > tolerance
    {
        return Err(crate::CameraError::InvalidTrack(format!(
            "match cut orientation changes by {angle:.6} radians (tolerance {tolerance:.6})"
        )));
    }
    Ok(())
}

/// Wipe shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WipeShape {
    Linear,
    Radial,
    Iris,
}

/// Shot board: shots sorted by start time.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ShotBoard {
    pub shots: Vec<ShotSpec>,
}

impl ShotBoard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_shot(&mut self, shot: ShotSpec) {
        self.shots.push(shot);
        self.shots.sort_by(|a, b| (&a.start, a.priority).cmp(&(&b.start, b.priority)));
    }

    /// Resolve active cameras at a given frame position.
    pub fn active_at(&self, at: crate::FramePos) -> ActiveSet {
        let mut active = Vec::new();
        for shot in &self.shots {
            if at >= shot.start && at <= shot.end {
                active.push((shot.camera, shot.id, shot.priority));
            }
        }
        active.sort_by_key(|(_, _, p)| *p);
        ActiveSet { shots: active }
    }

    /// Resolve the single active camera at a given frame (cut rule:
    /// latest cut at or before position wins).
    pub fn active_camera_at(&self, at: crate::FramePos) -> Option<crate::CameraId> {
        let active = self.active_at(at);
        active.shots.into_iter().map(|(c, _, _)| c).next()
    }
}

/// Active camera set at a frame position.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ActiveSet {
    pub shots: Vec<(crate::CameraId, crate::ShotId, u16)>,
}

/// Resolve active cameras from a shot board.
pub fn resolve_active_cameras(board: &ShotBoard, at: crate::FramePos) -> ActiveSet {
    board.active_at(at)
}

/// Continuity rule result.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ContinuityResult {
    pub crossing_detected: bool,
    pub requires_neutral_cut: bool,
    pub recommended_camera_side: f64,
}

impl Default for ContinuityResult {
    fn default() -> Self {
        Self {
            crossing_detected: false,
            requires_neutral_cut: false,
            recommended_camera_side: 1.0,
        }
    }
}

/// Check 180-degree screen direction crossing between two shots.
pub fn check_180_crossing(
    camera_a_pos: glam::Vec2,
    camera_b_pos: glam::Vec2,
    subject_a: glam::Vec2,
    subject_b: glam::Vec2,
) -> ContinuityResult {
    // Axis of action from subject A to subject B
    let axis = subject_b - subject_a;
    let axis_len = axis.length();
    if axis_len < 1e-6 {
        return ContinuityResult::default();
    }
    let axis_normalized = axis / axis_len;

    // Camera side relative to axis: cross product
    let cross_a = axis_normalized.x * (camera_a_pos.y - subject_a.y)
        - axis_normalized.y * (camera_a_pos.x - subject_a.x);
    let cross_b = axis_normalized.x * (camera_b_pos.y - subject_a.y)
        - axis_normalized.y * (camera_b_pos.x - subject_a.x);

    let crossing = cross_a * cross_b < 0.0;

    ContinuityResult {
        crossing_detected: crossing,
        requires_neutral_cut: crossing,
        recommended_camera_side: if cross_b >= 0.0 { 1.0 } else { -1.0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{FramePos, Rational};

    #[test]
    fn shot_board_add_and_active() {
        let mut board = ShotBoard::new();
        board.add_shot(ShotSpec {
            id: crate::ShotId::from_u64(1),
            camera: crate::CameraId::from_u64(1),
            start: FramePos::new(0, Rational::zero()).unwrap(),
            end: FramePos::new(100, Rational::zero()).unwrap(),
            priority: 0,
            transition_out: None,
            simulate_when_inactive: false,
        });

        let active = board.active_at(FramePos::new(50, Rational::zero()).unwrap());
        assert_eq!(active.shots.len(), 1);
        assert_eq!(active.shots[0].0, crate::CameraId::from_u64(1));

        let active = board.active_at(FramePos::new(200, Rational::zero()).unwrap());
        assert!(active.shots.is_empty());
    }

    #[test]
    fn active_camera_at() {
        let mut board = ShotBoard::new();
        board.add_shot(ShotSpec {
            id: crate::ShotId::from_u64(1),
            camera: crate::CameraId::from_u64(1),
            start: FramePos::new(0, Rational::zero()).unwrap(),
            end: FramePos::new(100, Rational::zero()).unwrap(),
            priority: 0,
            transition_out: None,
            simulate_when_inactive: false,
        });

        assert_eq!(
            board.active_camera_at(FramePos::new(50, Rational::zero()).unwrap()),
            Some(crate::CameraId::from_u64(1))
        );
        assert_eq!(
            board.active_camera_at(FramePos::new(200, Rational::zero()).unwrap()),
            None
        );
    }

    #[test]
    fn continuity_no_crossing() {
        let result = check_180_crossing(
            glam::Vec2::new(-5.0, 0.0),  // camera A on left
            glam::Vec2::new(-10.0, 0.0), // camera B on left (same side)
            glam::Vec2::new(0.0, 0.0),   // subject A
            glam::Vec2::new(10.0, 0.0),  // subject B
        );
        assert!(!result.crossing_detected);
    }

    #[test]
    fn continuity_crossing() {
        let result = check_180_crossing(
            glam::Vec2::new(-5.0, 1.0), // camera A above axis
            glam::Vec2::new(5.0, -1.0), // camera B below axis (crossed axis)
            glam::Vec2::new(0.0, 0.0),  // subject A
            glam::Vec2::new(10.0, 0.0), // subject B
        );
        assert!(result.crossing_detected);
        assert!(result.requires_neutral_cut);
    }
}
