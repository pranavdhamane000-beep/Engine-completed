//! Authored rest-space morph targets and free-form deformation lattices.

use crate::property::{PropertyTrack, PropertyValue};
use crate::{ProjectError, ProjectResult, SceneData};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const SKIN_DEFORMATION_VERSION: u32 = 1;
pub const MAX_MORPH_TARGETS: usize = 64;
pub const MAX_FFD_LATTICES: usize = 16;
pub const MAX_FFD_GRID_EDGE: u32 = 16;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinDeformationV1 {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub morphs: Vec<MorphTargetV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ffd_lattices: Vec<FfdLatticeV1>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MorphTargetV1 {
    pub name: String,
    pub weight: PropertyTrack,
    /// Art-local bind-position deltas, one per skin vertex.
    pub deltas: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FfdLatticeV1 {
    pub name: String,
    /// `[min_x, min_y, max_x, max_y]` in art-local bind space.
    pub bounds: [f64; 4],
    /// Control-point columns and rows; each edge is at least two.
    pub grid: [u32; 2],
    /// Row-major control offsets from the undeformed lattice.
    pub controls: Vec<FfdControlV1>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FfdControlV1 {
    pub x: PropertyTrack,
    pub y: PropertyTrack,
}

impl SkinDeformationV1 {
    pub fn validate(&self, vertex_count: usize) -> ProjectResult<()> {
        if self.version != SKIN_DEFORMATION_VERSION {
            return Err(validation(format!(
                "unsupported skin deformation schema {}",
                self.version
            )));
        }
        if self.morphs.is_empty() && self.ffd_lattices.is_empty() {
            return Err(validation("skin deformation has no morphs or FFD lattices"));
        }
        if self.morphs.len() > MAX_MORPH_TARGETS {
            return Err(validation(format!(
                "skin deformation has more than {MAX_MORPH_TARGETS} morph targets"
            )));
        }
        if self.ffd_lattices.len() > MAX_FFD_LATTICES {
            return Err(validation(format!(
                "skin deformation has more than {MAX_FFD_LATTICES} FFD lattices"
            )));
        }

        let mut names = BTreeSet::new();
        for morph in &self.morphs {
            insert_name(&mut names, &morph.name)?;
            validate_weight_track(&morph.weight, &morph.name)?;
            if morph.deltas.len() != vertex_count {
                return Err(validation(format!(
                    "morph '{}' has {} deltas for {vertex_count} vertices",
                    morph.name,
                    morph.deltas.len()
                )));
            }
            if !morph.deltas.iter().flatten().all(|value| value.is_finite()) {
                return Err(validation(format!(
                    "morph '{}' has non-finite deltas",
                    morph.name
                )));
            }
        }

        for lattice in &self.ffd_lattices {
            insert_name(&mut names, &lattice.name)?;
            let [min_x, min_y, max_x, max_y] = lattice.bounds;
            if !lattice.bounds.iter().all(|value| value.is_finite())
                || min_x >= max_x
                || min_y >= max_y
            {
                return Err(validation(format!(
                    "FFD lattice '{}' has invalid bounds",
                    lattice.name
                )));
            }
            if lattice.grid.iter().any(|edge| *edge < 2 || *edge > MAX_FFD_GRID_EDGE) {
                return Err(validation(format!(
                    "FFD lattice '{}' grid edges must be in 2..={MAX_FFD_GRID_EDGE}",
                    lattice.name
                )));
            }
            let expected = (lattice.grid[0] as usize)
                .checked_mul(lattice.grid[1] as usize)
                .ok_or_else(|| validation("FFD control count overflow"))?;
            if lattice.controls.len() != expected {
                return Err(validation(format!(
                    "FFD lattice '{}' has {} controls, expected {expected}",
                    lattice.name,
                    lattice.controls.len()
                )));
            }
            for (index, control) in lattice.controls.iter().enumerate() {
                validate_float_track(&control.x, &lattice.name, index, "x")?;
                validate_float_track(&control.y, &lattice.name, index, "y")?;
            }
        }
        Ok(())
    }
}

pub fn validate_skin_deformations(scene: &SceneData) -> ProjectResult<()> {
    for (art, deformation) in &scene.skin_deformations {
        let skin = scene
            .characters
            .values()
            .find_map(|binding| binding.skins.get(art))
            .or_else(|| {
                scene
                    .character_variants
                    .values()
                    .filter_map(|variants| {
                        variants.values().find_map(|binding| binding.skins.get(art))
                    })
                    .next()
            })
            .ok_or_else(|| {
                validation(format!(
                    "skin deformation art node {art} has no weighted skin binding"
                ))
            })?;
        deformation
            .validate(skin.vertices.len())
            .map_err(|error| validation(format!("skin deformation {art}: {error}")))?;
    }
    Ok(())
}

fn insert_name(names: &mut BTreeSet<String>, name: &str) -> ProjectResult<()> {
    if name.trim().is_empty() {
        return Err(validation("deformation channel name must not be empty"));
    }
    if !names.insert(name.to_string()) {
        return Err(validation(format!("duplicate deformation channel name '{name}'")));
    }
    Ok(())
}

fn validate_weight_track(track: &PropertyTrack, name: &str) -> ProjectResult<()> {
    validate_float_track(track, name, 0, "weight")?;
    let mut values = track.default.iter().chain(track.keys.iter().map(|key| &key.value));
    if values.any(|value| {
        let PropertyValue::Float(weight) = value else {
            return true;
        };
        !weight.is_finite() || !(0.0..=1.0).contains(weight)
    }) {
        return Err(validation(format!(
            "morph '{name}' weight must be finite and within [0,1]"
        )));
    }
    Ok(())
}

fn validate_float_track(
    track: &PropertyTrack,
    name: &str,
    index: usize,
    axis: &str,
) -> ProjectResult<()> {
    track.validate()?;
    if track.keys.is_empty() && track.default.is_none() {
        return Err(validation(format!(
            "deformation '{name}' control {index} {axis} has an empty track"
        )));
    }
    if track
        .default
        .iter()
        .chain(track.keys.iter().map(|key| &key.value))
        .any(|value| !matches!(value, PropertyValue::Float(_)))
    {
        return Err(validation(format!(
            "deformation '{name}' control {index} {axis} must be Float"
        )));
    }
    Ok(())
}

fn validation(message: impl Into<String>) -> ProjectError {
    ProjectError::Validation(message.into())
}
