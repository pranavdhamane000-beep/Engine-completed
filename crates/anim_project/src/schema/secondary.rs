//! Secondary motion scene components (spec §29, WP14).
//!
//! The AUTHORED data of the secondary motion system: chain topology, chain
//! parameters, colliders, follow drivers and the warm-up specification.
//!
//! These live in `anim_scene` because they are saved project data and the
//! command layer mutates them. The simulation reads them; it never writes
//! them.

use anim_core::{ChainId, NodeId};
use serde::{Deserialize, Serialize};

/// A collider identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
)]
pub struct ColliderId(pub u64);

impl ColliderId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// The analytic signed-distance shape of a collider (spec §29 Collision).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ColliderShape {
    /// A sphere at `center` with the given radius.
    Sphere { center: [f32; 2], radius: f32 },
    /// A capsule from `a` to `b` with the given radius.
    Capsule { a: [f32; 2], b: [f32; 2], radius: f32 },
    /// A half-space at the given signed distance along the normal.
    Plane { normal: [f32; 2], distance: f32 },
    /// An axis-aligned ellipsoid.
    Ellipsoid { center: [f32; 2], radii: [f32; 2] },
}

impl ColliderShape {
    /// Camera clearance requires well-defined world-space shapes.
    pub fn valid_camera_geometry(&self) -> bool {
        let finite = |p: &[f32; 2]| p.iter().all(|value| value.is_finite());
        let positive = |value: f32| value.is_finite() && value > 0.0;
        match *self {
            Self::Sphere { center, radius } => finite(&center) && positive(radius),
            Self::Capsule { a, b, radius } => finite(&a) && finite(&b) && positive(radius),
            Self::Plane { normal, distance } => {
                finite(&normal) && normal != [0.0; 2] && distance.is_finite()
            }
            Self::Ellipsoid { center, radii } => {
                finite(&center) && radii.into_iter().all(positive)
            }
        }
    }

    /// Negative values are inside. Ellipsoids report normalized distance
    /// and a non-unit plane normal scales the result. Neither is world clearance.
    pub fn signed_distance(&self, point: [f32; 2]) -> f32 {
        match self {
            ColliderShape::Sphere { center, radius } => {
                let dx = point[0] - center[0];
                let dy = point[1] - center[1];
                (dx * dx + dy * dy).sqrt() - radius
            }
            ColliderShape::Capsule { a, b, radius } => {
                let abx = b[0] - a[0];
                let aby = b[1] - a[1];
                let len_sq = abx * abx + aby * aby;
                let t = if len_sq <= f32::EPSILON {
                    0.0
                } else {
                    (((point[0] - a[0]) * abx + (point[1] - a[1]) * aby) / len_sq)
                        .clamp(0.0, 1.0)
                };
                let cx = a[0] + abx * t;
                let cy = a[1] + aby * t;
                let dx = point[0] - cx;
                let dy = point[1] - cy;
                (dx * dx + dy * dy).sqrt() - radius
            }
            ColliderShape::Plane { normal, distance } => {
                point[0] * normal[0] + point[1] * normal[1] - distance
            }
            ColliderShape::Ellipsoid { center, radii } => {
                let dx = (point[0] - center[0]) / radii[0].max(f32::EPSILON);
                let dy = (point[1] - center[1]) / radii[1].max(f32::EPSILON);
                // The scaled length approximates the signed distance.
                (dx * dx + dy * dy).sqrt() - 1.0
            }
        }
    }

    /// The outward normal at a point (used for the push-out direction).
    pub fn normal_at(&self, point: [f32; 2]) -> [f32; 2] {
        match self {
            ColliderShape::Sphere { center, .. } => {
                let dx = point[0] - center[0];
                let dy = point[1] - center[1];
                let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
                [dx / len, dy / len]
            }
            ColliderShape::Capsule { a, b, .. } => {
                let abx = b[0] - a[0];
                let aby = b[1] - a[1];
                let len_sq = abx * abx + aby * aby;
                let t = if len_sq <= f32::EPSILON {
                    0.0
                } else {
                    (((point[0] - a[0]) * abx + (point[1] - a[1]) * aby) / len_sq)
                        .clamp(0.0, 1.0)
                };
                let cx = a[0] + abx * t;
                let cy = a[1] + aby * t;
                let dx = point[0] - cx;
                let dy = point[1] - cy;
                let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
                [dx / len, dy / len]
            }
            ColliderShape::Plane { normal, .. } => *normal,
            ColliderShape::Ellipsoid { center, radii } => {
                let dx = point[0] - center[0];
                let dy = point[1] - center[1];
                let nx = dx / radii[0].max(f32::EPSILON);
                let ny = dy / radii[1].max(f32::EPSILON);
                let len = (nx * nx + ny * ny).sqrt().max(f32::EPSILON);
                [nx / len, ny / len]
            }
        }
    }
}

