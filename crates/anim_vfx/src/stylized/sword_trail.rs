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

/// One vertex refers back to its sample's depth and opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonVertex {
    pub position: DVec2,
    pub sample: usize,
}

#[derive(Debug, Default, PartialEq)]
pub struct RibbonMesh {
    pub vertices: Vec<RibbonVertex>,
    pub indices: Vec<u32>,
}

/// Expand the evaluated samples into indexed quads with a bounded bevel
/// at each turn. The inside corner is shared by neighboring segments. The
/// outside corner fills with a triangle, which avoids an unbounded miter.
pub fn bevel_ribbon(samples: &[(DVec2, f64)]) -> Option<RibbonMesh> {
    let mut distinct = Vec::with_capacity(samples.len());
    for (index, &(point, width)) in samples.iter().enumerate() {
        if !point.is_finite() || !width.is_finite() || width <= 0.0 {
            return None;
        }
        if distinct.last().is_none_or(|&(_, last, _): &(usize, DVec2, f64)| {
            point.distance(last) > DEGENERATE_EPSILON
        }) {
            distinct.push((index, point, width * 0.5));
        }
    }

    let mut mesh = RibbonMesh::default();
    let mut previous: Option<(u32, DVec2, DVec2, f64)> = None;
    for window in distinct.windows(2) {
        let [(a, pa, wa), (b, pb, wb)] = [window[0], window[1]];
        let segment = pb - pa;
        let length = segment.length();
        let tangent = segment.try_normalize()?;
        let normal = DVec2::new(-tangent.y, tangent.x);
        let base = u32::try_from(mesh.vertices.len()).ok()?;
        base.checked_add(3)?;
        mesh.vertices.extend([
            RibbonVertex { position: pa + normal * wa, sample: a },
            RibbonVertex { position: pa - normal * wa, sample: a },
            RibbonVertex { position: pb + normal * wb, sample: b },
            RibbonVertex { position: pb - normal * wb, sample: b },
        ]);
        mesh.indices.extend([base, base + 1, base + 2, base + 2, base + 1, base + 3]);
        if let Some((prior, prior_tangent, prior_normal, prior_length)) = previous {
            let cross = tangent.perp_dot(prior_tangent);
            if cross.abs() > 1e-9 {
                let side = -cross.signum();
                let inner = u32::from(side < 0.0);
                let prev_inner = prior + 2 + inner;
                let prev_outer = prior + 3 - inner;
                let next_inner = base + inner;
                let next_outer = base + 1 - inner;
                let offset = (normal + prior_normal)
                    .try_normalize()
                    .and_then(|bisector| {
                        let miter = bisector * (side * wa / bisector.dot(normal));
                        (miter.length() <= wa * 2.0
                            && miter.dot(tangent).abs() <= length * 0.5
                            && miter.dot(prior_tangent).abs() <= prior_length * 0.5)
                            .then_some(miter)
                    })
                    .unwrap_or(DVec2::ZERO);
                let joint = pa + offset;
                mesh.vertices[prev_inner as usize].position = joint;
                mesh.vertices[next_inner as usize].position = joint;
                mesh.indices.extend([prev_inner, prev_outer, next_outer]);
            }
        }
        previous = Some((base, tangent, normal, length));
    }
    mesh.vertices.iter().all(|v| v.position.is_finite()).then_some(mesh)
}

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
    fn bevel_shares_an_inside_corner_and_bounds_outer_edges() {
        let corner = DVec2::new(2.0, 0.0);
        let mesh =
            bevel_ribbon(&[(DVec2::ZERO, 1.0), (corner, 1.0), (DVec2::new(2.0, 2.0), 1.0)])
                .unwrap();
        assert_eq!(mesh.indices.len(), 15, "two quads and one bevel");
        assert_eq!(mesh.vertices[2].position, DVec2::new(1.5, 0.5));
        assert_eq!(mesh.vertices[2], mesh.vertices[4]);
        assert!(mesh
            .vertices
            .iter()
            .filter(|v| v.sample == 1)
            .all(|v| v.position.distance(corner) <= 1.0));
        assert!(mesh.indices.iter().all(|index| (*index as usize) < mesh.vertices.len()));
    }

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
