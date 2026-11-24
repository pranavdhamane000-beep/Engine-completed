//! Pose types and local/world transform evaluation (spec §27 Data structures).
//!
//! Uses right-handed planar coordinates: X right, Y up, CCW-positive radians.
//! Bone pivot is at its head (start of bone).

use crate::error::CharError;
use crate::BoneId;
use crate::Skeleton;
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Engine 3×3 affine matrix: plain `[[f64; 3]; 3]` with ROW-major
/// indexing (`m[row][col]`) and STANDARD arithmetic, written out in this
/// crate rather than routed through glam's `Mat3` (ADR-0022): under the
/// locked glam 0.30.10, `from_cols` names do not match the internal
/// layout the way this engine's original code assumed, which is how the
/// pre-fix builders ended up writing a TRANSPOSED linear part — column 0
/// got the y-components (`s·sx` where `−s·sy` belongs), and every
/// extractor written against a column interpretation then returned
/// π/2 − θ. The convention here: row 0 = x outputs, row 1 = y outputs,
/// row 2 = translation. `mat_mul(p, q)` = p∘q (apply q, then p),
/// `m[0][1]·v_y`-style action via `mat_apply`.
pub type Matrix3 = [[f64; 3]; 3];

/// Local bone transform relative to its parent (spec §27 Data structures).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LocalTransform {
    pub translation: DVec2,
    pub rotation: f64,
    pub scale: DVec2,
    pub depth: f64,
}

impl LocalTransform {
    pub fn identity() -> Self {
        Self { translation: DVec2::ZERO, rotation: 0.0, scale: DVec2::ONE, depth: 0.0 }
    }

    pub fn new(x: f64, y: f64, rot: f64, sx: f64, sy: f64, depth: f64) -> Self {
        Self {
            translation: DVec2::new(x, y),
            rotation: rot,
            scale: DVec2::new(sx, sy),
            depth,
        }
    }

    pub fn validate(&self) -> crate::CharResult<()> {
        if !self.translation.x.is_finite() || !self.translation.y.is_finite() {
            return Err(CharError::NonFinite {
                context: "translation".into(),
                value: f64::NAN,
            });
        }
        if !self.rotation.is_finite() {
            return Err(CharError::NonFinite {
                context: "rotation".into(),
                value: f64::NAN,
            });
        }
        if !self.scale.x.is_finite() || !self.scale.y.is_finite() {
            return Err(CharError::NonFinite { context: "scale".into(), value: f64::NAN });
        }
        if !self.depth.is_finite() {
            return Err(CharError::NonFinite { context: "depth".into(), value: f64::NAN });
        }
        Ok(())
    }

    pub fn to_matrix(&self) -> Matrix3 {
        trs_matrix(self.translation, self.rotation, self.scale)
    }
}

/// Build the T·R·S matrix (row-major, `m[row][col]`): the linear part is
/// R·S = [[c·sx, −s·sy], [s·sx, c·sy]], translation in row 2.
pub fn trs_matrix(translation: DVec2, rotation: f64, scale: DVec2) -> Matrix3 {
    let (c, s) = (rotation.cos(), rotation.sin());
    let (sx, sy) = (scale.x, scale.y);
    [[c * sx, -s * sy, translation.x], [s * sx, c * sy, translation.y], [0.0, 0.0, 1.0]]
}

/// Standard row-major product: `mat_mul(p, q)` is the transform "apply q
/// first, then p" — parent ∘ child for world composition.
pub fn mat_mul(a: &Matrix3, b: &Matrix3) -> Matrix3 {
    let mut out = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    out
}

/// Affine action on a point (homogeneous z = 1).
pub fn mat_apply(m: &Matrix3, p: DVec2) -> DVec2 {
    DVec2::new(
        m[0][0] * p.x + m[0][1] * p.y + m[0][2],
        m[1][0] * p.x + m[1][1] * p.y + m[1][2],
    )
}