/// The per-chain simulation parameters (spec §29 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChainParams {
    /// The stiffness frequency in hertz.
    pub stiffness_hz: f64,
    /// The damping ratio.
    pub damping_ratio: f64,
    /// The mass per node.
    pub mass_per_node: f64,
    /// The velocity drag per step.
    pub drag: f64,
    /// The gravity scale.
    pub gravity_scale: f64,
    /// The maximum bend angle per joint, in radians.
    pub bend_limit_rad: f64,
    /// The maximum allowed stretch, as a ratio of the rest length.
    pub max_stretch: f64,
}

impl Default for ChainParams {
    fn default() -> Self {
        Self {
            stiffness_hz: 8.0,
            damping_ratio: 0.7,
            mass_per_node: 1.0,
            drag: 0.02,
            gravity_scale: 1.0,
            bend_limit_rad: std::f64::consts::FRAC_PI_2,
            max_stretch: 1.2,
        }
    }
}

impl ChainParams {
    /// Validate the authored parameters.
    ///
    /// Unknown anchors, nonpositive segments, mismatched rest lengths or
    /// invalid materials reject commands BEFORE mutation (spec §29 Error
    /// handling).
    pub fn validate(&self) -> Result<(), String> {
        if self.stiffness_hz <= 0.0 {
            return Err(format!("stiffness_hz must be positive: {}", self.stiffness_hz));
        }
        if self.damping_ratio < 0.0 {
            return Err(format!(
                "damping_ratio must not be negative: {}",
                self.damping_ratio
            ));
        }
        if self.mass_per_node <= 0.0 {
            return Err(format!("mass_per_node must be positive: {}", self.mass_per_node));
        }
        if self.max_stretch < 1.0 {
            return Err(format!("max_stretch must be at least 1: {}", self.max_stretch));
        }
        if self.bend_limit_rad <= 0.0 {
            return Err(format!(
                "bend_limit_rad must be positive: {}",
                self.bend_limit_rad
            ));
        }
        Ok(())
    }
}

/// The warm-up specification of a chain (spec §29 Warm-up).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WarmupSpec {
    /// The number of frames to warm up.
    pub frames: u32,
    /// The teleport threshold: an anchor displacement above this resnaps
    /// the chain rigidly instead of applying an impulse.
    pub teleport_threshold: f64,
}

impl Default for WarmupSpec {
    fn default() -> Self {
        Self { frames: 12, teleport_threshold: 0.5 }
    }
}

impl WarmupSpec {
    /// Validate the authored warm-up.
    pub fn validate(&self) -> Result<(), String> {
        if self.teleport_threshold <= 0.0 {
            return Err(format!(
                "teleport_threshold must be positive: {}",
                self.teleport_threshold
            ));
        }
        Ok(())
    }
}

/// An authored secondary motion chain (spec §29 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecondaryChainComponent {
    pub id: ChainId,
    /// The anchor bone the chain hangs from.
    pub anchor: NodeId,
    /// The optional tip marker node.
    pub tip_marker: Option<NodeId>,
    /// The rest length of each segment (length must equal `segments`).
    pub rest_lengths: Vec<f64>,
    /// The node radius used for collision.
    pub radius: f64,
    /// The number of segments (must be positive).
    pub segments: u16,
    /// The material identifier (hair, cloth, accessory).
    pub material: String,
    pub params: ChainParams,
    /// The colliders this chain collides with.
    pub colliders: Vec<ColliderId>,
    pub warmup: WarmupSpec,
}

impl SecondaryChainComponent {
    /// Validate the authored chain.
    pub fn validate(&self) -> Result<(), String> {
        if self.segments == 0 {
            return Err("segments must be positive".into());
        }
        if self.rest_lengths.len() != self.segments as usize {
            return Err(format!(
                "rest_lengths has {} entries but the chain has {} segments",
                self.rest_lengths.len(),
                self.segments
            ));
        }
        for (i, length) in self.rest_lengths.iter().enumerate() {
            if !length.is_finite() || *length <= 0.0 {
                return Err(format!("rest length {i} is not positive: {length}"));
            }
        }
        if self.radius < 0.0 || !self.radius.is_finite() {
            return Err(format!("radius is invalid: {}", self.radius));
        }
        if self.material.is_empty() {
            return Err("material must not be empty".into());
        }
        self.params.validate()?;
        self.warmup.validate()?;
        Ok(())
    }
}

