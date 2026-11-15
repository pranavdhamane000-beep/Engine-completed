//! Action mechanics commands (spec §42, WP20).
//!
//! Every command follows the WP03 contract: validate against the CURRENT
//! transactional state, mutate forward, and return the EXACT inverse that
//! restores the pre-state. An error leaves the document UNCHANGED.
//!
//! The commands operate on the scene's mechanic instances: a mechanic is
//! applied, updated, reapplied, enabled, detached, deleted, corrected,
//! re-anchored and its merge conflicts resolved — always through ONE
//! transaction.

use crate::command::Command;
use crate::CommandError;
use anim_actions::library::{builtin_clips, MechanicLibrary};
use anim_actions::types::{BakeContext, CorrectionKind, MechanicInstance, ParamsMap};
use anim_actions::{apply_bake, bake_mechanic, reapply_instance};
use anim_core::{
    FramePos, FrameRate, MechanicInstanceId, MechanicParamId, MechanicTemplateId, NodeId,
    Rational, SceneId,
};
use anim_project::property::{PropertyKey, PropertyValue};
use anim_project::schema::actions::{
    BakeRecord, ConflictResolution, MechanicKeyValue, ParamValue,
};
use anim_project::{ProjectDocument, SceneData};
use std::collections::BTreeMap;

/// The scene a command mutates.
fn scene_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
) -> Result<&mut SceneData, CommandError> {
    txn.scenes
        .get_mut(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))
}

/// The built-in template library.
fn library() -> MechanicLibrary {
    MechanicLibrary::builtin()
}

/// The bake context of an instance inside a scene.
///
/// The rig is the scene's nodes, the clips are the built-in clip library
/// and the base values are the node's current property values.
fn context_for(
    scene: &SceneData,
    instance: &MechanicInstance,
    frame_rate: FrameRate,
) -> BakeContext {
    let mut context = BakeContext::new(instance.character, frame_rate);
    context.anchor = instance.anchor;
    context.instance = instance.id;
    for (node_id, node) in &scene.nodes {
        context.rig.push(node.name.clone());
        for (property, track) in &node.properties {
            if let Some(channel) = property.strip_prefix("action.") {
                let value = track
                    .keys
                    .last()
                    .map(|k| match &k.value {
                        PropertyValue::Float(f) => *f,
                        PropertyValue::Int(i) => *i as f64,
                        _ => 0.0,
                    })
                    .unwrap_or(0.0);
                context.base_values.insert(channel.to_string(), value);
            }
        }
        let _ = node_id;
    }
    context.clips = builtin_clips();
    for bone in &context.rig.clone() {
        context.current_positions.insert(bone.clone(), [0.0, 0.0]);
    }
    context
}

/// The value of a key in the scene.
fn read_key(
    scene: &SceneData,
    node: NodeId,
    property: &str,
    time: &Rational,
) -> Option<PropertyValue> {
    let node_data = scene.nodes.get(&node)?;
    let track = node_data.properties.get(property)?;
    track.key_at(time).map(|k| k.value.clone())
}

/// Write (or remove) a key in the scene; returns the previous value.
fn write_key(
    scene: &mut SceneData,
    node: NodeId,
    property: &str,
    time: Rational,
    value: Option<PropertyValue>,
) -> Option<PropertyValue> {
    let node_data = scene.nodes.get_mut(&node)?;
    let track = node_data.properties.entry(property.to_string()).or_default();
    match value {
        Some(value) => {
            let previous = track.key_at(&time).map(|k| k.value.clone());
            track.upsert_key(PropertyKey {
                time,
                value,
                easing: anim_project::property::Easing::Linear,
            });
            previous
        }
        None => track.remove_key(&time).map(|k| k.value),
    }
}