/// Invert a 3×3 affine transform (row-major, `m[row][col]`).
///
/// Returns `None` for a non-finite matrix or a singular 2×2 linear part.
/// Seeding a local control from authored worlds is exactly
/// `inverse(rest) × inverse(parentWorld) × pivotWorld`, so the inverse is a
/// checked primitive here rather than a silent division at each call site.
pub fn invert_affine(m: &Matrix3) -> Option<Matrix3> {
    if !m.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let a = m[1][1] * inv_det;
    let b = -m[0][1] * inv_det;
    let c = -m[1][0] * inv_det;
    let d = m[0][0] * inv_det;
    let tx = -(a * m[0][2] + b * m[1][2]);
    let ty = -(c * m[0][2] + d * m[1][2]);
    Some([[a, b, tx], [c, d, ty], [0.0, 0.0, 1.0]])
}

/// Decompose a T·R·S matrix back into (rotation, sx, sy, tx, ty),
/// recovering the ANGLE from row 0/column 0 (c·sx, s·sx). Negative
/// determinant reports sx ≥ 0 with sy negated (mirror convention);
/// composition of positive scales is then exact.
pub fn decompose_trs(m: &Matrix3) -> (f64, f64, f64, f64, f64) {
    let sx = (m[0][0] * m[0][0] + m[1][0] * m[1][0]).sqrt();
    let sy_raw = (m[0][1] * m[0][1] + m[1][1] * m[1][1]).sqrt();
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let sy = if det < 0.0 { -sy_raw } else { sy_raw };
    let rotation = m[1][0].atan2(m[0][0]);
    (rotation, sx, sy, m[0][2], m[1][2])
}

/// World-space transform (absolute, not relative to parent).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WorldTransform {
    pub translation: DVec2,
    pub rotation: f64,
    pub scale: DVec2,
    pub depth: f64,
}

impl WorldTransform {
    pub fn identity() -> Self {
        Self { translation: DVec2::ZERO, rotation: 0.0, scale: DVec2::ONE, depth: 0.0 }
    }
}

/// Immutable pose: local transforms for all bones (spec §27 Pose).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pose {
    pub locals: BTreeMap<BoneId, LocalTransform>,
}

impl Pose {
    pub fn new() -> Self {
        Self { locals: BTreeMap::new() }
    }

    pub fn with_locals(locals: BTreeMap<BoneId, LocalTransform>) -> Self {
        Self { locals }
    }

    pub fn get(&self, id: BoneId) -> Option<&LocalTransform> {
        self.locals.get(&id)
    }

    pub fn set(&mut self, id: BoneId, transform: LocalTransform) {
        self.locals.insert(id, transform);
    }

    pub fn remove(&mut self, id: BoneId) -> Option<LocalTransform> {
        self.locals.remove(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&BoneId, &LocalTransform)> {
        self.locals.iter()
    }

    pub fn len(&self) -> usize {
        self.locals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.locals.is_empty()
    }
}

impl Default for Pose {
    fn default() -> Self {
        Self::new()
    }
}

/// Immutable world pose: world transforms for all bones (spec §27 WorldPose).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldPose {
    pub world: BTreeMap<BoneId, WorldTransform>,
}

impl WorldPose {
    pub fn new() -> Self {
        Self { world: BTreeMap::new() }
    }

    pub fn with_world(world: BTreeMap<BoneId, WorldTransform>) -> Self {
        Self { world }
    }

    pub fn get(&self, id: BoneId) -> Option<&WorldTransform> {
        self.world.get(&id)
    }

    pub fn set(&mut self, id: BoneId, transform: WorldTransform) {
        self.world.insert(id, transform);
    }

    pub fn len(&self) -> usize {
        self.world.len()
    }

    pub fn is_empty(&self) -> bool {
        self.world.is_empty()
    }
}

impl Default for WorldPose {
    fn default() -> Self {
        Self::new()
    }
}

