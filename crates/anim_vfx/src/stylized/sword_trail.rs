//! Sword trail (spec §29 Sword trail).
//!
//! A ring buffer of weapon-tip positions keyed to the tick. The ribbon width
//! comes from the quantized speed and the points below the degenerate
//! epsilon are merged.

use anim_core::FramePos;
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// Points closer together than this are merged (the degenerate epsilon).
pub const DEGENERATE_EPSILON: f64 = 1e-4;

/// The quantization step of the ribbon width, in world units.
pub const WIDTH_QUANTUM: f64 = 0.25;

/// The maximum number of points the ring buffer keeps.
pub const MAX_TRAIL_POINTS: usize = 64;

/// A weapon-tip ribbon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwordTrail {
    pub points: Vec<DVec2>,
    pub widths: Vec<f64>,
    pub opacities: Vec<f64>,
    pub frame: FramePos,
}

impl SwordTrail {
    pub fn new(
        points: Vec<DVec2>,
        widths: Vec<f64>,
        opacities: Vec<f64>,
        frame: FramePos,
    ) -> Self {
        Self { points, widths, opacities, frame }
    }

    /// An empty trail.
    pub fn empty(frame: FramePos) -> Self {
        Self { points: Vec::new(), widths: Vec::new(), opacities: Vec::new(), frame }
    }

    /// Push a weapon-tip position into the ring buffer.
    ///
    /// The point is merged into the previous one when it is closer than the
    /// degenerate epsilon. The buffer keeps at most `MAX_TRAIL_POINTS`
    /// points; the oldest is dropped.
    pub fn push(&mut self, position: DVec2, speed: f64, opacity: f64, frame: FramePos) {
        if let Some(last) = self.points.last() {
            if last.distance(position) < DEGENERATE_EPSILON {
                return;
            }
        }
        // The ribbon width comes from the QUANTIZED speed.
        let width = (speed / WIDTH_QUANTUM).floor() * WIDTH_QUANTUM;
        self.points.push(position);
        self.widths.push(width);
        self.opacities.push(opacity.clamp(0.0, 1.0));
        self.frame = frame;
        if self.points.len() > MAX_TRAIL_POINTS {
            let excess = self.points.len() - MAX_TRAIL_POINTS;
            self.points.drain(0..excess);
            self.widths.drain(0..excess);
            self.opacities.drain(0..excess);
        }
    }

    /// The number of ribbon segments.
    pub fn segment_count(&self) -> usize {
        self.points.len().saturating_sub(1)
    }

    /// The vertices of the ribbon, two per point.
    ///
    /// The ribbon is built in the point order, so the vertex buffer is
    /// reproducible for identical state.
    pub fn ribbon_vertices(&self) -> Vec<(DVec2, DVec2)> {
        let mut out = Vec::with_capacity(self.points.len() * 2);
        for (i, point) in self.points.iter().enumerate() {
            // The perpendicular of the segment direction.
            let next = self.points.get(i + 1).copied().unwrap_or(*point);
            let prev = self.points.get(i.wrapping_sub(1)).copied().unwrap_or(*point);
            let dir = next - prev;
            let normal = if dir.length_squared() > f64::EPSILON {
                DVec2::new(-dir.y, dir.x).normalize()
            } else {
                DVec2::Y
            };
            let half = self.widths.get(i).copied().unwrap_or(0.0) * 0.5;
            out.push((*point - normal * half, *point + normal * half));
        }
        out
    }
}

/// The ring buffer of weapon-tip positions keyed to the tick.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SwordTrailBuffer {
    points: Vec<DVec2>,
    widths: Vec<f64>,
    opacities: Vec<f64>,
    last_tick: Option<FramePos>,
}

impl SwordTrailBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a weapon-tip position at a tick.
    pub fn record(&mut self, position: DVec2, speed: f64, opacity: f64, at: FramePos) {
        if let Some(last) = self.last_tick {
            if at <= last {
                // The positions are keyed to the tick: a repeat or a
                // backwards tick does not extend the ribbon.
                return;
            }
        }
        let mut trail = SwordTrail {
            points: self.points.clone(),
            widths: self.widths.clone(),
            opacities: self.opacities.clone(),
            frame: at,
        };
        trail.push(position, speed, opacity, at);
        self.points = trail.points;
        self.widths = trail.widths;
        self.opacities = trail.opacities;
        self.last_tick = Some(at);
    }

    /// The current trail.
    pub fn trail(&self) -> SwordTrail {
        SwordTrail {
            points: self.points.clone(),
            widths: self.widths.clone(),
            opacities: self.opacities.clone(),
            frame: self.last_tick.unwrap_or_else(|| FramePos::from_f64(0.0)),
        }
    }

    /// The number of recorded points.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degenerate_points_are_merged() {
        let mut trail = SwordTrail::empty(FramePos::from_f64(0.0));
        trail.push(DVec2::ZERO, 10.0, 1.0, FramePos::from_f64(0.0));
        trail.push(DVec2::new(1e-6, 0.0), 10.0, 1.0, FramePos::from_f64(1.0));
        assert_eq!(trail.points.len(), 1);
    }

    #[test]
    fn the_width_is_quantized() {
        let mut trail = SwordTrail::empty(FramePos::from_f64(0.0));
        trail.push(DVec2::ZERO, 10.3, 1.0, FramePos::from_f64(0.0));
        // 10.3 quantizes DOWN to the nearest 0.25 step: 10.25.
        assert!((trail.widths[0] - 10.25).abs() < 1e-9);
        assert!((trail.widths[0] / WIDTH_QUANTUM - 41.0).abs() < 1e-9);
    }

    #[test]
    fn the_buffer_is_keyed_to_the_tick() {
        let mut buffer = SwordTrailBuffer::new();
        buffer.record(DVec2::ZERO, 10.0, 1.0, FramePos::from_f64(5.0));
        buffer.record(DVec2::X, 10.0, 1.0, FramePos::from_f64(5.0));
        assert_eq!(buffer.len(), 1, "the same tick must not extend the ribbon");
        buffer.record(DVec2::X, 10.0, 1.0, FramePos::from_f64(6.0));
        assert_eq!(buffer.len(), 2);
    }

    #[test]
    fn the_buffer_drops_the_oldest_points() {
        let mut buffer = SwordTrailBuffer::new();
        for i in 0..(MAX_TRAIL_POINTS as u64 + 10) {
            buffer.record(
                DVec2::new(i as f64 * 2.0, 0.0),
                10.0,
                1.0,
                FramePos::from_f64(i as f64),
            );
        }
        assert_eq!(buffer.len(), MAX_TRAIL_POINTS);
    }

    #[test]
    fn the_ribbon_vertices_are_reproducible() {
        let mut trail = SwordTrail::empty(FramePos::from_f64(0.0));
        trail.push(DVec2::ZERO, 4.0, 1.0, FramePos::from_f64(0.0));
        trail.push(DVec2::X, 4.0, 1.0, FramePos::from_f64(1.0));
        let a = trail.ribbon_vertices();
        let b = trail.ribbon_vertices();
        assert_eq!(a, b);
        assert_eq!(a.len(), 2);
    }
}
