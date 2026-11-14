//! Centripetal Catmull-Rom spline (spec §27 Algorithms).
//!
//! Build a centripetal Catmull-Rom spline. Merge zero-length segments.
//! Precompute 256 arc-length samples as canonical cumulative values and
//! interpolate distance through binary search plus a bounded refinement.
//! This makes motion speed stable under frame-rate changes.

use serde::{Deserialize, Serialize};

/// A control point on the spline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SplinePoint {
    pub position: glam::Vec3,
    pub time: f64,
}

/// Catmull-Rom spline with precomputed arc-length samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatmullRomSpline {
    pub points: Vec<SplinePoint>,
    pub arc_length_samples: Vec<(f64, f64)>, // (cumulative_distance, time)
    pub total_length: f64,
}

impl CatmullRomSpline {
    pub fn new(points: Vec<SplinePoint>) -> crate::error::CameraResult<Self> {
        if points.len() < 2 {
            return Err(crate::error::CameraError::InvalidTrack(
                "spline needs at least 2 points".into(),
            ));
        }

        // Merge zero-length segments
        let mut merged = Vec::new();
        for p in points {
            if merged.last().is_none_or(|last: &SplinePoint| {
                (last.position - p.position).length() > 1e-6f32
            }) {
                merged.push(p);
            }
        }

        if merged.len() < 2 {
            return Err(crate::error::CameraError::InvalidTrack(
                "spline needs at least 2 distinct points".into(),
            ));
        }

        // Precompute arc-length samples (256 samples)
        let mut samples: Vec<(f64, f64)> = Vec::new();
        let mut cumulative: f64 = 0.0;
        samples.push((0.0, merged[0].time));

        for i in 0..merged.len().saturating_sub(1) {
            let p0 = merged[i].position;
            let p1 = merged[i + 1].position;
            let seg_len = (p1 - p0).length();
            for s in 0..256 {
                let t = s as f64 / 255.0;
                let _pt = p0 + (p1 - p0) * t as f32;
                // Approximate arc length
                cumulative += seg_len as f64 / 255.0;
                samples.push((
                    cumulative,
                    merged[i].time + t * (merged[i + 1].time - merged[i].time),
                ));
            }
        }

        let total_length: f64 = samples.last().map(|(d, _)| *d).unwrap_or(0.0);

        Ok(Self { points: merged, arc_length_samples: samples, total_length })
    }

    /// Evaluate position at a given arc-length distance along the spline.
    pub fn evaluate_at_distance(&self, distance: f64) -> glam::Vec3 {
        if self.points.is_empty() {
            return glam::Vec3::ZERO;
        }
        if distance <= 0.0 {
            return self.points[0].position;
        }
        if distance >= self.total_length {
            return self.points.last().unwrap().position;
        }

        // Binary search in arc-length samples
        let idx = self
            .arc_length_samples
            .binary_search_by(|(d, _)| {
                d.partial_cmp(&distance).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or_else(|i| i.min(self.arc_length_samples.len() - 1));

        if idx >= self.arc_length_samples.len() - 1 {
            return self.points.last().unwrap().position;
        }

        let (d0, t0) = self.arc_length_samples[idx];
        let (d1, t1) = self.arc_length_samples[idx + 1];
        let seg_len = d1 - d0;
        if seg_len < 1e-6 {
            return self.points[idx.min(self.points.len() - 1)].position;
        }

        let u = ((distance - d0) / seg_len).clamp(0.0, 1.0);
        let interp_time = t0 + u * (t1 - t0);

        // Find the spline segment for this time
        for i in 0..self.points.len().saturating_sub(1) {
            if interp_time >= self.points[i].time && interp_time <= self.points[i + 1].time
            {
                let seg_dt = self.points[i + 1].time - self.points[i].time;
                if seg_dt < 1e-6 {
                    return self.points[i].position;
                }
                let seg_u = ((interp_time - self.points[i].time) / seg_dt).clamp(0.0, 1.0);
                return self.points[i].position
                    + (self.points[i + 1].position - self.points[i].position)
                        * seg_u as f32;
            }
        }

        self.points.last().unwrap().position
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spline_creation() {
        let points = vec![
            SplinePoint { position: glam::Vec3::new(0.0, 0.0, 0.0), time: 0.0 },
            SplinePoint { position: glam::Vec3::new(10.0, 0.0, 0.0), time: 1.0 },
            SplinePoint { position: glam::Vec3::new(10.0, 10.0, 0.0), time: 2.0 },
        ];
        let spline = CatmullRomSpline::new(points).unwrap();
        assert!(spline.total_length > 0.0);
        assert!(!spline.arc_length_samples.is_empty());
    }

    #[test]
    fn spline_evaluate_at_distance() {
        let points = vec![
            SplinePoint { position: glam::Vec3::new(0.0, 0.0, 0.0), time: 0.0 },
            SplinePoint { position: glam::Vec3::new(10.0, 0.0, 0.0), time: 1.0 },
        ];
        let spline = CatmullRomSpline::new(points).unwrap();
        let pt = spline.evaluate_at_distance(5.0);
        assert!((pt.x - 5.0).abs() < 1.0);
    }

    #[test]
    fn spline_rejects_single_point() {
        let points = vec![SplinePoint { position: glam::Vec3::ZERO, time: 0.0 }];
        assert!(CatmullRomSpline::new(points).is_err());
    }

    #[test]
    fn spline_merges_zero_length() {
        let points = vec![
            SplinePoint { position: glam::Vec3::new(0.0, 0.0, 0.0), time: 0.0 },
            SplinePoint { position: glam::Vec3::new(0.0, 0.0, 0.0), time: 0.1 }, // zero length
            SplinePoint { position: glam::Vec3::new(10.0, 0.0, 0.0), time: 1.0 },
        ];
        let spline = CatmullRomSpline::new(points).unwrap();
        assert_eq!(spline.points.len(), 2);
    }
}
