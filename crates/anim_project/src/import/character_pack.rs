use crate::property::{
    PROPERTY_CHARACTER_RIG, PROPERTY_SCALE_X, PROPERTY_SCALE_Y, PROPERTY_TRANSLATION_X,
    PROPERTY_TRANSLATION_Y, PROPERTY_VISIBLE, PROPERTY_Z,
};
use crate::schema::character::{
    ArtBinding, BoneRest, CharacterBinding, CharacterBone, WireJointLimit,
    CHARACTER_SCHEMA_VERSION,
};
use crate::schema::character_pack::{
    canonical_asset_path, canonical_character_pack_part_names, validate_character_pack_rig,
    CharacterPackKeyCel, CharacterPackManifest, CharacterPackMasterSpec, CharacterPackPart,
    CharacterPackRig, CharacterPackTrimRow, CharacterPackTrimTable,
};
use crate::{
    document_hash, CelEntry, CelLocalDelta, CelTable, Easing, NodeData, ProjectDocument,
    ProjectError, ProjectResult, PropertyKey, PropertyTrack, PropertyValue, SceneData,
};
use anim_assets::hash::StreamingHasher;
use anim_assets::image::{alpha_stats, decode_png_rgba8, inspect_png_rgba8};
use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};
use anim_core::hash::{domain_hash, Canonical};
use anim_core::{AssetId, FrameRate, NodeId, ProjectId, Rational, SceneId};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const ID_DOMAIN: &str = "anim_engine/character_pack_id_v1";

