//! Multi-angle character rig variants and deterministic active-rig selection.

use crate::property::{PropertyValue, PROPERTY_CHARACTER_RIG};
use crate::schema::camera::ShotTransitionV1;
use crate::schema::character::CharacterBinding;
use crate::{Easing, FramePos, FrameRate, NodeId, ProjectError, ProjectResult, SceneData};
use anim_core::Rational;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RigInterval {
    pub start: Option<FramePos>,
    pub end: Option<FramePos>,
    pub rig_id: Uuid,
}

pub fn validate_character_variants(scene: &SceneData) -> ProjectResult<()> {
    let mut bone_owner: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    let mut art_owner: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    for (owner, default) in &scene.characters {
        validate_binding_ownership(
            default,
            *owner,
            scene,
            &mut bone_owner,
            &mut art_owner,
        )?;
        if let Some(variants) = scene.character_variants.get(owner) {
            if variants.is_empty() {
                return Err(validation(format!(
                    "character {owner} has an empty variant map"
                )));
            }
            validate_root_parent(default, *owner, scene)?;
            for art in default.bindings.keys() {
                if !descends_from(scene, *art, default.root) {
                    return Err(validation(format!(
                        "character {owner} art node {art} is outside default root {}",
                        default.root
                    )));
                }
            }
            let mut seen = BTreeSet::from([default.rig_id]);
            for (rig_id, binding) in variants {
                if rig_id.is_nil() || *rig_id != binding.rig_id || !seen.insert(*rig_id) {
                    return Err(validation(format!(
                        "character {owner} has a duplicate or mismatched variant rig id"
                    )));
                }
                validate_root_parent(binding, *owner, scene)?;
                validate_binding_ownership(
                    binding,
                    *owner,
                    scene,
                    &mut bone_owner,
                    &mut art_owner,
                )?;
                for art in binding.bindings.keys() {
                    if !descends_from(scene, *art, binding.root) {
                        return Err(validation(format!(
                            "character {owner} art node {art} is outside variant root {}",
                            binding.root
                        )));
                    }
                }
            }
            validate_selector_track(scene, *owner, default, variants)?;
            let uses_face = default.face.is_some()
                || variants.values().any(|binding| binding.face.is_some());
            if uses_face
                && (default.face.is_none()
                    || variants.values().any(|binding| binding.face.is_none()))
            {
                return Err(validation(format!(
                    "character {owner} face binding must be configured for every rig"
                )));
            }
        }
    }
    for owner in scene.character_variants.keys() {
        if !scene.characters.contains_key(owner) {
            return Err(validation(format!(
                "variant actor {owner} has no default binding"
            )));
        }
        if scene
            .combat
            .participants
            .values()
            .any(|participant| participant.entity == *owner)
        {
            return Err(validation(format!(
                "character {owner} has rig variants; combat participants require one stable rig"
            )));
        }
    }
    validate_cut_overrides(scene)?;
    Ok(())
}

fn validate_binding_ownership(
    binding: &CharacterBinding,
    owner: NodeId,
    scene: &SceneData,
    bone_owner: &mut BTreeMap<NodeId, NodeId>,
    art_owner: &mut BTreeMap<NodeId, NodeId>,
) -> ProjectResult<()> {
    binding.validate(owner, scene)?;
    for bone in binding.bones.keys() {
        if let Some(previous) = bone_owner.insert(*bone, owner) {
            return Err(validation(format!(
                "pivot node {bone} is already owned by character {previous}"
            )));
        }
    }
    for art in binding.bindings.keys() {
        if let Some(previous) = art_owner.insert(*art, owner) {
            return Err(validation(format!(
                "art node {art} is already owned by character {previous}"
            )));
        }
    }
    Ok(())
}

fn validate_root_parent(
    binding: &CharacterBinding,
    owner: NodeId,
    scene: &SceneData,
) -> ProjectResult<()> {
    if scene.nodes.get(&binding.root).and_then(|node| node.parent) != Some(owner) {
        return Err(validation(format!(
            "character {owner} variant root {} must be a direct child of the actor",
            binding.root
        )));
    }
    Ok(())
}

