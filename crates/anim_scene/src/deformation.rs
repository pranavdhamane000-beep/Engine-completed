//! Exact-time resolution of authored skin deformation channels.

use crate::error::{SceneError, SceneResult};
use crate::properties::evaluate_property;
use anim_core::Rational;
use anim_project::schema::deformation::SkinDeformationV1;
use anim_project::PropertyValue;

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSkinDeformation {
    pub morph_weights: Vec<f64>,
    pub ffd_offsets: Vec<Vec<[f64; 2]>>,
}

pub fn resolve_skin_deformation(
    deformation: &SkinDeformationV1,
    time: &Rational,
) -> SceneResult<ResolvedSkinDeformation> {
    let mut morph_weights = Vec::with_capacity(deformation.morphs.len());
    for morph in &deformation.morphs {
        let value = evaluate_property(&morph.weight, time, &morph.name)?;
        let PropertyValue::Float(weight) = value else {
            return Err(SceneError::InvalidPropertyKeys(format!(
                "morph '{}' weight must be Float",
                morph.name
            )));
        };
        if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
            return Err(SceneError::InvalidNumericValue(format!(
                "morph '{}' weight must be finite and within [0,1]",
                morph.name
            )));
        }
        morph_weights.push(weight);
    }

    let mut ffd_offsets = Vec::with_capacity(deformation.ffd_lattices.len());
    for lattice in &deformation.ffd_lattices {
        let mut offsets = Vec::with_capacity(lattice.controls.len());
        for (index, control) in lattice.controls.iter().enumerate() {
            let x = evaluate_float(&control.x, time, lattice.name.as_str(), index, "x")?;
            let y = evaluate_float(&control.y, time, lattice.name.as_str(), index, "y")?;
            offsets.push([x, y]);
        }
        ffd_offsets.push(offsets);
    }
    Ok(ResolvedSkinDeformation { morph_weights, ffd_offsets })
}

fn evaluate_float(
    track: &anim_project::PropertyTrack,
    time: &Rational,
    name: &str,
    index: usize,
    axis: &str,
) -> SceneResult<f64> {
    let property = format!("{name}.control[{index}].{axis}");
    let value = evaluate_property(track, time, &property)?;
    let PropertyValue::Float(value) = value else {
        return Err(SceneError::InvalidPropertyKeys(format!(
            "deformation '{property}' must be Float"
        )));
    };
    if !value.is_finite() {
        return Err(SceneError::InvalidNumericValue(format!(
            "deformation '{property}' must be finite"
        )));
    }
    Ok(value)
}
