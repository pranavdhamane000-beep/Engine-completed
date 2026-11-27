//! Authoring-side character-pack schemas shared by validation and import.

use crate::{ProjectError, ProjectResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const CHARACTER_PACK_SCHEMA_VERSION: u32 = 2;
pub const CHARACTER_PACK_TRIM_SCHEMA_VERSION: u32 = 1;
pub const CHARACTER_PACK_MAX_PARTS: usize = 4096;
pub const CHARACTER_PACK_MAX_DEPTH: usize = 128;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackManifest {
    pub schema_version: u32,
    pub character_id: String,
    pub default_rig: String,
    pub rigs: Vec<CharacterPackRig>,
    pub mirror_policy: String,
    pub alpha_mode: String,
    pub reference: CharacterPackReference,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackReference {
    pub turnaround: String,
    pub expression: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackRig {
    pub rig_id: String,
    pub path: String,
    pub view: String,
    pub facing: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackMasterSpec {
    pub schema_version: u32,
    pub rig_id: String,
    pub canvas: [u32; 2],
    pub root_origin_px: [f64; 2],
    pub ground_y_px: f64,
    pub rotation_sign: i8,
    pub reference_viewport: [u32; 2],
    pub reference_clip_scale: f64,
    pub reference_ground_offset_px: f64,
    pub reference_jump_lift_screen_px: f64,
    pub parts: Vec<CharacterPackPart>,
    pub joint_limits: BTreeMap<String, CharacterPackJointLimit>,
    pub key_cels: Vec<CharacterPackKeyCel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackPart {
    pub name: String,
    pub parent: String,
    pub pivot_px: [f64; 2],
    pub length_px: f64,
    pub z: i32,
    pub swap_group: Option<String>,
    pub neutral: bool,
    pub articulated: bool,
    pub persistent: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackJointLimit {
    pub min_deg: f64,
    pub max_deg: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackKeyCel {
    pub target: String,
    pub asset: String,
    pub start_frame: u32,
    pub end_frame: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackTrimTable {
    pub schema_version: u32,
    pub rig_id: String,
    pub canvas: [u32; 2],
    pub viewport: [u32; 2],
    pub view_height_world: f64,
    pub units_per_pixel: f64,
    pub parts: Vec<CharacterPackTrimRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterPackTrimRow {
    pub part: String,
    pub source: String,
    pub asset: String,
    pub canvas: [u32; 2],
    pub trim: [u32; 4],
    pub pivot: [f64; 2],
    pub opaque_pixels: u64,
    pub offset_px: [f64; 2],
    pub scale_units: [f64; 2],
}

pub fn canonical_asset_path(path: &str) -> ProjectResult<String> {
    let normalized = path.replace('\\', "/");
    let mut parts = Vec::new();
    for component in normalized.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                return Err(validation(format!(
                    "asset path '{path}' contains parent traversal"
                )))
            }
            value if value.contains(':') => {
                return Err(validation(format!(
                    "asset path '{path}' contains a drive/prefix component"
                )));
            }
            value => parts.push(value),
        }
    }
    if parts.is_empty() {
        return Err(validation(format!("asset path '{path}' is empty")));
    }
    Ok(parts.join("/"))
}

pub fn validate_character_pack_rig(
    manifest: &CharacterPackManifest,
    rig: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    trim: &CharacterPackTrimTable,
) -> ProjectResult<()> {
    if manifest.schema_version != CHARACTER_PACK_SCHEMA_VERSION
        || master.schema_version != CHARACTER_PACK_SCHEMA_VERSION
        || trim.schema_version != CHARACTER_PACK_TRIM_SCHEMA_VERSION
    {
        return Err(validation("unsupported character-pack schema version"));
    }
    if manifest.character_id.trim().is_empty() || rig.rig_id.trim().is_empty() {
        return Err(validation("character and rig ids must not be empty"));
    }
    if manifest.alpha_mode != "straight" {
        return Err(validation("character packs must declare straight alpha"));
    }
    if !manifest.rigs.iter().any(|entry| entry.rig_id == rig.rig_id) {
        return Err(validation(format!(
            "rig '{}' is absent from pack manifest",
            rig.rig_id
        )));
    }
    if master.rig_id != rig.rig_id || trim.rig_id != rig.rig_id {
        return Err(validation(
            "rig ids disagree across manifest, master spec and trim table",
        ));
    }
    if master.canvas != trim.canvas || master.reference_viewport != trim.viewport {
        return Err(validation("master spec and trim table canvas/viewport disagree"));
    }
    if master.canvas[0] == 0
        || master.canvas[1] == 0
        || trim.viewport[0] == 0
        || trim.viewport[1] == 0
        || !finite(trim.view_height_world)
        || trim.view_height_world <= 0.0
    {
        return Err(validation(
            "canvas, viewport and view height must be positive and finite",
        ));
    }
    let expected_upp = trim.view_height_world / trim.viewport[1] as f64;
    if !finite(expected_upp)
        || expected_upp <= 0.0
        || !finite(trim.units_per_pixel)
        || trim.units_per_pixel <= 0.0
    {
        return Err(validation("units-per-pixel must be strictly positive and finite"));
    }
    if (trim.units_per_pixel - expected_upp).abs() > expected_upp * 1e-6 {
        return Err(validation(
            "trim table units-per-pixel disagrees with view height/viewport",
        ));
    }
    if !finite(master.reference_clip_scale)
        || master.reference_clip_scale <= 0.0
        || !finite(master.reference_ground_offset_px)
        || !finite(master.reference_jump_lift_screen_px)
        || master.reference_jump_lift_screen_px < 0.0
    {
        return Err(validation(
            "reference framing values must be finite and clip scale positive",
        ));
    }
    if !valid_point(master.root_origin_px, master.canvas)
        || !finite(master.ground_y_px)
        || master.ground_y_px < 0.0
        || master.ground_y_px > master.canvas[1] as f64
        || !matches!(master.rotation_sign, -1 | 1)
    {
        return Err(validation("master spec root, ground or rotation sign is invalid"));
    }
    if master.parts.len() != trim.parts.len()
        || master.parts.len() > CHARACTER_PACK_MAX_PARTS
    {
        return Err(validation(
            "master and trim part counts must agree and stay within the pack limit",
        ));
    }

    let mut parts = BTreeMap::new();
    for part in &master.parts {
        if part.name.trim().is_empty()
            || matches!(part.name.as_str(), "character_root" | "__rig_root__")
            || !valid_point(part.pivot_px, master.canvas)
            || part.parent.trim().is_empty()
            || !finite(part.length_px)
            || part.length_px < 0.0
            || part.articulated && part.length_px <= 0.0
        {
            return Err(validation(format!(
                "part '{}' has invalid/reserved name, geometry or positive length_px",
                part.name
            )));
        }
        if parts.insert(part.name.as_str(), part).is_some() {
            return Err(validation(format!("duplicate part '{}'", part.name)));
        }
    }
    let mut rows = BTreeMap::new();
    for row in &trim.parts {
        canonical_asset_path(&row.source)?;
        canonical_asset_path(&row.asset)?;
        if row.part.trim().is_empty()
            || row.canvas != master.canvas
            || row.trim[2] == 0
            || row.trim[3] == 0
            || row.trim[0].saturating_add(row.trim[2]) > master.canvas[0]
            || row.trim[1].saturating_add(row.trim[3]) > master.canvas[1]
            || !valid_point(row.pivot, master.canvas)
            || row.opaque_pixels == 0
        {
            return Err(validation(format!("trim row '{}' is invalid", row.part)));
        }
        let center = [
            row.trim[0] as f64 + row.trim[2] as f64 / 2.0,
            row.trim[1] as f64 + row.trim[3] as f64 / 2.0,
        ];
        let offset = [center[0] - row.pivot[0], center[1] - row.pivot[1]];
        let scale = [
            row.trim[2] as f64 * trim.units_per_pixel,
            row.trim[3] as f64 * trim.units_per_pixel,
        ];
        if !close(offset, row.offset_px) || !close(scale, row.scale_units) {
            return Err(validation(format!(
                "trim row '{}' offset/scale disagrees with its geometry",
                row.part
            )));
        }
        if rows.insert(row.part.as_str(), row).is_some() {
            return Err(validation(format!("duplicate trim row '{}'", row.part)));
        }
    }
    if parts.keys().ne(rows.keys()) {
        return Err(validation("master and trim part sets must be identical"));
    }
    for (name, part) in &parts {
        let row = rows.get(name).expect("part sets agree");
        if !close(part.pivot_px, row.pivot) {
            return Err(validation(format!(
                "trim row '{name}' pivot disagrees with master spec"
            )));
        }
        if part.parent != "character_root" && !parts.contains_key(part.parent.as_str()) {
            return Err(validation(format!(
                "part '{name}' has missing parent '{}'",
                part.parent
            )));
        }
    }

    let canonical = canonical_character_pack_part_names(master)?;
    let mut z_slots: BTreeMap<i32, String> = BTreeMap::new();
    for part in &master.parts {
        let slot = part
            .swap_group
            .as_ref()
            .map_or_else(|| format!("part:{}", part.name), |group| format!("swap:{group}"));
        if let Some(existing) = z_slots.get(&part.z) {
            if existing != &slot {
                return Err(validation(format!(
                    "z {} is shared by different slots '{existing}' and '{slot}'",
                    part.z
                )));
            }
        } else {
            z_slots.insert(part.z, slot);
        }
    }

    for (name, limit) in &master.joint_limits {
        if !parts.contains_key(name.as_str()) {
            return Err(validation(format!("joint limit names missing part '{name}'")));
        }
        if !finite(limit.min_deg)
            || !finite(limit.max_deg)
            || limit.min_deg >= limit.max_deg
            || limit.min_deg < -180.0
            || limit.max_deg > 180.0
        {
            return Err(validation(format!("part '{name}' has invalid joint limits")));
        }
    }
    for part in &master.parts {
        if part.articulated
            && part.parent != "character_root"
            && !master.joint_limits.contains_key(&part.name)
        {
            return Err(validation(format!(
                "articulated part '{}' has no joint limit",
                part.name
            )));
        }
    }

    validate_key_cels(master, trim, &canonical)?;
    validate_acyclic(&parts, &canonical)?;
    Ok(())
}

fn validate_key_cels(
    master: &CharacterPackMasterSpec,
    trim: &CharacterPackTrimTable,
    canonical: &BTreeMap<String, String>,
) -> ProjectResult<()> {
    let rows: BTreeMap<&str, &CharacterPackTrimRow> =
        trim.parts.iter().map(|row| (row.part.as_str(), row)).collect();
    let mut cels: Vec<(&CharacterPackKeyCel, String)> = Vec::new();
    for cel in &master.key_cels {
        canonical_asset_path(&cel.asset)?;
        if cel.start_frame >= cel.end_frame {
            return Err(validation(format!(
                "key cel for '{}' has an invalid range",
                cel.target
            )));
        }
        let conflict_target = if cel.target == "whole_character" {
            "whole_character".to_string()
        } else {
            canonical.get(&cel.target).cloned().ok_or_else(|| {
                validation(format!("key cel target '{}' is missing", cel.target))
            })?
        };
        if cel.target != "whole_character" {
            let row = rows.get(cel.target.as_str()).ok_or_else(|| {
                validation(format!("key cel target '{}' has no trim row", cel.target))
            })?;
            if row.trim[2] == 0 || row.trim[3] == 0 {
                return Err(validation(format!(
                    "key cel target '{}' has an empty trim",
                    cel.target
                )));
            }
        }
        cels.push((cel, conflict_target));
    }
    cels.sort_by(|a, b| {
        a.0.start_frame
            .cmp(&b.0.start_frame)
            .then(a.0.end_frame.cmp(&b.0.end_frame))
            .then(a.1.cmp(&b.1))
            .then(a.0.asset.cmp(&b.0.asset))
    });
    for pair in cels.windows(2) {
        if pair[1].0.start_frame < pair[0].0.end_frame
            && (pair[0].1 == pair[1].1
                || pair[0].1 == "whole_character"
                || pair[1].1 == "whole_character")
        {
            return Err(validation(
                "conflicting key cels overlap for the same canonical target",
            ));
        }
    }
    Ok(())
}

pub fn canonical_character_pack_part_names(
    master: &CharacterPackMasterSpec,
) -> ProjectResult<BTreeMap<String, String>> {
    let mut names = BTreeMap::new();
    let mut groups: BTreeMap<String, Vec<&CharacterPackPart>> = BTreeMap::new();
    for part in &master.parts {
        if let Some(group) = &part.swap_group {
            groups.entry(group.clone()).or_default().push(part);
        } else {
            names.insert(part.name.clone(), part.name.clone());
        }
    }
    for (group, members) in groups {
        if members.len() < 2 {
            return Err(validation(format!(
                "swap group '{group}' has fewer than two members"
            )));
        }
        let neutral: Vec<_> = members.iter().filter(|part| part.neutral).collect();
        if neutral.len() != 1 {
            return Err(validation(format!(
                "swap group '{group}' must have exactly one neutral member"
            )));
        }
        let base = neutral[0];
        for member in &members {
            if member.parent != base.parent
                || member.z != base.z
                || member.articulated != base.articulated
                || member.persistent != base.persistent
                || !close(member.pivot_px, base.pivot_px)
                || !close([member.length_px, 0.0], [base.length_px, 0.0])
            {
                return Err(validation(format!(
                    "swap group '{group}' has inconsistent member '{}'",
                    member.name
                )));
            }
            names.insert(member.name.clone(), base.name.clone());
        }
    }
    Ok(names)
}

fn validate_acyclic(
    parts: &BTreeMap<&str, &CharacterPackPart>,
    canonical: &BTreeMap<String, String>,
) -> ProjectResult<()> {
    let mut indegree: BTreeMap<&str, usize> = parts.keys().map(|name| (*name, 0)).collect();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, part) in parts {
        if part.parent == "character_root" {
            continue;
        }
        let parent = canonical.get(&part.parent).map(String::as_str).ok_or_else(|| {
            validation(format!("part '{name}' has missing canonical parent"))
        })?;
        *indegree.get_mut(*name).expect("part indegree") += 1;
        children.entry(parent).or_default().push(*name);
    }
    let mut ready: BTreeSet<&str> = indegree
        .iter()
        .filter_map(|(name, degree)| (*degree == 0).then_some(*name))
        .collect();
    let mut depths: BTreeMap<&str, usize> = parts.keys().map(|name| (*name, 0)).collect();
    let mut visited = 0usize;
    while let Some(name) = ready.pop_first() {
        visited += 1;
        if let Some(names) = children.get(name) {
            let child_depth = depths.get(name).copied().unwrap_or(0) + 1;
            if child_depth > CHARACTER_PACK_MAX_DEPTH {
                return Err(validation(format!(
                    "character-pack hierarchy exceeds depth limit {CHARACTER_PACK_MAX_DEPTH}"
                )));
            }
            for child in names {
                depths.insert(*child, child_depth);
                let degree = indegree.get_mut(*child).expect("child indegree");
                *degree -= 1;
                if *degree == 0 {
                    ready.insert(*child);
                }
            }
        }
    }
    if visited != parts.len() {
        return Err(validation("character-pack hierarchy contains a cycle"));
    }
    Ok(())
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    fn one(a: f64, b: f64) -> bool {
        finite(a) && finite(b) && (a - b).abs() <= b.abs().max(1.0) * 1e-6
    }
    one(a[0], b[0]) && one(a[1], b[1])
}

fn valid_point(point: [f64; 2], canvas: [u32; 2]) -> bool {
    finite(point[0])
        && finite(point[1])
        && point[0] >= 0.0
        && point[1] >= 0.0
        && point[0] <= canvas[0] as f64
        && point[1] <= canvas[1] as f64
}

fn finite(value: f64) -> bool {
    value.is_finite()
}

fn validation(message: impl Into<String>) -> ProjectError {
    ProjectError::Validation(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_depth_limit_is_enforced_before_document_validation() {
        let mut authored = Vec::new();
        for index in 0..=CHARACTER_PACK_MAX_DEPTH + 1 {
            authored.push(CharacterPackPart {
                name: format!("p{index}"),
                parent: if index == 0 {
                    "character_root".into()
                } else {
                    format!("p{}", index - 1)
                },
                pivot_px: [0.0, 0.0],
                length_px: 1.0,
                z: index as i32,
                swap_group: None,
                neutral: true,
                articulated: true,
                persistent: false,
            });
        }
        let parts: BTreeMap<&str, &CharacterPackPart> =
            authored.iter().map(|part| (part.name.as_str(), part)).collect();
        let canonical: BTreeMap<String, String> =
            authored.iter().map(|part| (part.name.clone(), part.name.clone())).collect();
        let error = validate_acyclic(&parts, &canonical).expect_err("deep hierarchy");
        assert!(error.to_string().contains("depth limit"));
    }
}