fn descends_from(scene: &SceneData, mut node: NodeId, root: NodeId) -> bool {
    loop {
        if node == root {
            return true;
        }
        let Some(parent) = scene.nodes.get(&node).and_then(|node| node.parent) else {
            return false;
        };
        node = parent;
    }
}

fn validate_selector_track(
    scene: &SceneData,
    owner: NodeId,
    default: &CharacterBinding,
    variants: &BTreeMap<Uuid, CharacterBinding>,
) -> ProjectResult<()> {
    let Some(node) = scene.nodes.get(&owner) else {
        return Err(validation(format!("selector actor {owner} is missing")));
    };
    let Some(track) = node.properties.get(PROPERTY_CHARACTER_RIG) else {
        return Ok(());
    };
    track.validate()?;
    if let Some(value) = &track.default {
        validate_selector_value(value, owner, default, variants)?;
    }
    for key in &track.keys {
        validate_selector_value(&key.value, owner, default, variants)?;
        if key.easing != Easing::Step {
            return Err(validation(format!(
                "character {owner} rig selector requires Step easing"
            )));
        }
    }
    Ok(())
}

fn validate_selector_value(
    value: &PropertyValue,
    owner: NodeId,
    default: &CharacterBinding,
    variants: &BTreeMap<Uuid, CharacterBinding>,
) -> ProjectResult<()> {
    let PropertyValue::Text(text) = value else {
        return Err(validation(format!("character {owner} rig selector must be Text")));
    };
    let rig_id = Uuid::parse_str(text)
        .map_err(|_| validation(format!("character {owner} has an invalid rig UUID")))?;
    if rig_id != default.rig_id && !variants.contains_key(&rig_id) {
        return Err(validation(format!(
            "character {owner} selector names unknown rig {rig_id}"
        )));
    }
    Ok(())
}

fn validate_cut_overrides(scene: &SceneData) -> ProjectResult<()> {
    for marker in &scene.markers {
        if let Some(rig_id) = marker.rig_override {
            if marker.kind != crate::MarkerKind::Cut {
                return Err(validation("rig overrides require a Cut marker"));
            }
            validate_override_actor(scene, marker.name.as_str(), rig_id)?;
        }
    }
    for shot in &scene.shot_board.shots {
        if let Some(rig_id) = shot.rig_override {
            let transitioning = scene.shot_board.shots.iter().any(|other| {
                matches!(
                    other.transition_out,
                    Some(
                        ShotTransitionV1::CrossFade { .. } | ShotTransitionV1::Wipe { .. }
                    )
                ) && shot.start >= other.start
                    && shot.start <= other.end
            });
            if transitioning {
                return Err(validation(format!(
                    "shot {} cannot switch rigs during a crossfade or wipe",
                    shot.id
                )));
            }
            validate_override_actor(scene, &shot.id.to_string(), rig_id)?;
        }
    }
    Ok(())
}

fn validate_override_actor(
    scene: &SceneData,
    label: &str,
    rig_id: Uuid,
) -> ProjectResult<()> {
    let mut matches = 0usize;
    for (owner, default) in &scene.characters {
        if default.rig_id == rig_id {
            matches += 1;
        }
        if scene
            .character_variants
            .get(owner)
            .is_some_and(|variants| variants.contains_key(&rig_id))
        {
            matches += 1;
        }
    }
    match matches {
        1 => Ok(()),
        0 => Err(validation(format!("{label} names unknown rig {rig_id}"))),
        _ => Err(validation(format!("{label} names ambiguous rig {rig_id}"))),
    }
}

