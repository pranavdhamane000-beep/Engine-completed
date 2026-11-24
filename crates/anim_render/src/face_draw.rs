//! Apply authored face-cel replacements to an extracted frame.
use crate::draw_list::RenderFrame;
use crate::error::{RenderError, RenderResult};
use anim_scene::face_state::PublishedCelOverride;

/// Replace full-face artwork or overlay a partial cel while culling bound nodes.
/// Cross-fades are not yet supported.
pub fn apply_face_cel(
    frame: &mut RenderFrame,
    cel: &PublishedCelOverride,
    parts: &[anim_project::schema::face_data::FacePartBinding],
) -> RenderResult<()> {
    use anim_project::schema::face_override::{DeformMask, FaceCelBlend, FaceCelLayer};
    if cel.blend != FaceCelBlend::Replace {
        return Err(RenderError::InvalidSnapshot(
            "face cel cross-fade is not implemented".into(),
        ));
    }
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
        let mut overlay = frame.items[target];
        overlay.asset = Some(cel.asset);
        overlay.draw_index = overlay.draw_index.checked_add(1).ok_or_else(|| {
            RenderError::InvalidSnapshot("face draw index overflow".into())
        })?;
        let mut insert_at = target + 1;
        for index in (0..frame.items.len()).rev() {
            let masked = !frame.is_prop_trail(&frame.items[index])
                && parts.iter().any(|part| {
                    part.node == frame.items[index].entity
                        && cel.cull_mask.contains(part.mask_bit.into())
                });
            if masked {
                frame.items.remove(index);
                if index < insert_at {
                    insert_at -= 1;
                }
            }
        }
        frame.items.insert(insert_at, overlay);
        return Ok(());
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
    frame.items[index].asset = Some(cel.asset);
    Ok(())
}
