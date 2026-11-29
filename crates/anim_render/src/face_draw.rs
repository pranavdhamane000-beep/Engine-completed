//! Apply authored face-cel replacements to an extracted frame.
use crate::device::FrameRenderRecipe;
use crate::draw_list::{DrawItem, RenderFrame};
use crate::error::{RenderError, RenderResult};
use anim_core::{AssetId, Rational};
use anim_scene::face_state::PublishedCelOverride;

/// Prepare the base and replacement draw lists using the same deformed frame.
/// A zero-weight endpoint still validates the replacement's bindings.
pub fn face_render_recipe<'a>(
    frame: &'a RenderFrame,
    cel: &PublishedCelOverride,
    parts: &[anim_project::schema::face_data::FacePartBinding],
) -> RenderResult<FrameRenderRecipe<'a>> {
    let plan = plan_face_draw(frame, cel, parts)?;
    if cel.weight.is_zero() {
        return Ok(FrameRenderRecipe::single(frame));
    }
    let mut replacement = frame.items.clone();
    plan.apply(&mut replacement);
    FrameRenderRecipe::blend(frame, replacement, cel.weight)
}

/// The face replacement as owned data instead of a borrowed recipe.
///
/// Task 24's two-shot recipe nests a per-view face blend inside a camera
/// transition, so the caller has to hand both views' draw lists to the renderer
/// together. A zero-weight endpoint still validates the replacement's bindings
/// and returns an empty list with weight zero (the renderer then draws the base
/// view once).
pub fn face_render_parts(
    frame: &RenderFrame,
    cel: &PublishedCelOverride,
    parts: &[anim_project::schema::face_data::FacePartBinding],
) -> RenderResult<(Vec<DrawItem>, Rational)> {
    let plan = plan_face_draw(frame, cel, parts)?;
    let mut replacement = frame.items.clone();
    if !cel.weight.is_zero() {
        plan.apply(&mut replacement);
    }
    Ok((replacement, cel.weight))
}

/// Apply a face cel endpoint directly to a draw list. Intermediate samples
/// go through the GPU render recipe so their alpha blends in linear light.
pub fn apply_face_cel(
    frame: &mut RenderFrame,
    cel: &PublishedCelOverride,
    parts: &[anim_project::schema::face_data::FacePartBinding],
) -> RenderResult<()> {
    if cel.weight.num() != cel.weight.den() && !cel.weight.is_zero() {
        return Err(RenderError::InvalidSnapshot(
            "intermediate face fade requires a render recipe".into(),
        ));
    }
    let plan = plan_face_draw(frame, cel, parts)?;
    if !cel.weight.is_zero() {
        plan.apply(&mut frame.items);
    }
    Ok(())
}

enum FaceDrawPlan {
    Replace { target: usize, asset: AssetId },
    Overlay { target: usize, asset: AssetId, draw_index: u32, removed: Vec<usize> },
}

impl FaceDrawPlan {
    fn apply(self, items: &mut Vec<DrawItem>) {
        match self {
            Self::Replace { target, asset } => {
                let item = &mut items[target];
                if item.asset != Some(asset) {
                    item.velocity_valid = false;
                    item.previous_transform = item.current_transform;
                }
                item.asset = Some(asset);
            }
            Self::Overlay { target, asset, draw_index, removed } => {
                let mut item = items[target];
                if item.asset != Some(asset) {
                    item.velocity_valid = false;
                    item.previous_transform = item.current_transform;
                }
                item.asset = Some(asset);
                item.draw_index = draw_index;
                let mut insert_at = target + 1;
                for index in removed.into_iter().rev() {
                    items.remove(index);
                    if index < insert_at {
                        insert_at -= 1;
                    }
                }
                items.insert(insert_at, item);
            }
        }
    }
}

fn plan_face_draw(
    frame: &RenderFrame,
    cel: &PublishedCelOverride,
    parts: &[anim_project::schema::face_data::FacePartBinding],
) -> RenderResult<FaceDrawPlan> {
    use anim_project::schema::face_override::{DeformMask, FaceCelLayer};
    if !parts.is_empty()
        || cel.layer != FaceCelLayer::Full
        || cel.cull_mask != DeformMask::ALL
    {
        if parts.is_empty() {
            return Err(RenderError::InvalidSnapshot(
                "partial face drawing is not implemented without face part bindings".into(),
            ));
        }
        let mut known_mask = 0u32;
        let mut bound_nodes = std::collections::BTreeSet::new();
        for part in parts {
            if part.mask_bit >= 32
                || known_mask & (1u32 << part.mask_bit) != 0
                || !bound_nodes.insert(part.node)
            {
                return Err(RenderError::InvalidSnapshot(
                    "invalid face part mask bindings".into(),
                ));
            }
            known_mask |= 1u32 << part.mask_bit;
        }
        if cel.cull_mask != DeformMask::ALL && cel.cull_mask.0 & !known_mask != 0 {
            return Err(RenderError::InvalidSnapshot(
                "face cull mask contains unbound bits".into(),
            ));
        }
        let target = frame
            .items
            .iter()
            .position(|item| item.entity == cel.target && !frame.is_prop_trail(item))
            .ok_or_else(|| {
                RenderError::InvalidSnapshot(format!(
                    "face cel target {} is not drawable",
                    cel.target
                ))
            })?;
        if frame
            .items
            .iter()
            .filter(|item| item.entity == cel.target && !frame.is_prop_trail(item))
            .count()
            != 1
        {
            return Err(RenderError::InvalidSnapshot(format!(
                "face cel target {} has multiple draw items",
                cel.target
            )));
        }
        for part in parts {
            if frame
                .items
                .iter()
                .filter(|item| item.entity == part.node && !frame.is_prop_trail(item))
                .count()
                != 1
            {
                return Err(RenderError::InvalidSnapshot(format!(
                    "face part {} is not uniquely drawable",
                    part.node
                )));
            }
        }
        let draw_index =
            frame.items[target].draw_index.checked_add(1).ok_or_else(|| {
                RenderError::InvalidSnapshot("face draw index overflow".into())
            })?;
        let removed = frame
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                (!frame.is_prop_trail(item)
                    && parts.iter().any(|part| {
                        part.node == item.entity
                            && cel.cull_mask.contains(part.mask_bit.into())
                    }))
                .then_some(index)
            })
            .collect();
        return Ok(FaceDrawPlan::Overlay { target, asset: cel.asset, draw_index, removed });
    }
    let mut matches = frame
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.entity == cel.target && !frame.is_prop_trail(item));
    let (index, _) = matches.next().ok_or_else(|| {
        RenderError::InvalidSnapshot(format!(
            "face cel target {} is not drawable",
            cel.target
        ))
    })?;
    if matches.next().is_some() {
        return Err(RenderError::InvalidSnapshot(format!(
            "face cel target {} has multiple draw items",
            cel.target
        )));
    }
    Ok(FaceDrawPlan::Replace { target: index, asset: cel.asset })
}