#[derive(Debug, Clone)]
pub struct CharacterPackImportOptions {
    pub project_id: ProjectId,
    pub scene_id: SceneId,
    pub frame_rate: FrameRate,
    pub rig_id: Option<String>,
    pub clip_scale: Option<f64>,
    pub scene_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CharacterPackBuild {
    pub document: ProjectDocument,
    pub objects: Vec<(ContentHash, Vec<u8>)>,
    pub document_hash: ContentHash,
    pub owner_node: NodeId,
    pub rig_root_node: NodeId,
    pub imported_rig: String,
    pub imported_rigs: Vec<String>,
    pub skipped_variants: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct CharacterPackRigInput<'a> {
    pub rig: &'a CharacterPackRig,
    pub master: &'a CharacterPackMasterSpec,
    pub trim: &'a CharacterPackTrimTable,
}

pub fn character_pack_project_id(character_id: &str, rig_id: &str) -> ProjectId {
    ProjectId::from_u128(stable_u128(character_id, rig_id, "project_id"))
}

pub fn character_pack_scene_id(character_id: &str, rig_id: &str) -> SceneId {
    SceneId::from_u128(stable_u128(character_id, rig_id, "scene_id"))
}

pub fn import_character_pack(
    manifest: &CharacterPackManifest,
    rig: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    trim: &CharacterPackTrimTable,
    asset_bytes: &BTreeMap<String, Vec<u8>>,
    options: CharacterPackImportOptions,
) -> ProjectResult<CharacterPackBuild> {
    validate_character_pack_rig(manifest, rig, master, trim)?;
    if options.project_id.0.is_nil() || options.scene_id.0.is_nil() {
        return Err(validation("project and scene ids must not be nil"));
    }
    let selected = options.rig_id.as_deref().unwrap_or(&manifest.default_rig);
    if selected != rig.rig_id {
        return Err(validation(format!(
            "selected rig '{selected}' does not match supplied rig"
        )));
    }
    if options.clip_scale.is_some_and(|scale| !finite(scale) || scale <= 0.0) {
        return Err(validation("clip scale must be positive and finite"));
    }
    let asset_bytes = canonical_asset_bytes(asset_bytes)?;
    let clip_scale = options.clip_scale.unwrap_or(master.reference_clip_scale);
    let units_per_pixel = trim.view_height_world / trim.viewport[1] as f64;
    if !finite(units_per_pixel) || units_per_pixel <= 0.0 {
        return Err(validation("computed units-per-pixel must be strictly positive"));
    }
    let names = canonical_character_pack_part_names(master)?;
    let canonical = CanonicalParts { names, skipped_variants: Vec::new() };
    let canonical_parts = canonical_parts_map(master, &canonical)?;
    let order = topological_order(&canonical_parts, &canonical)?;
    let trim_by_name = trim_rows(trim)?;
    let key_cels = validated_key_cels(master, &canonical, &trim_by_name)?;

    let mut document = ProjectDocument::with_id(options.project_id, options.frame_rate);
    let scene_name = options
        .scene_name
        .unwrap_or_else(|| format!("{} / {}", manifest.character_id, rig.rig_id));
    let mut scene = SceneData::new(scene_name);
    let mut node_keys = BTreeMap::new();

    let owner_node = stable_node_id(&manifest.character_id, &rig.rig_id, "owner");
    insert_node(
        &mut scene,
        &mut node_keys,
        owner_node,
        "owner",
        NodeData {
            name: "character_root".into(),
            parent: None,
            asset: None,
            properties: root_properties(master, units_per_pixel, clip_scale)?,
        },
    )?;

    let rig_root_node = stable_node_id(&manifest.character_id, &rig.rig_id, "rig_root");
    insert_node(
        &mut scene,
        &mut node_keys,
        rig_root_node,
        "rig_root",
        NodeData {
            name: "rig_root".into(),
            parent: Some(owner_node),
            asset: None,
            properties: BTreeMap::new(),
        },
    )?;

    let mut joints = BTreeMap::new();
    let mut bones = BTreeMap::new();
    bones.insert(
        rig_root_node,
        CharacterBone {
            parent: None,
            rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
            length: 0.0,
            limit: WireJointLimit::Fixed,
            deform: false,
        },
    );

    for name in &order {
        let part = canonical_parts.get(name).expect("ordered canonical part");
        let (parent_joint, parent_pivot) = if part.parent == "character_root" {
            (rig_root_node, master.root_origin_px)
        } else {
            let parent_name = canonical
                .names
                .get(&part.parent)
                .cloned()
                .unwrap_or_else(|| part.parent.clone());
            let parent_joint = *joints.get(&parent_name).ok_or_else(|| {
                validation(format!("part '{name}' parent joint was not built"))
            })?;
            let parent_pivot =
                canonical_parts.get(&parent_name).expect("canonical parent part").pivot_px;
            (parent_joint, parent_pivot)
        };
        let translation =
            to_world_delta(part.pivot_px, parent_pivot, units_per_pixel, clip_scale);
        let joint =
            stable_node_id(&manifest.character_id, &rig.rig_id, &format!("joint:{name}"));
        insert_node(
            &mut scene,
            &mut node_keys,
            joint,
            &format!("joint:{name}"),
            NodeData {
                name: format!("joint:{name}"),
                parent: Some(parent_joint),
                asset: None,
                properties: translation_properties(translation),
            },
        )?;
        let length = part.length_px * units_per_pixel * clip_scale;
        if !finite(length) || part.articulated && length <= 0.0 {
            return Err(validation(format!(
                "part '{name}' has an invalid world-space bone length"
            )));
        }
        let limit = wire_limit(part, master)?;
        bones.insert(
            joint,
            CharacterBone {
                parent: Some(parent_joint),
                rest: BoneRest {
                    x: translation[0],
                    y: translation[1],
                    rotation: 0.0,
                    depth: part.z as f64,
                },
                length,
                limit,
                deform: part.articulated,
            },
        );
        joints.insert(name.clone(), joint);
    }

    let mut assets = AssetImporter::default();
    let mut rows: Vec<&CharacterPackTrimRow> = trim.parts.iter().collect();
    rows.sort_by(|a, b| a.part.cmp(&b.part));
    for row in rows {
        assets.import(
            &mut document,
            &manifest.character_id,
            &rig.rig_id,
            &row.asset,
            [row.trim[2], row.trim[3]],
            &asset_bytes,
        )?;
    }
    for cel in &key_cels {
        let dimensions = if cel.target == "whole_character" {
            master.canvas
        } else {
            let row = trim_by_name.get(&cel.target).ok_or_else(|| {
                validation(format!("key cel target '{}' has no trim row", cel.target))
            })?;
            [row.trim[2], row.trim[3]]
        };
        assets.import(
            &mut document,
            &manifest.character_id,
            &rig.rig_id,
            &cel.asset,
            dimensions,
            &asset_bytes,
        )?;
    }

    let whole_ranges: Vec<(u32, u32)> = key_cels
        .iter()
        .filter(|cel| cel.target == "whole_character")
        .map(|cel| (cel.start_frame, cel.end_frame))
        .collect();
    let mut part_ranges: BTreeMap<String, Vec<(u32, u32)>> = BTreeMap::new();
    for cel in key_cels.iter().filter(|cel| cel.target != "whole_character") {
        let target =
            canonical.names.get(&cel.target).cloned().unwrap_or_else(|| cel.target.clone());
        part_ranges.entry(target).or_default().push((cel.start_frame, cel.end_frame));
    }

    let mut bindings = BTreeMap::new();
    for name in &order {
        let part = canonical_parts.get(name).expect("ordered canonical part");
        let row = trim_by_name.get(name).ok_or_else(|| {
            validation(format!("canonical part '{name}' has no trim row"))
        })?;
        let joint = *joints.get(name).expect("joint built");
        let asset_key = canonical_asset_path(&row.asset)?;
        let asset = *assets
            .ids
            .get(&asset_key)
            .ok_or_else(|| validation(format!("asset '{}' was not imported", row.asset)))?;
        let center = trim_center(row.trim);
        let translation =
            to_world_delta(center, part.pivot_px, units_per_pixel, clip_scale);
        let scale = [
            row.trim[2] as f64 * units_per_pixel * clip_scale / 2.0,
            row.trim[3] as f64 * units_per_pixel * clip_scale / 2.0,
        ];
        let mut ranges = part_ranges.get(name).cloned().unwrap_or_default();
        if !part.persistent {
            ranges.extend(whole_ranges.iter().copied());
        }
        let visible = visibility_track(true, &ranges, options.frame_rate)?;
        let art =
            stable_node_id(&manifest.character_id, &rig.rig_id, &format!("art:{name}"));
        insert_node(
            &mut scene,
            &mut node_keys,
            art,
            &format!("art:{name}"),
            NodeData {
                name: name.clone(),
                parent: Some(joint),
                asset: Some(asset),
                properties: art_properties(translation, scale, part.z as f64, visible),
            },
        )?;
        bindings.insert(art, ArtBinding { bone: joint });
        if let Some(group) = &part.swap_group {
            let mut members: Vec<_> = master
                .parts
                .iter()
                .filter(|member| member.swap_group.as_ref() == Some(group))
                .collect();
            members.sort_by(|a, b| {
                b.neutral.cmp(&a.neutral).then_with(|| a.name.cmp(&b.name))
            });
            let mut entries = BTreeMap::new();
            for (index, member) in members.into_iter().enumerate() {
                let variant_row = trim_by_name.get(&member.name).ok_or_else(|| {
                    validation(format!("swap variant '{}' has no trim row", member.name))
                })?;
                let variant_key = canonical_asset_path(&variant_row.asset)?;
                let variant_asset = *assets.ids.get(&variant_key).ok_or_else(|| {
                    validation(format!(
                        "swap asset '{}' was not imported",
                        variant_row.asset
                    ))
                })?;
                let variant_translation = to_world_delta(
                    trim_center(variant_row.trim),
                    part.pivot_px,
                    units_per_pixel,
                    clip_scale,
                );
                let variant_scale = [
                    variant_row.trim[2] as f64 * units_per_pixel * clip_scale / 2.0,
                    variant_row.trim[3] as f64 * units_per_pixel * clip_scale / 2.0,
                ];
                let delta = if member.name == *name {
                    CelLocalDelta::default()
                } else {
                    CelLocalDelta {
                        translation_x: variant_translation[0] - translation[0],
                        translation_y: variant_translation[1] - translation[1],
                        rotation: 0.0,
                        scale_x: variant_scale[0] / scale[0],
                        scale_y: variant_scale[1] / scale[1],
                    }
                };
                entries.insert(
                    index as i64,
                    CelEntry {
                        name: Some(member.name.clone()),
                        asset: variant_asset,
                        delta,
                    },
                );
            }
            scene.cel_tables.insert(art, CelTable { entries });
        }
    }

    let whole_z =
        canonical_parts.values().map(|part| part.z).max().unwrap_or(0).saturating_add(1);
    for cel in &key_cels {
        let asset_key = canonical_asset_path(&cel.asset)?;
        let asset = *assets.ids.get(&asset_key).ok_or_else(|| {
            validation(format!("key cel asset '{}' was not imported", cel.asset))
        })?;
        let (parent_bone, translation, scale, z) = if cel.target == "whole_character" {
            let center = [master.canvas[0] as f64 / 2.0, master.canvas[1] as f64 / 2.0];
            (
                rig_root_node,
                to_world_delta(center, master.root_origin_px, units_per_pixel, clip_scale),
                [
                    master.canvas[0] as f64 * units_per_pixel * clip_scale / 2.0,
                    master.canvas[1] as f64 * units_per_pixel * clip_scale / 2.0,
                ],
                whole_z as f64,
            )
        } else {
            let joint_target = canonical
                .names
                .get(&cel.target)
                .cloned()
                .unwrap_or_else(|| cel.target.clone());
            let part = canonical_parts.get(&joint_target).ok_or_else(|| {
                validation(format!("key cel target '{}' is not canonical", cel.target))
            })?;
            let row = trim_by_name.get(&cel.target).ok_or_else(|| {
                validation(format!("key cel target '{}' has no trim row", cel.target))
            })?;
            (
                *joints.get(&joint_target).expect("target joint built"),
                to_world_delta(
                    trim_center(row.trim),
                    part.pivot_px,
                    units_per_pixel,
                    clip_scale,
                ),
                [
                    row.trim[2] as f64 * units_per_pixel * clip_scale / 2.0,
                    row.trim[3] as f64 * units_per_pixel * clip_scale / 2.0,
                ],
                part.z as f64,
            )
        };
        let visible = visibility_track(
            false,
            &[(cel.start_frame, cel.end_frame)],
            options.frame_rate,
        )?;
        let key = format!("keycel:{}:{}:{}", cel.target, cel.start_frame, cel.end_frame);
        let art = stable_node_id(&manifest.character_id, &rig.rig_id, &key);
        insert_node(
            &mut scene,
            &mut node_keys,
            art,
            &key,
            NodeData {
                name: key.clone(),
                parent: Some(parent_bone),
                asset: Some(asset),
                properties: art_properties(translation, scale, z, visible),
            },
        )?;
        bindings.insert(art, ArtBinding { bone: parent_bone });
    }

    let binding = CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: stable_uuid(&manifest.character_id, &rig.rig_id, "rig"),
        root: rig_root_node,
        bones,
        sockets: BTreeMap::new(),
        bindings,
        skins: BTreeMap::new(),
        chains: BTreeMap::new(),
        targets: BTreeMap::new(),
        contacts: BTreeMap::new(),
        pelvis_correction_limit_world: 0.0,
        mechanic: None,
        face: None,
    };
    scene.characters.insert(owner_node, binding);
    document.scenes.insert(options.scene_id, scene);
    let document_hash = document_hash(&document)?;
    let mut objects: Vec<_> = assets.objects.into_values().collect();
    objects.sort_by_key(|item| item.0.canonical_bytes());