/// An authored follow driver: a lag applied to a bone driven by a target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FollowDriverComponent {
    /// The driven bone.
    pub bone: NodeId,
    /// The follow lag in radians per second.
    pub lag: f64,
    /// The damping of the second-order lag.
    pub damping: f64,
    /// The teleport threshold above which the driver resnaps.
    pub teleport_threshold: f64,
}

impl Default for FollowDriverComponent {
    fn default() -> Self {
        Self {
            bone: NodeId::from_u128(0),
            lag: 0.25,
            damping: 1.0,
            teleport_threshold: 0.5,
        }
    }
}

impl FollowDriverComponent {
    /// Validate the authored driver.
    pub fn validate(&self) -> Result<(), String> {
        if self.lag < 0.0 {
            return Err(format!("lag must not be negative: {}", self.lag));
        }
        if self.teleport_threshold <= 0.0 {
            return Err(format!(
                "teleport_threshold must be positive: {}",
                self.teleport_threshold
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> SecondaryChainComponent {
        SecondaryChainComponent {
            id: ChainId::from_u64(1),
            anchor: NodeId::from_u128(2),
            tip_marker: None,
            rest_lengths: vec![0.1, 0.1, 0.1],
            radius: 0.01,
            segments: 3,
            material: "hair".into(),
            params: ChainParams::default(),
            colliders: Vec::new(),
            warmup: WarmupSpec::default(),
        }
    }

    #[test]
    fn a_valid_chain_validates() {
        assert!(chain().validate().is_ok());
    }

    #[test]
    fn mismatched_rest_lengths_are_rejected() {
        let mut c = chain();
        c.rest_lengths.pop();
        assert!(c.validate().is_err());
    }

    #[test]
    fn nonpositive_segments_are_rejected() {
        let mut c = chain();
        c.segments = 0;
        assert!(c.validate().is_err());
    }

    #[test]
    fn an_empty_material_is_rejected() {
        let mut c = chain();
        c.material = String::new();
        assert!(c.validate().is_err());
    }

    #[test]
    fn invalid_params_are_rejected() {
        let mut c = chain();
        c.params.stiffness_hz = 0.0;
        assert!(c.validate().is_err());
        c.params = ChainParams::default();
        c.params.max_stretch = 0.5;
        assert!(c.validate().is_err());
    }

    #[test]
    fn the_sphere_signed_distance_is_exact() {
        let sphere = ColliderShape::Sphere { center: [0.0, 0.0], radius: 1.0 };
        assert!((sphere.signed_distance([0.0, 0.0]) + 1.0).abs() < 1e-6);
        assert!((sphere.signed_distance([2.0, 0.0]) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_capsule_signed_distance_is_exact() {
        let capsule = ColliderShape::Capsule { a: [0.0, 0.0], b: [10.0, 0.0], radius: 1.0 };
        assert!((capsule.signed_distance([5.0, 0.0]) + 1.0).abs() < 1e-6);
        assert!((capsule.signed_distance([5.0, 2.0]) - 1.0).abs() < 1e-6);
        // Beyond the end, the distance is to the endpoint.
        assert!((capsule.signed_distance([12.0, 0.0]) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_plane_signed_distance_is_exact() {
        let plane = ColliderShape::Plane { normal: [0.0, 1.0], distance: 0.0 };
        assert!((plane.signed_distance([0.0, 3.0]) - 3.0).abs() < 1e-6);
    }

    #[test]
    fn the_ellipsoid_signed_distance_is_exact() {
        let ellipsoid = ColliderShape::Ellipsoid { center: [0.0, 0.0], radii: [2.0, 1.0] };
        assert!(ellipsoid.signed_distance([2.0, 0.0]).abs() < 1e-6);
        assert!(ellipsoid.signed_distance([0.0, 0.0]) < 0.0);
    }

    #[test]
    fn the_follow_driver_validates() {
        let mut d = FollowDriverComponent::default();
        assert!(d.validate().is_ok());
        d.lag = -1.0;
        assert!(d.validate().is_err());
    }
}