/// Forward kinematics evaluation: parent-before-child topological order (spec §27 Algorithms).
/// world[bone] = world[parent] * rest_adjustment * local[bone]
pub fn fk_eval_world(skeleton: &Skeleton, pose: &Pose) -> crate::CharResult<WorldPose> {
    let mut world = BTreeMap::new();

    for &bone_id in skeleton.topological_order() {
        let bone = skeleton.bone(bone_id)?;
        let local = pose.get(bone_id).copied().unwrap_or_else(LocalTransform::identity);
        local.validate()?;

        let rest = bone.rest;
        rest.validate()?;

        let combined = combine_local_with_rest(local, rest);

        if let Some(parent_id) = bone.parent {
            let parent_world =
                world.get(&parent_id).ok_or(CharError::BoneNotFound(parent_id))?;
            world.insert(bone_id, multiply_world(parent_world, combined));
        } else {
            world.insert(bone_id, combined);
        }
    }

    Ok(WorldPose::with_world(world))
}

fn combine_local_with_rest(local: LocalTransform, rest: LocalTransform) -> WorldTransform {
    let m = mat_mul(&rest.to_matrix(), &local.to_matrix());
    matrix_to_world_transform(&m)
}

fn multiply_world(parent: &WorldTransform, child: WorldTransform) -> WorldTransform {
    let m = mat_mul(&world_to_matrix(parent), &world_to_matrix(&child));
    matrix_to_world_transform(&m)
}

pub fn world_to_matrix(w: &WorldTransform) -> Matrix3 {
    trs_matrix(w.translation, w.rotation, w.scale)
}

fn matrix_to_world_transform(m: &Matrix3) -> WorldTransform {
    matrix_to_world_transform_with_depth(m, 0.0)
}

/// Convert a row-major 3x3 affine matrix plus explicit depth to a WorldTransform.
pub fn matrix_to_world_transform_with_depth(m: &Matrix3, depth: f64) -> WorldTransform {
    let (rotation, scale_x, scale_y, tx, ty) = decompose_trs(m);
    WorldTransform {
        translation: DVec2::new(tx, ty),
        rotation,
        scale: DVec2::new(scale_x, scale_y),
        depth,
    }
}