    Ok(CharacterPackBuild {
        document,
        objects,
        document_hash,
        owner_node,
        rig_root_node,
        imported_rig: rig.rig_id.clone(),
        imported_rigs: vec![rig.rig_id.clone()],
        skipped_variants: canonical.skipped_variants.clone(),
    })
}

pub fn import_character_pack_rigs(
    manifest: &CharacterPackManifest,
    rigs: &[CharacterPackRigInput<'_>],
    asset_bytes: &BTreeMap<String, Vec<u8>>,
    options: CharacterPackImportOptions,
) -> ProjectResult<CharacterPackBuild> {
    if rigs.is_empty() {
        return Err(validation("character pack contains no rigs"));
    }
    if options.rig_id.is_some() {
        return Err(validation("all-rig import does not accept a single-rig selector"));
    }
    let mut supplied = BTreeMap::new();
    for input in rigs {
        if supplied.insert(input.rig.rig_id.as_str(), *input).is_some() {
            return Err(validation(format!(
                "duplicate supplied rig '{}'",
                input.rig.rig_id
            )));
        }
    }
    let mut expected: Vec<_> = manifest.rigs.iter().collect();
    expected.sort_by(|a, b| a.rig_id.cmp(&b.rig_id));
    if expected.len() != supplied.len()
        || expected.iter().any(|rig| !supplied.contains_key(rig.rig_id.as_str()))
    {
        return Err(validation(
            "all-rig import requires exactly the rigs listed in pack.json",
        ));
    }
    if rigs.len() == 1 {
        return import_character_pack(
            manifest,
            rigs[0].rig,
            rigs[0].master,
            rigs[0].trim,
            asset_bytes,
            options,
        );
    }

    let default_entry = manifest
        .rigs
        .iter()
        .find(|rig| rig.rig_id == manifest.default_rig)
        .ok_or_else(|| validation("pack default rig is absent from manifest"))?;
    let default_input = supplied
        .get(default_entry.rig_id.as_str())
        .copied()
        .ok_or_else(|| validation("pack default rig was not supplied"))?;
    let mut ordered = vec![default_input];
    ordered.extend(
        expected
            .iter()
            .filter(|rig| rig.rig_id != manifest.default_rig)
            .map(|rig| *supplied.get(rig.rig_id.as_str()).expect("supplied rig checked")),
    );

    let mut build_options = options.clone();
    build_options.scene_name = Some(
        options
            .scene_name
            .clone()
            .unwrap_or_else(|| format!("{} / multi-rig", manifest.character_id)),
    );
    build_options.rig_id = Some(default_input.rig.rig_id.clone());
    let mut base = import_character_pack(
        manifest,
        default_input.rig,
        default_input.master,
        default_input.trim,
        asset_bytes,
        build_options.clone(),
    )?;
    let base_owner_y = owner_translation_y(&base.document, base.owner_node)?;
    let scene_id = options.scene_id;
    let mut scene = base
        .document
        .scenes
        .remove(&scene_id)
        .ok_or_else(|| validation("imported default scene is missing"))?;
    let default_rig_id = scene.characters[&base.owner_node].rig_id;
    scene.nodes.get_mut(&base.owner_node).expect("default owner").properties.insert(
        PROPERTY_CHARACTER_RIG.into(),
        PropertyTrack::new(Some(PropertyValue::Text(default_rig_id.to_string()))),
    );

    let mut imported_rigs = vec![default_input.rig.rig_id.clone()];
    let mut objects: BTreeMap<[u8; 32], (ContentHash, Vec<u8>)> =
        base.objects.iter().map(|(hash, bytes)| (hash.0, (*hash, bytes.clone()))).collect();
    for input in ordered.into_iter().skip(1) {
        let mut variant_options = build_options.clone();
        variant_options.rig_id = Some(input.rig.rig_id.clone());
        let variant = import_character_pack(
            manifest,
            input.rig,
            input.master,
            input.trim,
            asset_bytes,
            variant_options,
        )?;
        let variant_owner_y = owner_translation_y(&variant.document, variant.owner_node)?;
        let variant_scene = variant
            .document
            .scenes
            .get(&scene_id)
            .ok_or_else(|| validation("imported variant scene is missing"))?;
        let binding = variant_scene
            .characters
            .get(&variant.owner_node)
            .ok_or_else(|| validation("imported variant binding is missing"))?;
        if binding.rig_id == default_rig_id {
            return Err(validation("duplicate default rig identity"));
        }
        scene
            .character_variants
            .entry(base.owner_node)
            .or_default()
            .insert(binding.rig_id, binding.clone());

        for entry in variant.document.assets.records.values() {
            base.document
                .assets
                .insert(entry.clone())
                .map_err(|error| validation(format!("merge variant asset: {error}")))?;
        }
        for (hash, bytes) in variant.objects {
            if let Some((_, existing)) = objects.get(&hash.0) {
                if existing != &bytes {
                    return Err(validation("content hash collision while merging rigs"));
                }
            } else {
                objects.insert(hash.0, (hash, bytes));
            }
        }
        for (id, mut node) in variant_scene.nodes.clone() {
            if id == variant.owner_node {
                continue;
            }
            if node.parent == Some(variant.owner_node) {
                node.parent = Some(base.owner_node);
            }
            if id == variant.rig_root_node {
                node.properties.insert(
                    PROPERTY_TRANSLATION_Y.into(),
                    float_track(variant_owner_y - base_owner_y),
                );
            }
            if scene.nodes.insert(id, node).is_some() {
                return Err(validation(format!(
                    "deterministic node collision while merging rig '{}'",
                    input.rig.rig_id
                )));
            }
        }
        for (id, table) in &variant_scene.cel_tables {
            if scene.cel_tables.insert(*id, table.clone()).is_some() {
                return Err(validation(format!(
                    "deterministic cel-table collision while merging rig '{}'",
                    input.rig.rig_id
                )));
            }
        }
        imported_rigs.push(input.rig.rig_id.clone());
    }

    base.document.scenes.insert(scene_id, scene);
    base.objects = objects.into_values().collect();
    base.objects.sort_by_key(|item| item.0.canonical_bytes());
    base.imported_rigs = imported_rigs;
    base.document_hash = document_hash(&base.document)?;
    Ok(base)
}

fn owner_translation_y(document: &ProjectDocument, owner: NodeId) -> ProjectResult<f64> {
    let node = document
        .scenes
        .values()
        .flat_map(|scene| scene.nodes.get(&owner))
        .next()
        .ok_or_else(|| validation("imported owner node is missing"))?;
    let track = node
        .properties
        .get(PROPERTY_TRANSLATION_Y)
        .ok_or_else(|| validation("imported owner has no vertical placement"))?;
    match &track.default {
        Some(PropertyValue::Float(value)) if finite(*value) => Ok(*value),
        _ => Err(validation("imported owner vertical placement is invalid")),
    }
}

#[derive(Debug)]
struct CanonicalParts {
    names: BTreeMap<String, String>,
    skipped_variants: Vec<String>,
}

fn canonical_parts_map<'a>(
    master: &'a CharacterPackMasterSpec,
    canonical: &CanonicalParts,
) -> ProjectResult<BTreeMap<String, &'a CharacterPackPart>> {
    let mut parts = BTreeMap::new();
    for part in &master.parts {
        if canonical.names.get(&part.name) == Some(&part.name) {
            parts.insert(part.name.clone(), part);
        }
    }
    if parts.is_empty() {
        return Err(validation("character pack has no importable parts"));
    }
    Ok(parts)
}

