//! Speed lines (spec §29 Speed lines).
//!
//! Camera-facing radial quads around the subject's screen bounds. The
//! jitter comes from a Philox stream; the camera roll and field of view
//! come from the current evaluated camera state.

use anim_core::FramePos;
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// The domain separator of the speed-line jitter stream.
pub const SPEED_LINE_DOMAIN: &str = "anim_engine/vfx_speed_lines/v1";

/// The camera state the speed lines consume (WP15 view data).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedLineCamera {
    /// The subject's screen bounds (centre + half extents), in pixels.
    pub subject_center: DVec2,
    pub subject_half_extents: DVec2,
    /// The camera roll, in radians.
    pub roll: f64,
    /// The vertical field of view, in radians.
    pub fov: f64,
}

impl Default for SpeedLineCamera {
    fn default() -> Self {
        Self {
            subject_center: DVec2::ZERO,
            subject_half_extents: DVec2::new(100.0, 100.0),
            roll: 0.0,
            fov: 0.5,
        }
    }
}

/// Directional lines emphasizing motion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedLines {
    pub position: DVec2,
    pub direction: DVec2,
    pub count: u32,
    pub length: f64,
    pub frame: FramePos,
}

impl SpeedLines {
    pub fn new(
        position: DVec2,
        direction: DVec2,
        count: u32,
        length: f64,
        frame: FramePos,
    ) -> Self {
        Self { position, direction, count, length, frame }
    }

    /// The angles of the generated lines, in radians.
    ///
    /// The lines radiate around the subject's screen bounds and the jitter
    /// comes from a Philox stream, so the result is reproducible.
    pub fn line_angles(&self, camera: &SpeedLineCamera, ordinal: u64) -> Vec<f64> {
        let mut angles = Vec::with_capacity(self.count as usize);
        // The lines radiate around the subject, offset by the camera roll.
        let base = camera.roll;
        for i in 0..self.count {
            let t = if self.count <= 1 { 0.0 } else { i as f64 / (self.count - 1) as f64 };
            let jitter = speed_line_jitter(ordinal, i);
            // The angular spread widens with the field of view.
            let spread = camera.fov * 0.5;
            angles.push(base + (t * 2.0 - 1.0) * spread + jitter * 0.05);
        }
        angles
    }
}

/// The Philox jitter of one speed line.
pub fn speed_line_jitter(ordinal: u64, line: u32) -> f64 {
    let mut buf = Vec::with_capacity(16);
    buf.extend_from_slice(&ordinal.to_le_bytes());
    buf.extend_from_slice(&line.to_le_bytes());
    let digest = anim_core::domain_hash(SPEED_LINE_DOMAIN, &buf);
    let key = anim_core::philox::key_words(u64::from_le_bytes(
        digest[0..8].try_into().expect("slice"),
    ));
    let counter = [ordinal as u32, (ordinal >> 32) as u32, line, 0];
    anim_core::philox::philox_f32(counter, key, 0) as f64 * 2.0 - 1.0
}

/// The endpoints of one speed line, in screen space.
///
/// The line starts outside the subject's bounds and points INWARD — the
/// classic anime speed-line look.
pub fn line_endpoints(
    center: DVec2,
    half_extents: DVec2,
    angle: f64,
    length: f64,
) -> (DVec2, DVec2) {
    let dir = DVec2::new(angle.cos(), angle.sin());
    // Start on the ellipse around the subject, just outside it.
    let start = center + DVec2::new(dir.x * half_extents.x, dir.y * half_extents.y) * 1.25;
    let end = start - dir * length;
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_angles_are_reproducible() {
        let lines =
            SpeedLines::new(DVec2::ZERO, DVec2::X, 8, 40.0, FramePos::from_f64(3.0));
        let camera = SpeedLineCamera::default();
        let a = lines.line_angles(&camera, 0);
        let b = lines.line_angles(&camera, 0);
        assert_eq!(a, b);
        assert_eq!(a.len(), 8);
    }

    #[test]
    fn the_camera_roll_offsets_the_lines() {
        let lines =
            SpeedLines::new(DVec2::ZERO, DVec2::X, 4, 40.0, FramePos::from_f64(0.0));
        let flat = lines.line_angles(&SpeedLineCamera::default(), 0);
        let rolled = SpeedLineCamera { roll: 0.25, ..SpeedLineCamera::default() };
        let tilted = lines.line_angles(&rolled, 0);
        for (a, b) in flat.iter().zip(tilted.iter()) {
            assert!((b - a - 0.25).abs() < 1e-9);
        }
    }

    #[test]
    fn the_jitter_is_bounded() {
        for i in 0..64 {
            let j = speed_line_jitter(0, i);
            assert!((-1.0..=1.0).contains(&j));
        }
    }

    #[test]
    fn the_lines_point_inward() {
        let (start, end) = line_endpoints(DVec2::ZERO, DVec2::new(100.0, 100.0), 0.0, 40.0);
        assert!(start.x > end.x, "the line must point toward the subject");
    }
}