/// Apply a mechanic: bake it into the scene as ordinary keyframe data.
pub fn apply_mechanic(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
    template: MechanicTemplateId,
    params: Vec<(MechanicParamId, ParamValue)>,
    anchor: FramePos,
    character: NodeId,
) -> Result<Command, CommandError> {
    let library = library();
    let template_data = library
        .current(template)
        .ok_or_else(|| {
            CommandError::Validation(format!("unknown mechanic template: {template}"))
        })?
        .clone();

    {
        let scene = scene_mut(txn, scene_id)?;
        if !scene.nodes.contains_key(&character) {
            return Err(CommandError::Validation(format!(
                "character node {character} is not in scene {scene_id}"
            )));
        }
        if scene.mechanic_instances.contains_key(&instance) {
            return Err(CommandError::Validation(format!(
                "mechanic instance {instance} already exists in scene {scene_id}"
            )));
        }
    }

    let mut instance_data = MechanicInstance {
        id: instance,
        character,
        template,
        template_revision: template_data.revision,
        params: params.clone(),
        anchor,
        bake_digest: None,
        enabled: true,
        corrections: BTreeMap::new(),
    };

    let frame_rate = txn.frame_rate;
    let context = {
        let scene = scene_mut(txn, scene_id)?;
        context_for(scene, &instance_data, frame_rate)
    };
    let bake = bake_mechanic(&template_data, &ParamsMap::from_pairs(params), &context)
        .map_err(|e| CommandError::Validation(format!("mechanic bake: {e}")))?;
    let record = apply_bake(&instance_data, &bake, txn)
        .map_err(|e| CommandError::Validation(format!("mechanic apply: {e}")))?;
    instance_data.bake_digest = Some(record.digest);

    let scene = scene_mut(txn, scene_id)?;
    scene.mechanic_instances.insert(instance, instance_data);

    Ok(Command::DeleteMechanic { scene_id, instance })
}

/// Update the parameters of a mechanic instance.
pub fn update_mechanic_params(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
    params: Vec<(MechanicParamId, ParamValue)>,
) -> Result<Command, CommandError> {
    for (_, value) in &params {
        value
            .validate()
            .map_err(|e| CommandError::Validation(format!("mechanic param: {e}")))?;
    }
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.mechanic_instances.get_mut(&instance).ok_or_else(|| {
        CommandError::Validation(format!(
            "mechanic instance {instance} is not in scene {scene_id}"
        ))
    })?;
    let previous = entry.params.clone();
    entry.params = params;
    Ok(Command::UpdateMechanicParams { scene_id, instance, params: previous })
}

/// Reapply a mechanic after a parameter or template change.
///
/// The three-way merge preserves the animator-touched keys; the conflicts
/// stay visible and need an explicit resolution command.
pub fn reapply_mechanic(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
) -> Result<Command, CommandError> {
    let library = library();
    let instance_data = {
        let scene = scene_mut(txn, scene_id)?;
        scene.mechanic_instances.get(&instance).cloned().ok_or_else(|| {
            CommandError::Validation(format!(
                "mechanic instance {instance} is not in scene {scene_id}"
            ))
        })?
    };
    let template = library
        .current(instance_data.template)
        .ok_or_else(|| {
            CommandError::Validation(format!(
                "unknown mechanic template: {}",
                instance_data.template
            ))
        })?
        .clone();
    let frame_rate = txn.frame_rate;
    let context = {
        let scene = scene_mut(txn, scene_id)?;
        context_for(scene, &instance_data, frame_rate)
    };

    let merge = reapply_instance(&instance_data, txn, &context, &library)
        .map_err(|e| CommandError::Validation(format!("mechanic reapply: {e}")))?;
    let bake = bake_mechanic(
        &template,
        &ParamsMap::from_pairs(instance_data.params.clone()),
        &context,
    )
    .map_err(|e| CommandError::Validation(format!("mechanic bake: {e}")))?;

    let scene = scene_mut(txn, scene_id)?;
    let mut previous = Vec::new();
    for write in &merge.writes {
        let current = read_key(scene, write.node, &write.property, &write.time);
        previous.push(MechanicKeyValue {
            node: write.node,
            property: write.property.clone(),
            time: write.time,
            value: current,
        });
        write_key(
            scene,
            write.node,
            &write.property,
            write.time,
            Some(write.value.clone()),
        );
    }
    for removal in &merge.removals {
        let current = read_key(scene, removal.node, &removal.property, &removal.time);
        previous.push(MechanicKeyValue {
            node: removal.node,
            property: removal.property.clone(),
            time: removal.time,
            value: current,
        });
        write_key(scene, removal.node, &removal.property, removal.time, None);
    }

    // The base advances to the new bake output: the animator's touched
    // values still differ from it, so the next reapply sees them again.
    let old_record = scene.bake_records.get(&instance).cloned();
    let new_record = BakeRecord {
        instance,
        template: instance_data.template,
        template_revision: template.revision,
        digest: anim_actions::bake_digest(&bake)
            .map_err(|e| CommandError::Validation(e.to_string()))?,
        keys: bake.keys.clone(),
        root_motion: bake.root_motion.clone(),
        mixer_version: anim_actions::layers::POSE_MIXER_VERSION,
        root_motion_version: anim_actions::root_motion::ROOT_MOTION_ALGORITHM_VERSION,
    };
    scene.bake_records.insert(instance, new_record);

    Ok(Command::RestoreMechanicKeys { scene_id, instance, previous, record: old_record })
}