impl From<LocalTransform> for WorldTransform {
    fn from(l: LocalTransform) -> Self {
        Self {
            translation: l.translation,
            rotation: l.rotation,
            scale: l.scale,
            depth: l.depth,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::default_humanoid_rig;
    use crate::skeleton::Skeleton;
    use crate::RigDefinitionId;

    #[test]
    fn fk_eval_world_works() {
        let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
        let skeleton = Skeleton::from_rig(&rig).expect("build skeleton");
        let pose = Pose::new();
        let world = fk_eval_world(&skeleton, &pose).expect("fk eval");

        assert_eq!(world.len(), skeleton.len());

        let root = BoneId::from_u128(1);
        let root_world = world.get(root).expect("root in world");
        assert!((root_world.translation.x - 0.0).abs() < 1e-6);
        assert!((root_world.translation.y - 0.0).abs() < 1e-6);
    }

    #[test]
    fn local_transform_identity() {
        let id = LocalTransform::identity();
        assert_eq!(id.translation, DVec2::ZERO);
        assert_eq!(id.rotation, 0.0);
        assert_eq!(id.scale, DVec2::ONE);
        assert_eq!(id.depth, 0.0);
    }

    #[test]
    fn local_transform_validate_catches_nan() {
        let mut bad = LocalTransform::identity();
        bad.rotation = f64::NAN;
        assert!(bad.validate().is_err());
    }

    // ---- T2.10 goldens (ADR-0022): hand-computed matrix semantics ----

    /// Right-handed planar convention (module header): X right, Y up,
    /// CCW-positive. TRS = T · R · S, so column 0 is (R·S) applied to the
    /// x basis vector: BOTH entries scale by sx; column 1 scales by sy.
    #[test]
    fn to_matrix_matches_hand_computed_trs() {
        let t = LocalTransform::new(3.0, 4.0, 5.0, 2.0, 7.0, 0.0);
        let (c, s) = (5.0_f64.cos(), 5.0_f64.sin());
        let m = t.to_matrix();
        let expected = [[c * 2.0, -s * 7.0, 3.0], [s * 2.0, c * 7.0, 4.0], [0.0, 0.0, 1.0]];
        let got = m;
        for (rg, eg) in got.iter().zip(expected.iter()) {
            for (r, e) in rg.iter().zip(eg.iter()) {
                assert!((r - e).abs() < 1e-12, "matrix entry {r} != {e}");
            }
        }
    }

    /// Extraction must recover the ANGLE, not π/2 − θ, and sx must come
    /// from column 0's length, not a mixed column.
    #[test]
    fn world_matrix_round_trip_recovers_rotation_and_scale() {
        let w = WorldTransform {
            translation: DVec2::new(1.5, -2.5),
            rotation: 0.7,
            scale: DVec2::new(2.0, 3.0),
            depth: 0.0,
        };
        let back = matrix_to_world_transform(&world_to_matrix(&w));
        assert!(
            (back.rotation - 0.7).abs() < 1e-12,
            "rotation round-trip: got {}, want 0.7",
            back.rotation
        );
        assert!((back.scale.x - 2.0).abs() < 1e-12, "sx: got {}", back.scale.x);
        assert!((back.scale.y - 3.0).abs() < 1e-12, "sy: got {}", back.scale.y);
        assert!((back.translation.x - 1.5).abs() < 1e-12);
        assert!((back.translation.y + 2.5).abs() < 1e-12);
    }

    #[test]
    fn composition_applies_parent_after_child() {
        let quarter = std::f64::consts::FRAC_PI_2;
        let parent = WorldTransform {
            translation: DVec2::ZERO,
            rotation: quarter,
            scale: DVec2::new(2.0, 3.0),
            depth: 0.0,
        };
        let child = WorldTransform {
            translation: DVec2::ZERO,
            rotation: quarter,
            scale: DVec2::new(2.0, 3.0),
            depth: 0.0,
        };
        let composed = multiply_world(&parent, child);
        let want = std::f64::consts::PI;
        let diff = (composed.rotation - want).abs().min(want - composed.rotation.abs());
        assert!(diff < 1e-9, "π/2 + π/2 must compose to π, got {}", composed.rotation);
        assert!(
            (composed.scale.x - 6.0).abs() < 1e-9 && (composed.scale.y - 6.0).abs() < 1e-9,
            "T·R·S composition crosses non-uniform scales: sx·sy = 6 both axes, got ({},{})",
            composed.scale.x,
            composed.scale.y
        );
        // Uniform scales compose axis-wise, the intuitive case.
        let uni = WorldTransform {
            translation: DVec2::ZERO,
            rotation: 0.0,
            scale: DVec2::new(2.0, 2.0),
            depth: 0.0,
        };
        let uni2 = multiply_world(&uni, uni);
        assert!(
            (uni2.scale.x - 4.0).abs() < 1e-9 && (uni2.scale.y - 4.0).abs() < 1e-9,
            "uniform 2·2 must give 4·4, got ({},{})",
            uni2.scale.x,
            uni2.scale.y
        );
    }

    /// The engine's matrix math is plain row-major [[f64;3];3] (the same
    /// representation anim_scene::hierarchy and anim_sim use), NOT glam
    /// Mat3: in this glam build `from_cols` stores its arguments as ROWS
    /// while `Mat3 * Vec3` reads COLUMNS — the two disagree, so composition
    /// through Mat3 silently applies transforms in the wrong order. This
    /// test pins the convention: a translated parent must carry its
    /// child's translation.
    #[test]
    fn translation_then_rotation_carries_offset() {
        let parent = WorldTransform {
            translation: DVec2::new(5.0, 0.0),
            rotation: 0.0,
            scale: DVec2::ONE,
            depth: 0.0,
        };
        let child = WorldTransform {
            translation: DVec2::ZERO,
            rotation: std::f64::consts::FRAC_PI_2,
            scale: DVec2::ONE,
            depth: 0.0,
        };
        let composed = multiply_world(&parent, child);
        assert!(
            (composed.translation.x - 5.0).abs() < 1e-12
                && composed.translation.y.abs() < 1e-12,
            "translate(5,0) then rotate must keep the offset at (5,0), got ({},{})",
            composed.translation.x,
            composed.translation.y
        );
        assert!(
            (composed.rotation - std::f64::consts::FRAC_PI_2).abs() < 1e-12,
            "rotation must pass through, got {}",
            composed.rotation
        );
    }
}