pub fn resolve_active_rigs(
    scene: &SceneData,
    frame_rate: FrameRate,
    position: FramePos,
) -> ProjectResult<BTreeMap<NodeId, Uuid>> {
    let time = frame_rate
        .time_of(position)
        .map_err(|error| ProjectError::Validation(error.to_string()))?;
    let overrides = selector_candidates(scene, frame_rate)?;
    let mut active: BTreeMap<NodeId, Uuid> = BTreeMap::new();
    for (owner, default) in &scene.characters {
        let mut selected = default.rig_id;
        let mut selected_time = None;
        if scene.character_variants.contains_key(owner) {
            if let Some(track) = scene
                .nodes
                .get(owner)
                .and_then(|node| node.properties.get(PROPERTY_CHARACTER_RIG))
            {
                track.validate()?;
                if let Some(PropertyValue::Text(text)) = &track.default {
                    selected = parse_selected_rig(text, *owner, scene)?;
                }
                for key in &track.keys {
                    if key.easing != Easing::Step {
                        return Err(validation(format!(
                            "character {owner} rig selector requires Step easing"
                        )));
                    }
                    if key.time <= time
                        && selected_time.is_none_or(|previous| key.time >= previous)
                    {
                        let PropertyValue::Text(text) = &key.value else {
                            return Err(validation(format!(
                                "character {owner} rig selector must be Text"
                            )));
                        };
                        selected = parse_selected_rig(text, *owner, scene)?;
                        selected_time = Some(key.time);
                    }
                }
            }
        }
        let latest_override = overrides.iter().rfind(|(candidate_time, (_, _, rig))| {
            **candidate_time <= time && rig_belongs_to(scene, *owner, *rig)
        });
        if let Some((override_time, (_, _, override_rig))) = latest_override {
            if selected_time.is_none_or(|key_time| *override_time >= key_time) {
                selected = *override_rig;
            }
        }
        active.insert(*owner, selected);
    }
    Ok(active)
}

fn position_time(frame_rate: FrameRate, position: FramePos) -> ProjectResult<Rational> {
    frame_rate
        .time_of(position)
        .map_err(|error| ProjectError::Validation(error.to_string()))
}

fn selector_candidates(
    scene: &SceneData,
    frame_rate: FrameRate,
) -> ProjectResult<BTreeMap<Rational, (u8, String, Uuid)>> {
    let mut candidates = BTreeMap::new();
    if scene.shot_board.is_empty() {
        for marker in scene.markers.iter().filter(|marker| {
            marker.kind == crate::MarkerKind::Cut && marker.rig_override.is_some()
        }) {
            insert_override(
                &mut candidates,
                position_time(frame_rate, marker.at)?,
                marker.name.clone(),
                marker.rig_override.unwrap(),
            );
        }
    } else {
        for shot in scene.shot_board.shots.iter().filter(|shot| shot.rig_override.is_some())
        {
            insert_override(
                &mut candidates,
                position_time(frame_rate, shot.start)?,
                shot.id.to_string(),
                shot.rig_override.unwrap(),
            );
        }
    }
    Ok(candidates)
}

fn insert_override(
    candidates: &mut BTreeMap<Rational, (u8, String, Uuid)>,
    time: Rational,
    label: String,
    rig_id: Uuid,
) {
    let candidate = (1u8, label, rig_id);
    if candidates.get(&time).is_none_or(|existing| candidate > *existing) {
        candidates.insert(time, candidate);
    }
}

fn rig_belongs_to(scene: &SceneData, owner: NodeId, rig_id: Uuid) -> bool {
    scene.characters.get(&owner).is_some_and(|default| default.rig_id == rig_id)
        || scene
            .character_variants
            .get(&owner)
            .is_some_and(|variants| variants.contains_key(&rig_id))
}