/// Enable or disable a mechanic instance.
pub fn set_mechanic_enabled(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
    enabled: bool,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.mechanic_instances.get_mut(&instance).ok_or_else(|| {
        CommandError::Validation(format!(
            "mechanic instance {instance} is not in scene {scene_id}"
        ))
    })?;
    let previous = entry.enabled;
    entry.enabled = enabled;
    Ok(Command::SetMechanicEnabled { scene_id, instance, enabled: previous })
}

/// Toggle a correction kind on a mechanic instance.
pub fn toggle_correction(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
    kind: CorrectionKind,
    enabled: bool,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.mechanic_instances.get_mut(&instance).ok_or_else(|| {
        CommandError::Validation(format!(
            "mechanic instance {instance} is not in scene {scene_id}"
        ))
    })?;
    let previous = entry.corrections.insert(kind, enabled);
    Ok(Command::ToggleCorrection {
        scene_id,
        instance,
        kind,
        enabled: previous.unwrap_or(!enabled),
    })
}

/// Reparent the anchor (and the character) of a mechanic instance.
pub fn reparent_mechanic_anchor(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
    anchor: FramePos,
    character: NodeId,
) -> Result<Command, CommandError> {
    {
        let scene = scene_mut(txn, scene_id)?;
        if !scene.nodes.contains_key(&character) {
            return Err(CommandError::Validation(format!(
                "character node {character} is not in scene {scene_id}"
            )));
        }
    }
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.mechanic_instances.get_mut(&instance).ok_or_else(|| {
        CommandError::Validation(format!(
            "mechanic instance {instance} is not in scene {scene_id}"
        ))
    })?;
    let previous_anchor = entry.anchor;
    let previous_character = entry.character;
    entry.anchor = anchor;
    entry.character = character;
    Ok(Command::ReparentMechanicAnchor {
        scene_id,
        instance,
        anchor: previous_anchor,
        character: previous_character,
    })
}