fn topological_order(
    parts: &BTreeMap<String, &CharacterPackPart>,
    canonical: &CanonicalParts,
) -> ProjectResult<Vec<String>> {
    let mut indegree: BTreeMap<String, usize> =
        parts.keys().map(|name| (name.clone(), 0)).collect();
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, part) in parts {
        if part.parent == "character_root" {
            continue;
        }
        let parent = canonical.names.get(&part.parent).cloned().ok_or_else(|| {
            validation(format!("part '{name}' has missing parent '{}'", part.parent))
        })?;
        *indegree.get_mut(name).expect("part indegree") += 1;
        children.entry(parent).or_default().push(name.clone());
    }
    for names in children.values_mut() {
        names.sort();
    }
    let mut ready: BTreeSet<String> = indegree
        .iter()
        .filter_map(|(name, degree)| (*degree == 0).then_some(name.clone()))
        .collect();
    let mut order = Vec::with_capacity(parts.len());
    while let Some(name) = ready.pop_first() {
        order.push(name.clone());
        if let Some(names) = children.get(&name) {
            for child in names {
                let degree = indegree.get_mut(child).expect("child indegree");
                *degree -= 1;
                if *degree == 0 {
                    ready.insert(child.clone());
                }
            }
        }
    }
    if order.len() != parts.len() {
        return Err(validation("character-pack hierarchy contains a cycle"));
    }
    Ok(order)
}

fn wire_limit(
    part: &CharacterPackPart,
    master: &CharacterPackMasterSpec,
) -> ProjectResult<WireJointLimit> {
    let Some(limit) = master.joint_limits.get(&part.name) else {
        return if part.articulated && part.parent != "character_root" {
            Err(validation(format!("articulated part '{}' has no joint limit", part.name)))
        } else {
            Ok(WireJointLimit::Free)
        };
    };
    let mut min = limit.min_deg.to_radians() * master.rotation_sign as f64;
    let mut max = limit.max_deg.to_radians() * master.rotation_sign as f64;
    if min > max {
        std::mem::swap(&mut min, &mut max);
    }
    if !finite(min) || !finite(max) || min >= max {
        return Err(validation(format!("part '{}' has invalid joint limits", part.name)));
    }
    Ok(WireJointLimit::Revolute { min, max })
}

fn validated_key_cels(
    master: &CharacterPackMasterSpec,
    canonical: &CanonicalParts,
    trim: &BTreeMap<String, &CharacterPackTrimRow>,
) -> ProjectResult<Vec<CharacterPackKeyCel>> {
    let mut cels = master.key_cels.clone();
    cels.sort_by(|a, b| {
        a.start_frame
            .cmp(&b.start_frame)
            .then(a.end_frame.cmp(&b.end_frame))
            .then(a.target.cmp(&b.target))
            .then(a.asset.cmp(&b.asset))
    });
    for cel in &cels {
        if cel.start_frame >= cel.end_frame || cel.asset.trim().is_empty() {
            return Err(validation(format!(
                "key cel for '{}' has an invalid range or asset",
                cel.target
            )));
        }
        if cel.target != "whole_character"
            && !canonical.names.contains_key(&cel.target)
            && !trim.contains_key(&cel.target)
        {
            return Err(validation(format!("key cel target '{}' is missing", cel.target)));
        }
    }
    Ok(cels)
}

fn trim_rows(
    trim: &CharacterPackTrimTable,
) -> ProjectResult<BTreeMap<String, &CharacterPackTrimRow>> {
    let mut rows = BTreeMap::new();
    for row in &trim.parts {
        if rows.insert(row.part.clone(), row).is_some() {
            return Err(validation(format!("duplicate trim row '{}'", row.part)));
        }
    }
    Ok(rows)
}

fn canonical_asset_bytes(
    assets: &BTreeMap<String, Vec<u8>>,
) -> ProjectResult<BTreeMap<String, Vec<u8>>> {
    let mut canonical = BTreeMap::new();
    for (path, bytes) in assets {
        let key = canonical_asset_path(path)?;
        if let Some(existing) = canonical.get(&key) {
            if existing != bytes {
                return Err(validation(format!(
                    "asset path aliases for '{key}' carry different bytes"
                )));
            }
        } else {
            canonical.insert(key, bytes.clone());
        }
    }
    Ok(canonical)
}

#[derive(Default)]
struct AssetImporter {
    ids: BTreeMap<String, AssetId>,
    dimensions: BTreeMap<String, [u32; 2]>,
    id_paths: BTreeMap<AssetId, String>,
    objects: BTreeMap<[u8; 32], (ContentHash, Vec<u8>)>,
}

impl AssetImporter {
    fn import(
        &mut self,
        document: &mut ProjectDocument,
        character_id: &str,
        rig_id: &str,
        path: &str,
        expected: [u32; 2],
        asset_bytes: &BTreeMap<String, Vec<u8>>,
    ) -> ProjectResult<AssetId> {
        let path = canonical_asset_path(path)?;
        if let Some(id) = self.ids.get(&path) {
            if self.dimensions.get(&path) == Some(&expected) {
                return Ok(*id);
            }
            return Err(validation(format!(
                "asset '{path}' is reused with different dimensions"
            )));
        }
        let bytes = asset_bytes
            .get(&path)
            .ok_or_else(|| validation(format!("missing asset bytes for '{path}'")))?;
        let info = inspect_png_rgba8(bytes)
            .map_err(|error| validation(format!("inspect asset '{path}': {error}")))?;
        if !info.srgb {
            return Err(validation(format!("asset '{path}' has no sRGB chunk")));
        }
        let image = decode_png_rgba8(bytes)
            .map_err(|error| validation(format!("decode asset '{path}': {error}")))?;
        if [image.width, image.height] != expected {
            return Err(validation(format!(
                "asset '{path}' is {}x{}, expected {}x{}",
                image.width, image.height, expected[0], expected[1]
            )));
        }
        let stats = alpha_stats(&image);
        if stats.bounds.is_none() {
            return Err(validation(format!("asset '{path}' is fully transparent")));
        }
        if stats.zero_alpha_rgb != 0 {
            return Err(validation(format!(
                "asset '{path}' has zero-alpha RGB contamination"
            )));
        }
        let mut hasher = StreamingHasher::new();
        hasher.update(bytes);
        let content_hash = hasher.finalize();
        let asset_id = stable_asset_id(character_id, rig_id, &path);
        if self.id_paths.insert(asset_id, path.to_string()).is_some() {
            return Err(validation(format!(
                "deterministic asset id collision for '{path}'"
            )));
        }
        let entry = AssetManifestEntry::new(
            asset_id,
            content_hash,
            bytes.len() as u64,
            AssetKind::Image,
            1,
            Vec::new(),
            path.clone(),
        )
        .map_err(|error| validation(format!("asset manifest entry '{path}': {error}")))?;
        document
            .assets
            .insert(entry)
            .map_err(|error| validation(format!("insert asset '{path}': {error}")))?;
        self.ids.insert(path.clone(), asset_id);
        self.dimensions.insert(path.clone(), expected);
        self.objects.entry(content_hash.0).or_insert_with(|| (content_hash, bytes.clone()));
        Ok(asset_id)
    }
}