pub fn active_rig_intervals(
    scene: &SceneData,
    frame_rate: FrameRate,
    owner: NodeId,
) -> ProjectResult<Vec<RigInterval>> {
    let default = scene
        .characters
        .get(&owner)
        .ok_or_else(|| validation(format!("character {owner} is missing")))?
        .rig_id;
    let mut current = default;
    if let Some(track) =
        scene.nodes.get(&owner).and_then(|node| node.properties.get(PROPERTY_CHARACTER_RIG))
    {
        if let Some(PropertyValue::Text(text)) = &track.default {
            current = parse_selected_rig(text, owner, scene)?;
        }
    }
    let mut boundaries = BTreeSet::new();
    if let Some(track) =
        scene.nodes.get(&owner).and_then(|node| node.properties.get(PROPERTY_CHARACTER_RIG))
    {
        for key in &track.keys {
            boundaries.insert(
                frame_rate
                    .frame_containing(key.time)
                    .map_err(|error| ProjectError::Validation(error.to_string()))?,
            );
        }
    }
    for (time, _) in selector_candidates(scene, frame_rate)? {
        boundaries.insert(
            frame_rate
                .frame_containing(time)
                .map_err(|error| ProjectError::Validation(error.to_string()))?,
        );
    }
    if boundaries.is_empty() {
        return Ok(vec![RigInterval { start: None, end: None, rig_id: current }]);
    }

    let mut intervals = Vec::new();
    let mut start = None;
    for boundary in boundaries {
        let next = resolve_active_rigs(scene, frame_rate, boundary)?
            .get(&owner)
            .copied()
            .ok_or_else(|| {
            validation(format!("character {owner} has no active rig"))
        })?;
        if next != current {
            intervals.push(RigInterval { start, end: Some(boundary), rig_id: current });
            start = Some(boundary);
        }
        current = next;
    }
    intervals.push(RigInterval { start, end: None, rig_id: current });
    Ok(intervals)
}

fn parse_selected_rig(text: &str, owner: NodeId, scene: &SceneData) -> ProjectResult<Uuid> {
    let rig_id = Uuid::parse_str(text)
        .map_err(|_| validation(format!("character {owner} has an invalid rig UUID")))?;
    if let Some(default) = scene.characters.get(&owner) {
        if default.rig_id == rig_id {
            return Ok(rig_id);
        }
    }
    if scene
        .character_variants
        .get(&owner)
        .is_some_and(|variants| variants.contains_key(&rig_id))
    {
        return Ok(rig_id);
    }
    Err(validation(format!("character {owner} selector names unknown rig {rig_id}")))
}

pub fn binding_for_rig(
    scene: &SceneData,
    owner: NodeId,
    rig_id: Uuid,
) -> Option<&CharacterBinding> {
    scene.characters.get(&owner).and_then(|binding| {
        (binding.rig_id == rig_id).then_some(binding).or_else(|| {
            scene.character_variants.get(&owner).and_then(|variants| variants.get(&rig_id))
        })
    })
}

pub fn character_face_owner(scene: &SceneData) -> ProjectResult<Option<NodeId>> {
    let mut owners = BTreeSet::new();
    for (owner, default) in &scene.characters {
        if default.face.is_some()
            || scene.character_variants.get(owner).is_some_and(|variants| {
                variants.values().any(|binding| binding.face.is_some())
            })
        {
            owners.insert(*owner);
        }
    }
    match owners.len() {
        0 => Ok(None),
        1 => Ok(owners.into_iter().next()),
        _ => Err(validation(
            "the document face stream supports only one character face owner",
        )),
    }
}

pub fn art_rig_owners(scene: &SceneData) -> BTreeMap<NodeId, (NodeId, Uuid)> {
    let mut owners = BTreeMap::new();
    for (owner, binding) in &scene.characters {
        for art in binding.bindings.keys() {
            owners.insert(*art, (*owner, binding.rig_id));
        }
    }
    for (owner, variants) in &scene.character_variants {
        for binding in variants.values() {
            for art in binding.bindings.keys() {
                owners.insert(*art, (*owner, binding.rig_id));
            }
        }
    }
    owners
}

pub fn validate_no_face_target_on_variants(
    scene: &SceneData,
    face_target: Option<NodeId>,
) -> ProjectResult<()> {
    if let Some(target) = face_target {
        for (actor, variants) in &scene.character_variants {
            if variants.is_empty() {
                continue;
            }
            let default = &scene.characters[actor];
            if descends_from(scene, target, default.root)
                || variants
                    .values()
                    .any(|binding| descends_from(scene, target, binding.root))
            {
                return Err(validation(format!(
                    "face target {target} belongs to multi-rig actor {actor}; author it on CharacterBinding.face for each rig"
                )));
            }
        }
    }
    Ok(())
}

fn validation(message: impl Into<String>) -> ProjectError {
    ProjectError::Validation(message.into())
}