/// Resolve a merge conflict explicitly.
///
/// `KeepCurrent` leaves the animator's value alone; `TakeGenerated`
/// overwrites it with the generated value.
pub fn resolve_merge_conflict(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
    property: String,
    time: Rational,
    resolution: ConflictResolution,
) -> Result<Command, CommandError> {
    let library = library();
    let instance_data = {
        let scene = scene_mut(txn, scene_id)?;
        scene.mechanic_instances.get(&instance).cloned().ok_or_else(|| {
            CommandError::Validation(format!(
                "mechanic instance {instance} is not in scene {scene_id}"
            ))
        })?
    };
    let template = library
        .current(instance_data.template)
        .ok_or_else(|| {
            CommandError::Validation(format!(
                "unknown mechanic template: {}",
                instance_data.template
            ))
        })?
        .clone();
    let frame_rate = txn.frame_rate;
    let context = {
        let scene = scene_mut(txn, scene_id)?;
        context_for(scene, &instance_data, frame_rate)
    };
    let bake = bake_mechanic(
        &template,
        &ParamsMap::from_pairs(instance_data.params.clone()),
        &context,
    )
    .map_err(|e| CommandError::Validation(format!("mechanic bake: {e}")))?;

    match resolution {
        ConflictResolution::KeepCurrent => Ok(Command::ResolveMergeConflict {
            scene_id,
            instance,
            property,
            time,
            resolution: ConflictResolution::KeepCurrent,
        }),
        ConflictResolution::TakeGenerated => {
            let generated = bake
                .keys
                .iter()
                .find(|key| key.property == property && key.time == time)
                .map(|key| key.value.clone())
                .ok_or_else(|| {
                    CommandError::Validation(format!(
                        "no generated value for {property} at {time}"
                    ))
                })?;
            let scene = scene_mut(txn, scene_id)?;
            let current = read_key(scene, instance_data.character, &property, &time);
            write_key(scene, instance_data.character, &property, time, Some(generated));
            Ok(Command::RestoreMechanicKeys {
                scene_id,
                instance,
                previous: vec![MechanicKeyValue {
                    node: instance_data.character,
                    property,
                    time,
                    value: current,
                }],
                record: None,
            })
        }
    }
}

/// Detach a mechanic instance: the generated keys STAY in the document as
/// ordinary authored keys.
pub fn detach_mechanic(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.mechanic_instances.remove(&instance).ok_or_else(|| {
        CommandError::Validation(format!(
            "mechanic instance {instance} is not in scene {scene_id}"
        ))
    })?;
    let record = scene.bake_records.remove(&instance);
    Ok(Command::RestoreMechanic { scene_id, instance: removed, record, keys: Vec::new() })
}

/// Delete a mechanic instance and the keys it generated.
///
/// The keys the animator TOUCHED stay in the document — their work is not
/// thrown away by deleting the mechanic.
pub fn delete_mechanic(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.mechanic_instances.remove(&instance).ok_or_else(|| {
        CommandError::Validation(format!(
            "mechanic instance {instance} is not in scene {scene_id}"
        ))
    })?;
    let record = scene.bake_records.remove(&instance);
    let mut previous = Vec::new();
    if let Some(record) = &record {
        for key in &record.keys {
            let current = read_key(scene, key.node, &key.property, &key.time);
            let untouched = current.as_ref() == Some(&key.value);
            if untouched {
                write_key(scene, key.node, &key.property, key.time, None);
                previous.push(MechanicKeyValue {
                    node: key.node,
                    property: key.property.clone(),
                    time: key.time,
                    value: Some(key.value.clone()),
                });
            } else {
                previous.push(MechanicKeyValue {
                    node: key.node,
                    property: key.property.clone(),
                    time: key.time,
                    value: current,
                });
            }
        }
    }
    Ok(Command::RestoreMechanic { scene_id, instance: removed, record, keys: previous })
}

/// Restore a mechanic instance, its provenance and its key values (the
/// undo side of a delete or a detach).
pub fn restore_mechanic(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstance,
    record: Option<BakeRecord>,
    keys: Vec<MechanicKeyValue>,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    for key in &keys {
        write_key(scene, key.node, &key.property, key.time, key.value.clone());
    }
    if let Some(record) = record {
        scene.bake_records.insert(instance.id, record);
    }
    scene.mechanic_instances.insert(instance.id, instance.clone());
    Ok(Command::DeleteMechanic { scene_id, instance: instance.id })
}

/// Restore the key values a reapply changed (the undo side of a reapply).
pub fn restore_mechanic_keys(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    instance: MechanicInstanceId,
    previous: Vec<MechanicKeyValue>,
    record: Option<BakeRecord>,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    for key in &previous {
        write_key(scene, key.node, &key.property, key.time, key.value.clone());
    }
    match record {
        Some(record) => {
            scene.bake_records.insert(instance, record);
        }
        None => {
            scene.bake_records.remove(&instance);
        }
    }
    Ok(Command::ReapplyMechanic { scene_id, instance })
}
