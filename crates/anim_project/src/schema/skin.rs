//! Versioned weighted mesh bindings for character artwork (blueprint Task 15).

use crate::{ProjectError, ProjectResult};
use anim_core::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SKIN_BINDING_VERSION: u32 = 1;
pub const MAX_SKIN_INFLUENCES: usize = 4;
pub const WEIGHT_SUM_TOLERANCE: f64 = 1e-6;
const MATRIX_TOLERANCE: f64 = 1e-8;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireMatrix3 {
    pub m: [[f64; 3]; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinBone {
    pub bone: NodeId,
    pub inverse_bind: WireMatrix3,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinInfluence {
    pub bone: NodeId,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinVertex {
    pub bind: [f64; 2],
    pub uv: [f64; 2],
    pub influences: Vec<SkinInfluence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinBindingV1 {
    pub version: u32,
    /// Canonical owner-world matrix used to derive rest bone worlds.
    pub rest_owner: WireMatrix3,
    /// Canonical artwork-world matrix at bind time.
    pub rest_art: WireMatrix3,
    /// Unique influenced bones in ascending NodeId order.
    pub bones: Vec<SkinBone>,
    pub vertices: Vec<SkinVertex>,
    pub triangles: Vec<[u32; 3]>,
}

impl SkinBindingV1 {
    pub fn validate(
        &self,
        owner: NodeId,
        art: NodeId,
        binding: &super::character::CharacterBinding,
        scene: &crate::SceneData,
    ) -> ProjectResult<()> {
        macro_rules! bad {
            ($field:expr, $detail:expr) => {
                ProjectError::Validation(format!(
                    "character {owner} skin {art} {}: {}",
                    $field, $detail
                ))
            };
        }
        if self.version != SKIN_BINDING_VERSION {
            return Err(bad!(
                "version",
                format!("unsupported skin schema {}", self.version)
            ));
        }
        if !binding.bindings.contains_key(&art) {
            return Err(bad!("binding", "art node has no rigid ArtBinding entry"));
        }
        if !scene.nodes.contains_key(&art) {
            return Err(bad!("art", "art node missing from scene"));
        }
        validate_matrix(self.rest_owner, true).map_err(|e| bad!("rest_owner", e))?;
        validate_matrix(self.rest_art, true).map_err(|e| bad!("rest_art", e))?;
        if self.vertices.is_empty() {
            return Err(bad!("vertices", "a skin needs at least one vertex"));
        }
        if self.vertices.len() > u32::MAX as usize {
            return Err(bad!("vertices", "vertex count exceeds u32 index space"));
        }
        if self.triangles.is_empty() {
            return Err(bad!("triangles", "a skin needs at least one triangle"));
        }
        if self.triangles.len().checked_mul(3).is_none_or(|n| n > u32::MAX as usize) {
            return Err(bad!("triangles", "index count exceeds u32 index space"));
        }
        if self.bones.is_empty() {
            return Err(bad!("bones", "a skin needs at least one influenced bone"));
        }
        if self.bones.windows(2).any(|pair| pair[0].bone >= pair[1].bone) {
            return Err(bad!("bones", "bone ids must be unique and strictly ascending"));
        }

        let mut influenced = BTreeMap::<NodeId, ()>::new();
        for (index, vertex) in self.vertices.iter().enumerate() {
            if !vertex.bind.iter().chain(vertex.uv.iter()).all(|v| v.is_finite()) {
                return Err(bad!(
                    "vertices",
                    format!("vertex {index} has non-finite data")
                ));
            }
            if vertex.uv.iter().any(|uv| !(0.0..=1.0).contains(uv)) {
                return Err(bad!("uv", format!("vertex {index} UV is outside [0,1]")));
            }
            if vertex.influences.is_empty() || vertex.influences.len() > MAX_SKIN_INFLUENCES
            {
                return Err(bad!(
                    "influences",
                    format!("vertex {index} needs 1..=4 influences")
                ));
            }
            if vertex.influences.windows(2).any(|pair| pair[0].bone >= pair[1].bone) {
                return Err(bad!(
                    "influences",
                    format!("vertex {index} bone ids must be unique and ascending")
                ));
            }
            let mut sum = 0.0;
            for influence in &vertex.influences {
                let bone = binding.bones.get(&influence.bone).ok_or_else(|| {
                    bad!(
                        "influences",
                        format!(
                            "vertex {index} references unknown bone {}",
                            influence.bone
                        )
                    )
                })?;
                if !bone.deform {
                    return Err(bad!(
                        "influences",
                        format!(
                            "vertex {index} references non-deform bone {}",
                            influence.bone
                        )
                    ));
                }
                if !influence.weight.is_finite() || influence.weight <= 0.0 {
                    return Err(bad!(
                        "weights",
                        format!("vertex {index} has a non-positive/non-finite weight")
                    ));
                }
                sum += influence.weight;
                influenced.insert(influence.bone, ());
            }
            if !sum.is_finite() || (sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE {
                return Err(bad!("weights", format!("vertex {index} weights sum to {sum}, expected 1 ± {WEIGHT_SUM_TOLERANCE}")));
            }
        }

        let bone_ids: Vec<_> = self.bones.iter().map(|entry| entry.bone).collect();
        if bone_ids != influenced.into_keys().collect::<Vec<_>>() {
            return Err(bad!(
                "bones",
                "inverse-bind bone list must exactly match influenced bones"
            ));
        }
        for entry in &self.bones {
            validate_matrix(entry.inverse_bind, true)
                .map_err(|e| bad!("inverse_bind", format!("bone {}: {e}", entry.bone)))?;
        }

        let rest_worlds =
            rest_bone_worlds(binding, self.rest_owner.m).map_err(|e| bad!("rest", e))?;
        for entry in &self.bones {
            let rest_bone = *rest_worlds.get(&entry.bone).ok_or_else(|| {
                bad!(
                    "inverse_bind",
                    format!("bone {} is outside this character", entry.bone)
                )
            })?;
            let expected = mat_mul(
                invert_affine(rest_bone).ok_or_else(|| {
                    bad!(
                        "inverse_bind",
                        format!("bone {} rest world is singular", entry.bone)
                    )
                })?,
                self.rest_art.m,
            );
            if !matrix_close(expected, entry.inverse_bind.m) {
                return Err(bad!(
                    "inverse_bind",
                    format!(
                        "bone {} does not equal inverse(restBoneWorld) × restArtWorld",
                        entry.bone
                    )
                ));
            }
        }

        let mut unique_vertices = BTreeMap::<([u64; 2], [u64; 2]), usize>::new();
        for (index, vertex) in self.vertices.iter().enumerate() {
            let key = (
                vertex.bind.map(|value| if value == 0.0 { 0 } else { value.to_bits() }),
                vertex.uv.map(|value| if value == 0.0 { 0 } else { value.to_bits() }),
            );
            if unique_vertices.insert(key, index).is_some() {
                return Err(bad!(
                    "vertices",
                    format!("vertex {index} duplicates an earlier bind position and UV")
                ));
            }
        }
        for (index, triangle) in self.triangles.iter().enumerate() {
            let [a, b, c] = *triangle;
            if a == b || b == c || c == a {
                return Err(bad!(
                    "triangles",
                    format!("triangle {index} repeats a vertex")
                ));
            }
            if [a, b, c].iter().any(|index| *index as usize >= self.vertices.len()) {
                return Err(bad!(
                    "triangles",
                    format!("triangle {index} has an out-of-range index")
                ));
            }
            let pa = self.vertices[a as usize].bind;
            let pb = self.vertices[b as usize].bind;
            let pc = self.vertices[c as usize].bind;
            let area =
                (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]);
            if !area.is_finite() || area.abs() <= f64::EPSILON {
                return Err(bad!("triangles", format!("triangle {index} has zero area")));
            }
        }
        Ok(())
    }
}

fn validate_matrix(matrix: WireMatrix3, nonsingular: bool) -> Result<(), String> {
    if !matrix.m.iter().flatten().all(|v| v.is_finite()) {
        return Err("matrix has non-finite entries".into());
    }
    if (matrix.m[2][0] - 0.0).abs() > MATRIX_TOLERANCE
        || (matrix.m[2][1] - 0.0).abs() > MATRIX_TOLERANCE
        || (matrix.m[2][2] - 1.0).abs() > MATRIX_TOLERANCE
    {
        return Err("matrix is not affine".into());
    }
    if nonsingular && invert_affine(matrix.m).is_none() {
        return Err("matrix is singular".into());
    }
    Ok(())
}

fn rest_bone_worlds(
    binding: &super::character::CharacterBinding,
    owner: [[f64; 3]; 3],
) -> Result<BTreeMap<NodeId, [[f64; 3]; 3]>, String> {
    let mut worlds = BTreeMap::new();
    let mut pending: Vec<_> = binding.bones.iter().collect();
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|(node, bone)| {
            let parent_world = match bone.parent {
                Some(parent) => match worlds.get(&parent) {
                    Some(world) => *world,
                    None => return true,
                },
                None => owner,
            };
            let rest = [
                [bone.rest.rotation.cos(), -bone.rest.rotation.sin(), bone.rest.x],
                [bone.rest.rotation.sin(), bone.rest.rotation.cos(), bone.rest.y],
                [0.0, 0.0, 1.0],
            ];
            worlds.insert(**node, mat_mul(parent_world, rest));
            false
        });
        if pending.len() == before {
            return Err("bone hierarchy is cyclic or disconnected".into());
        }
    }
    Ok(worlds)
}

pub(crate) fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = a[row][0] * b[0][column]
                + a[row][1] * b[1][column]
                + a[row][2] * b[2][column];
        }
    }
    out
}

pub(crate) fn invert_affine(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    let inverse_det = 1.0 / det;
    let a = m[1][1] * inverse_det;
    let b = -m[0][1] * inverse_det;
    let c = -m[1][0] * inverse_det;
    let d = m[0][0] * inverse_det;
    Some([
        [a, b, -(a * m[0][2] + b * m[1][2])],
        [c, d, -(c * m[0][2] + d * m[1][2])],
        [0.0, 0.0, 1.0],
    ])
}

fn matrix_close(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> bool {
    a.iter().zip(b.iter()).all(|(row_a, row_b)| {
        row_a.iter().zip(row_b).all(|(x, y)| (x - y).abs() <= MATRIX_TOLERANCE)
    })
}