fn root_properties(
    master: &CharacterPackMasterSpec,
    units_per_pixel: f64,
    clip_scale: f64,
) -> ProjectResult<BTreeMap<String, PropertyTrack>> {
    let ground_world = master.reference_ground_offset_px * units_per_pixel;
    let root_world = ground_world
        - (master.ground_y_px - master.root_origin_px[1]) * units_per_pixel * clip_scale;
    let mut properties = BTreeMap::new();
    properties.insert(PROPERTY_TRANSLATION_X.into(), float_track(0.0));
    properties.insert(PROPERTY_TRANSLATION_Y.into(), float_track(root_world));
    Ok(properties)
}

fn translation_properties(translation: [f64; 2]) -> BTreeMap<String, PropertyTrack> {
    let mut properties = BTreeMap::new();
    properties.insert(PROPERTY_TRANSLATION_X.into(), float_track(translation[0]));
    properties.insert(PROPERTY_TRANSLATION_Y.into(), float_track(translation[1]));
    properties
}

fn art_properties(
    translation: [f64; 2],
    scale: [f64; 2],
    z: f64,
    visible: PropertyTrack,
) -> BTreeMap<String, PropertyTrack> {
    let mut properties = translation_properties(translation);
    properties.insert(PROPERTY_SCALE_X.into(), float_track(scale[0]));
    properties.insert(PROPERTY_SCALE_Y.into(), float_track(scale[1]));
    properties.insert(PROPERTY_Z.into(), float_track(z));
    properties.insert(PROPERTY_VISIBLE.into(), visible);
    properties
}

fn float_track(value: f64) -> PropertyTrack {
    PropertyTrack::new(Some(PropertyValue::Float(value)))
}

fn visibility_track(
    default: bool,
    ranges: &[(u32, u32)],
    rate: FrameRate,
) -> ProjectResult<PropertyTrack> {
    let mut ranges = ranges.to_vec();
    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        if pair[1].0 < pair[0].1 {
            return Err(validation("visibility ranges overlap"));
        }
    }
    let mut track = PropertyTrack::new(Some(PropertyValue::Bool(default)));
    if ranges.first().is_some_and(|(start, _)| *start > 0) {
        track.upsert_key(PropertyKey {
            time: frame_time(0, rate)?,
            value: PropertyValue::Bool(default),
            easing: Easing::Step,
        });
    }
    for (start, end) in ranges {
        track.upsert_key(PropertyKey {
            time: frame_time(start, rate)?,
            value: PropertyValue::Bool(!default),
            easing: Easing::Step,
        });
        track.upsert_key(PropertyKey {
            time: frame_time(end, rate)?,
            value: PropertyValue::Bool(default),
            easing: Easing::Step,
        });
    }
    Ok(track)
}

fn frame_time(frame: u32, rate: FrameRate) -> ProjectResult<Rational> {
    Rational::new(i128::from(frame) * i128::from(rate.den), i128::from(rate.num))
        .map_err(|error| validation(format!("invalid key-cel frame time: {error}")))
}

fn trim_center(trim: [u32; 4]) -> [f64; 2] {
    [trim[0] as f64 + trim[2] as f64 / 2.0, trim[1] as f64 + trim[3] as f64 / 2.0]
}

fn to_world_delta(
    from: [f64; 2],
    to: [f64; 2],
    units_per_pixel: f64,
    clip_scale: f64,
) -> [f64; 2] {
    [
        (from[0] - to[0]) * units_per_pixel * clip_scale,
        (from[1] - to[1]) * units_per_pixel * clip_scale,
    ]
}

fn insert_node(
    scene: &mut SceneData,
    keys: &mut BTreeMap<NodeId, String>,
    id: NodeId,
    key: &str,
    node: NodeData,
) -> ProjectResult<()> {
    if keys.insert(id, key.to_string()).is_some() {
        return Err(validation(format!("deterministic node id collision for '{key}'")));
    }
    scene.nodes.insert(id, node);
    Ok(())
}

fn stable_node_id(character_id: &str, rig_id: &str, key: &str) -> NodeId {
    NodeId::from_u128(stable_u128(character_id, rig_id, key))
}

fn stable_asset_id(character_id: &str, rig_id: &str, key: &str) -> AssetId {
    AssetId::from_u128(stable_u128(character_id, rig_id, &format!("asset:{key}")))
}

fn stable_uuid(character_id: &str, rig_id: &str, key: &str) -> Uuid {
    Uuid::from_u128(stable_u128(character_id, rig_id, key))
}

fn stable_u128(character_id: &str, rig_id: &str, key: &str) -> u128 {
    let mut payload = Vec::new();
    character_id.to_string().append_canonical(&mut payload);
    rig_id.to_string().append_canonical(&mut payload);
    key.to_string().append_canonical(&mut payload);
    let hash = domain_hash(ID_DOMAIN, &payload);
    let value = u128::from_le_bytes(hash[..16].try_into().expect("16 digest bytes"));
    if value == 0 {
        1
    } else {
        value
    }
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
    use crate::schema::character::WireJointLimit;
    use crate::schema::character_pack::{
        CharacterPackJointLimit, CharacterPackReference, CHARACTER_PACK_SCHEMA_VERSION,
        CHARACTER_PACK_TRIM_SCHEMA_VERSION,
    };
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    const CANVAS: [u32; 2] = [64, 128];
    const UPP: f64 = 10.0 / 128.0;

    struct Fixture {
        manifest: CharacterPackManifest,
        rig: CharacterPackRig,
        master: CharacterPackMasterSpec,
        trim: CharacterPackTrimTable,
        assets: BTreeMap<String, Vec<u8>>,
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        !crc
    }

    fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, Rgba(rgba));
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).expect("encode PNG");
        let plain = bytes.into_inner();
        let mut out = plain[..33].to_vec();
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(b"sRGB");
        out.push(0);
        let crc = crc32(b"sRGB\0");
        out.extend_from_slice(&crc.to_be_bytes());
        out.extend_from_slice(&plain[33..]);
        out
    }

    fn row(
        part: &str,
        asset: &str,
        trim: [u32; 4],
        pivot: [f64; 2],
    ) -> CharacterPackTrimRow {
        let center = trim_center(trim);
        CharacterPackTrimRow {
            part: part.into(),
            source: format!("masters/{part}.png"),
            asset: asset.into(),
            canvas: CANVAS,
            trim,
            pivot,
            opaque_pixels: trim[2] as u64 * trim[3] as u64,
            offset_px: [center[0] - pivot[0], center[1] - pivot[1]],
            scale_units: [trim[2] as f64 * UPP, trim[3] as f64 * UPP],
        }
    }

    fn fixture() -> Fixture {
        let manifest = CharacterPackManifest {
            schema_version: CHARACTER_PACK_SCHEMA_VERSION,
            character_id: "test_character".into(),
            default_rig: "side_combat".into(),
            rigs: vec![CharacterPackRig {
                rig_id: "side_combat".into(),
                path: "rigs/side_combat".into(),
                view: "side".into(),
                facing: "+x".into(),
            }],
            mirror_policy: "mirror_ok".into(),
            alpha_mode: "straight".into(),
            reference: CharacterPackReference {
                turnaround: "reference/turnaround.png".into(),
                expression: "reference/expression.png".into(),
            },
        };
        let rig = manifest.rigs[0].clone();
        let master = CharacterPackMasterSpec {
            schema_version: CHARACTER_PACK_SCHEMA_VERSION,
            rig_id: rig.rig_id.clone(),
            canvas: CANVAS,
            root_origin_px: [32.0, 128.0],
            ground_y_px: 120.0,
            rotation_sign: -1,
            reference_viewport: [128, 128],
            reference_clip_scale: 0.5,
            reference_ground_offset_px: 5.0,
            reference_jump_lift_screen_px: 2.0,
            parts: vec![
                CharacterPackPart {
                    name: "contact_shadow".into(),
                    parent: "character_root".into(),
                    pivot_px: [32.0, 120.0],
                    length_px: 0.0,
                    z: 0,
                    swap_group: None,
                    neutral: true,
                    articulated: false,
                    persistent: true,
                },
                CharacterPackPart {
                    name: "upper_torso".into(),
                    parent: "character_root".into(),
                    pivot_px: [32.0, 64.0],
                    length_px: 16.0,
                    z: 1,
                    swap_group: None,
                    neutral: true,
                    articulated: true,
                    persistent: false,
                },
                CharacterPackPart {
                    name: "forearm_near".into(),
                    parent: "upper_torso".into(),
                    pivot_px: [32.0, 80.0],
                    length_px: 20.0,
                    z: 2,
                    swap_group: None,
                    neutral: true,
                    articulated: true,
                    persistent: false,
                },
                CharacterPackPart {
                    name: "hand_open".into(),
                    parent: "forearm_near".into(),
                    pivot_px: [32.0, 100.0],
                    length_px: 20.0,
                    z: 3,
                    swap_group: Some("hand_near".into()),
                    neutral: true,
                    articulated: true,
                    persistent: false,
                },
                CharacterPackPart {
                    name: "hand_fist".into(),
                    parent: "forearm_near".into(),
                    pivot_px: [32.0, 100.0],
                    length_px: 20.0,
                    z: 3,
                    swap_group: Some("hand_near".into()),
                    neutral: false,
                    articulated: true,
                    persistent: false,
                },
            ],
            joint_limits: BTreeMap::from([
                (
                    "forearm_near".into(),
                    CharacterPackJointLimit { min_deg: -90.0, max_deg: 90.0 },
                ),
                (
                    "hand_open".into(),
                    CharacterPackJointLimit { min_deg: -45.0, max_deg: 45.0 },
                ),
                (
                    "hand_fist".into(),
                    CharacterPackJointLimit { min_deg: -45.0, max_deg: 45.0 },
                ),
            ]),
            key_cels: vec![CharacterPackKeyCel {
                target: "whole_character".into(),
                asset: "key_cels/whole.png".into(),
                start_frame: 2,
                end_frame: 4,
            }],
        };
        let trim = CharacterPackTrimTable {
            schema_version: CHARACTER_PACK_TRIM_SCHEMA_VERSION,
            rig_id: rig.rig_id.clone(),
            canvas: CANVAS,
            viewport: [128, 128],
            view_height_world: 10.0,
            units_per_pixel: UPP,
            parts: vec![
                row(
                    "contact_shadow",
                    "assets/contact_shadow.png",
                    [16, 116, 32, 8],
                    [32.0, 120.0],
                ),
                row(
                    "upper_torso",
                    "assets/upper_torso.png",
                    [16, 32, 32, 64],
                    [32.0, 64.0],
                ),
                row(
                    "forearm_near",
                    "assets/forearm_near.png",
                    [16, 64, 32, 32],
                    [32.0, 80.0],
                ),
                row("hand_open", "assets/hand_open.png", [16, 96, 32, 8], [32.0, 100.0]),
                row("hand_fist", "assets/hand_fist.png", [16, 96, 32, 8], [32.0, 100.0]),
            ],
        };
        let assets = BTreeMap::from([
            ("assets/contact_shadow.png".into(), png(32, 8, [0, 0, 0, 120])),
            ("assets/upper_torso.png".into(), png(32, 64, [80, 120, 160, 255])),
            ("assets/forearm_near.png".into(), png(32, 32, [160, 80, 80, 255])),
            ("assets/hand_open.png".into(), png(32, 8, [200, 160, 120, 255])),
            ("assets/hand_fist.png".into(), png(32, 8, [120, 160, 200, 255])),
            ("key_cels/whole.png".into(), png(64, 128, [90, 100, 110, 255])),
        ]);
        Fixture { manifest, rig, master, trim, assets }
    }

    fn options() -> CharacterPackImportOptions {
        CharacterPackImportOptions {
            project_id: ProjectId::from_u128(100),
            scene_id: SceneId::from_u128(200),
            frame_rate: FrameRate::new(24, 1).expect("frame rate"),
            rig_id: None,
            clip_scale: None,
            scene_name: None,
        }
    }

    fn import(fixture: &Fixture) -> ProjectResult<CharacterPackBuild> {
        import_character_pack(
            &fixture.manifest,
            &fixture.rig,
            &fixture.master,
            &fixture.trim,
            &fixture.assets,
            options(),
        )
    }

    #[test]
    fn imports_all_rigs_on_one_actor_with_deterministic_variants() {
        let mut base_fixture = fixture();
        let mut variant = fixture();
        variant.rig.rig_id = "front".into();
        variant.rig.path = "rigs/front".into();
        variant.master.rig_id = "front".into();
        variant.trim.rig_id = "front".into();
        base_fixture.manifest.rigs.push(variant.rig.clone());
        let inputs = [
            CharacterPackRigInput {
                rig: &base_fixture.rig,
                master: &base_fixture.master,
                trim: &base_fixture.trim,
            },
            CharacterPackRigInput {
                rig: &variant.rig,
                master: &variant.master,
                trim: &variant.trim,
            },
        ];
        let first = import_character_pack_rigs(
            &base_fixture.manifest,
            &inputs,
            &base_fixture.assets,
            options(),
        )
        .expect("all-rig import");
        let second = import_character_pack_rigs(
            &base_fixture.manifest,
            &inputs,
            &base_fixture.assets,
            options(),
        )
        .expect("repeat all-rig import");
        assert_eq!(first.document, second.document);
        assert_eq!(first.document_hash, second.document_hash);
        assert_eq!(first.imported_rigs, vec!["side_combat", "front"]);
        let scene = first.document.scenes.get(&options().scene_id).unwrap();
        assert_eq!(scene.characters.len(), 1);
        assert_eq!(
            scene.characters[&first.owner_node].rig_id,
            stable_uuid("test_character", "side_combat", "rig")
        );
        assert_eq!(scene.character_variants[&first.owner_node].len(), 1);
        assert_eq!(scene.nodes.len(), 21);
        assert_eq!(first.document.assets.records.len(), 12);
        assert_eq!(first.objects.len(), 6);
        let selector = &scene.nodes[&first.owner_node].properties[PROPERTY_CHARACTER_RIG];
        assert_eq!(
            selector.default,
            Some(PropertyValue::Text(
                scene.characters[&first.owner_node].rig_id.to_string()
            ))
        );
    }

    #[test]
    fn deterministic_project_and_scene_ids_are_stable_and_distinct() {
        let project = character_pack_project_id("character", "rig");
        let scene = character_pack_scene_id("character", "rig");
        assert_eq!(project, character_pack_project_id("character", "rig"));
        assert_eq!(scene, character_pack_scene_id("character", "rig"));
        assert_ne!(project.0, scene.0);
        assert!(!project.0.is_nil());
        assert!(!scene.0.is_nil());
    }

    #[test]
    fn imports_deterministically_with_assets_nodes_binding_and_key_cel_tracks() {
        let fixture = fixture();
        let first = import(&fixture).expect("first import");
        let second = import(&fixture).expect("second import");
        assert_eq!(first.document, second.document);
        assert_eq!(first.document_hash, second.document_hash);
        assert_eq!(first.objects, second.objects);
        let canonical = crate::canonical_json(&first.document).expect("canonical import");
        let restored = crate::parse_document(&canonical).expect("parse imported document");
        assert_eq!(restored, first.document);
        assert_eq!(first.imported_rig, "side_combat");
        assert!(first.skipped_variants.is_empty());
        assert_eq!(first.document.assets.records.len(), 6);
        assert_eq!(first.objects.len(), 6);

        let scene = first.document.scenes.get(&options().scene_id).expect("scene");
        assert_eq!(scene.nodes.len(), 11);
        let binding = scene.characters.get(&first.owner_node).expect("binding");
        assert_eq!(binding.bones.len(), 5);
        assert_eq!(binding.bindings.len(), 5);
        assert!(binding.sockets.is_empty());
        assert!(binding.chains.is_empty());
        assert!(binding.targets.is_empty());
        assert!(binding.contacts.is_empty());
        assert!(!binding.rig_id.is_nil());
        let hand_art = scene
            .nodes
            .iter()
            .find(|(_, node)| node.name == "hand_open")
            .expect("neutral hand art");
        assert!(!scene.nodes.values().any(|node| node.name == "hand_fist"));
        let hand_table = scene.cel_tables.get(hand_art.0).expect("hand cel table");
        assert_eq!(hand_table.entries.len(), 2);
        assert_eq!(hand_table.entries[&0].name.as_deref(), Some("hand_open"));
        assert_eq!(hand_table.entries[&1].name.as_deref(), Some("hand_fist"));
        assert!(hand_table.entries[&0].delta.is_identity());
        assert_ne!(hand_table.entries[&0].asset, hand_table.entries[&1].asset);
        let keycel = scene
            .nodes
            .values()
            .find(|node| node.name.starts_with("keycel:whole_character"))
            .expect("key-cel node");
        assert!(first
            .document
            .assets
            .records
            .values()
            .any(|entry| entry.display_name == "assets/hand_fist.png"));
        let base_visible = scene
            .nodes
            .values()
            .find(|node| node.name == "upper_torso")
            .expect("base art")
            .properties
            .get(PROPERTY_VISIBLE)
            .expect("base visibility");
        assert_eq!(base_visible.default, Some(PropertyValue::Bool(true)));
        assert_eq!(base_visible.keys.len(), 3);
        assert_eq!(base_visible.keys[0].value, PropertyValue::Bool(true));
        assert_eq!(base_visible.keys[1].value, PropertyValue::Bool(false));
        assert_eq!(base_visible.keys[2].value, PropertyValue::Bool(true));
        let key_visible =
            keycel.properties.get(PROPERTY_VISIBLE).expect("key-cel visibility");
        assert_eq!(key_visible.default, Some(PropertyValue::Bool(false)));
        assert_eq!(key_visible.keys.len(), 3);
        assert_eq!(key_visible.keys[0].value, PropertyValue::Bool(false));
        assert_eq!(key_visible.keys[1].value, PropertyValue::Bool(true));
        assert_eq!(key_visible.keys[2].value, PropertyValue::Bool(false));
        let shadow_visible = scene
            .nodes
            .values()
            .find(|node| node.name == "contact_shadow")
            .expect("persistent shadow")
            .properties
            .get(PROPERTY_VISIBLE)
            .expect("shadow visibility");
        assert_eq!(shadow_visible.default, Some(PropertyValue::Bool(true)));
        assert!(shadow_visible.keys.is_empty());

        let hand_bone = binding
            .bones
            .values()
            .find(|bone| matches!(bone.limit, WireJointLimit::Revolute { min, max } if (min + std::f64::consts::FRAC_PI_4).abs() < 1e-9 && (max - std::f64::consts::FRAC_PI_4).abs() < 1e-9))
            .expect("hand revolute limit");
        assert!(hand_bone.length > 0.0);
    }

    #[test]
    fn missing_asset_bytes_fail_without_a_partial_build() {
        let mut fixture = fixture();
        fixture.assets.remove("assets/hand_fist.png");
        let error = import(&fixture).expect_err("missing asset must fail");
        assert!(error.to_string().contains("missing asset bytes"));
    }

    #[test]
    fn reserved_synthetic_root_name_is_rejected() {
        let mut fixture = fixture();
        fixture.master.parts[1].name = "__rig_root__".into();
        fixture.trim.parts[1].part = "__rig_root__".into();
        let error = import(&fixture).expect_err("reserved part name");
        assert!(error.to_string().contains("invalid/reserved name"));
    }

    #[test]
    fn zero_length_articulated_bone_is_rejected() {
        let mut fixture = fixture();
        fixture.master.parts[3].length_px = 0.0;
        fixture.master.parts[4].length_px = 0.0;
        let error = import(&fixture).expect_err("zero bone length must fail");
        assert!(error.to_string().contains("positive length_px"));
    }

    #[test]
    fn swap_group_requires_exactly_one_neutral_member() {
        let mut fixture = fixture();
        fixture.master.parts[3].neutral = false;
        let error = import(&fixture).expect_err("ambiguous neutral swap must fail");
        assert!(error.to_string().contains("exactly one neutral"));
    }

    #[test]
    fn whole_character_key_cel_must_match_the_master_canvas() {
        let mut fixture = fixture();
        fixture.assets.insert("key_cels/whole.png".into(), png(63, 128, [1, 2, 3, 255]));
        let error = import(&fixture).expect_err("wrong key-cel dimensions must fail");
        assert!(error.to_string().contains("expected 64x128"));
    }

    #[test]
    fn overlapping_key_cels_are_rejected() {
        let mut fixture = fixture();
        fixture.master.key_cels.push(CharacterPackKeyCel {
            target: "whole_character".into(),
            asset: "key_cels/whole.png".into(),
            start_frame: 3,
            end_frame: 5,
        });
        let error = import(&fixture).expect_err("overlap must fail");
        assert!(error.to_string().contains("conflicting key cels overlap"));
    }

    #[test]
    fn concurrent_key_cels_for_different_parts_are_allowed() {
        let mut fixture = fixture();
        fixture.assets.insert("key_cels/hand.png".into(), png(32, 8, [1, 2, 3, 255]));
        fixture.assets.insert("key_cels/torso.png".into(), png(32, 64, [4, 5, 6, 255]));
        fixture.master.key_cels.push(CharacterPackKeyCel {
            target: "hand_fist".into(),
            asset: "key_cels/hand.png".into(),
            start_frame: 5,
            end_frame: 7,
        });
        fixture.master.key_cels.push(CharacterPackKeyCel {
            target: "upper_torso".into(),
            asset: "key_cels/torso.png".into(),
            start_frame: 5,
            end_frame: 7,
        });
        let build = import(&fixture).expect("concurrent part cels");
        let scene = build.document.scenes.get(&options().scene_id).expect("scene");
        assert_eq!(
            scene.nodes.values().filter(|node| node.name.starts_with("keycel:")).count(),
            3
        );
        let hand = scene
            .nodes
            .values()
            .find(|node| node.name == "hand_open")
            .expect("neutral hand");
        let visible = hand.properties.get(PROPERTY_VISIBLE).expect("hand visibility");
        assert!(visible
            .keys
            .iter()
            .any(|key| key.time == Rational::new(5, 24).expect("time")
                && key.value == PropertyValue::Bool(false)));
    }

    #[test]
    fn variant_target_key_cel_hides_the_neutral_member() {
        let mut fixture = fixture();
        fixture.assets.insert("key_cels/hand.png".into(), png(32, 8, [1, 2, 3, 255]));
        fixture.master.key_cels.push(CharacterPackKeyCel {
            target: "hand_fist".into(),
            asset: "key_cels/hand.png".into(),
            start_frame: 5,
            end_frame: 7,
        });
        let build = import(&fixture).expect("variant target cel");
        let scene = build.document.scenes.get(&options().scene_id).expect("scene");
        let hand = scene
            .nodes
            .values()
            .find(|node| node.name == "hand_open")
            .expect("neutral hand");
        let visible = hand.properties.get(PROPERTY_VISIBLE).expect("hand visibility");
        assert!(visible
            .keys
            .iter()
            .any(|key| key.time == Rational::new(5, 24).expect("time")
                && key.value == PropertyValue::Bool(false)));
        assert!(visible
            .keys
            .iter()
            .any(|key| key.time == Rational::new(7, 24).expect("time")
                && key.value == PropertyValue::Bool(true)));
    }

    #[test]
    fn swap_variant_cel_delta_uses_its_own_trim_and_scale() {
        let mut fixture = fixture();
        fixture.master.parts[4].pivot_px = [32.00001, 100.0];
        fixture.trim.parts[4].pivot = [32.00001, 100.0];
        fixture.trim.parts[4].trim = [16, 96, 16, 8];
        fixture.trim.parts[4].offset_px = [-8.00001, 0.0];
        fixture.trim.parts[4].scale_units = [16.0 * UPP, 8.0 * UPP];
        fixture.trim.parts[4].opaque_pixels = 128;
        fixture.assets.insert("assets/hand_fist.png".into(), png(16, 8, [7, 8, 9, 255]));
        let build = import(&fixture).expect("swap variant import");
        let scene = build.document.scenes.get(&options().scene_id).expect("scene");
        let art = scene
            .nodes
            .iter()
            .find(|(_, node)| node.name == "hand_open")
            .expect("hand art");
        let table = scene.cel_tables.get(art.0).expect("hand table");
        let delta = &table.entries[&1].delta;
        assert!((delta.translation_x + 8.0 * UPP * 0.5).abs() < 1e-9);
        assert_eq!(delta.translation_y, 0.0);
        assert_eq!(delta.scale_x, 0.5);
        assert_eq!(delta.scale_y, 1.0);
    }

    #[test]
    fn variant_key_cel_uses_the_named_variants_trim_and_scale() {
        let mut fixture = fixture();
        fixture.master.parts[4].pivot_px = [32.00001, 100.0];
        fixture.trim.parts[4].pivot = [32.00001, 100.0];
        fixture.trim.parts[4].trim = [16, 96, 16, 8];
        fixture.trim.parts[4].offset_px = [-8.00001, 0.0];
        fixture.trim.parts[4].scale_units = [16.0 * UPP, 8.0 * UPP];
        fixture.trim.parts[4].opaque_pixels = 128;
        fixture.assets.insert("assets/hand_fist.png".into(), png(16, 8, [7, 8, 9, 255]));
        fixture.assets.insert("key_cels/hand.png".into(), png(16, 8, [1, 2, 3, 255]));
        fixture.master.key_cels.push(CharacterPackKeyCel {
            target: "hand_fist".into(),
            asset: "key_cels/hand.png".into(),
            start_frame: 5,
            end_frame: 7,
        });
        let build = import(&fixture).expect("variant-sized key cel");
        let scene = build.document.scenes.get(&options().scene_id).expect("scene");
        let cel = scene
            .nodes
            .values()
            .find(|node| node.name.starts_with("keycel:hand_fist"))
            .expect("variant key cel");
        let scale = cel.properties.get(PROPERTY_SCALE_X).expect("scale").default.clone();
        assert_eq!(scale, Some(PropertyValue::Float(16.0 * UPP * 0.5 / 2.0)));
        let translation = cel
            .properties
            .get(PROPERTY_TRANSLATION_X)
            .expect("translation")
            .default
            .clone();
        assert_eq!(translation, Some(PropertyValue::Float(-8.0 * UPP * 0.5)));
    }

    #[test]
    fn part_key_cel_must_match_target_trim_dimensions() {
        let mut fixture = fixture();
        fixture.assets.insert("key_cels/hand.png".into(), png(31, 8, [1, 2, 3, 255]));
        fixture.master.key_cels.push(CharacterPackKeyCel {
            target: "hand_fist".into(),
            asset: "key_cels/hand.png".into(),
            start_frame: 5,
            end_frame: 7,
        });
        let error = import(&fixture).expect_err("wrong part-cel dimensions");
        assert!(error.to_string().contains("expected 32x8"));
    }

    #[test]
    fn canonical_asset_paths_deduplicate_aliases() {
        let mut fixture = fixture();
        fixture.trim.parts[4].asset = "assets/./hand_fist.png".into();
        let build = import(&fixture).expect("aliased path import");
        assert_eq!(build.document.assets.records.len(), 6);
        assert!(build
            .document
            .assets
            .records
            .values()
            .any(|entry| entry.display_name == "assets/hand_fist.png"));
    }

    #[test]
    fn conflicting_asset_path_aliases_are_rejected() {
        let mut fixture = fixture();
        fixture.assets.insert("assets/./hand_fist.png".into(), png(32, 8, [9, 9, 9, 255]));
        let error = import(&fixture).expect_err("conflicting aliases");
        assert!(error.to_string().contains("different bytes"));
    }

    #[test]
    fn importer_rejects_non_png_and_missing_srgb_assets() {
        let mut non_png = fixture();
        non_png.assets.insert("assets/hand_fist.png".into(), b"not a png".to_vec());
        let error = import(&non_png).expect_err("non-PNG asset");
        assert!(error.to_string().contains("inspect asset"));

        let mut fixture = fixture();
        let plain = fixture.assets.get("assets/hand_fist.png").expect("PNG").clone();
        let mut without_srgb = plain[..33].to_vec();
        without_srgb.extend_from_slice(&plain[46..]);
        fixture.assets.insert("assets/hand_fist.png".into(), without_srgb);
        let error = import(&fixture).expect_err("missing sRGB");
        assert!(error.to_string().contains("sRGB"));
    }

    #[test]
    fn units_per_pixel_underflow_is_rejected() {
        let mut fixture = fixture();
        fixture.trim.view_height_world = 1e-320;
        fixture.trim.units_per_pixel = 0.0;
        let error = import(&fixture).expect_err("underflow");
        assert!(error.to_string().contains("strictly positive"));
    }

    #[test]
    fn coincident_pivots_are_allowed_with_explicit_positive_lengths() {
        let mut fixture = fixture();
        for index in [3, 4] {
            fixture.master.parts[index].pivot_px = [32.0, 80.0];
            fixture.trim.parts[index].pivot = [32.0, 80.0];
            fixture.trim.parts[index].offset_px = [0.0, 20.0];
        }
        let build = import(&fixture).expect("coincident pivots with explicit lengths");
        assert_eq!(
            build.document.scenes.get(&options().scene_id).expect("scene").characters
                [&build.owner_node]
                .bones
                .len(),
            5
        );
    }

    #[test]
    fn logical_asset_id_survives_artwork_content_changes() {
        let fixture = fixture();
        let first = import(&fixture).expect("first import");
        let mut changed = fixture;
        changed.assets.insert("assets/hand_open.png".into(), png(32, 8, [1, 2, 3, 255]));
        let second = import(&changed).expect("second import");
        let id_for = |build: &CharacterPackBuild, name: &str| {
            build
                .document
                .assets
                .records
                .values()
                .find(|entry| entry.display_name == name)
                .expect("asset entry")
                .asset_id
        };
        assert_eq!(
            id_for(&first, "assets/hand_open.png"),
            id_for(&second, "assets/hand_open.png")
        );
        assert_ne!(first.document_hash, second.document_hash);
    }
}
