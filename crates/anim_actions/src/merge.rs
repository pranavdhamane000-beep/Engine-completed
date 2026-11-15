//! The three-way reapply merge (spec §42).
//!
//! "For every key: if document value differs from baked base and key is
//! animator-touched, preserve document. If new value differs from base,
//! replace generated value. If base exists but new does not, remove only
//! untouched generated keys. Conflicts remain visible and require explicit
//! resolution."
//!
//! The BASE is the recorded bake (the generated keys stored with the
//! instance), so the base is never re-baked: the comparison is exact.

use crate::baker::bake_mechanic;
use crate::error::{ActionError, ActionResult};
use crate::library::MechanicLibrary;
use crate::types::{
    BakeContext, ChannelWrite, KeyRef, MechanicInstance, MergeConflict, MergeResult,
    ReviewStatus,
};
use anim_core::Rational;
use anim_project::property::PropertyValue;
use anim_project::ProjectDocument;
use std::collections::BTreeMap;

/// The key of one generated value.
type Key = (anim_core::NodeId, String, Rational);

/// Reapply an instance after a parameter or template change.
///
/// The merge compares the recorded base bake, the new bake and the current
/// document. Animator-touched keys are preserved; untouched generated keys
/// follow the new bake; conflicts are reported and never resolved
/// silently.
pub fn reapply_instance(
    instance: &MechanicInstance,
    current: &ProjectDocument,
    context: &BakeContext,
    library: &MechanicLibrary,
) -> ActionResult<MergeResult> {
    let (scene_id, base) = base_record(instance, current)?;
    let template = library
        .current(instance.template)
        .ok_or_else(|| ActionError::UnknownTemplate(instance.template.0.to_string()))?;

    let new_bake = bake_mechanic(template, &params_of(instance), context)?;

    // The base keys, indexed by their key.
    let mut base_map: BTreeMap<Key, PropertyValue> = BTreeMap::new();
    for key in &base.keys {
        base_map.insert((key.node, key.property.clone(), key.time), key.value.clone());
    }
    // The new keys, indexed by their key.
    let mut new_map: BTreeMap<Key, &ChannelWrite> = BTreeMap::new();
    for key in &new_bake.keys {
        new_map.insert((key.node, key.property.clone(), key.time), key);
    }

    let mut result = MergeResult {
        writes: Vec::new(),
        removals: Vec::new(),
        conflicts: Vec::new(),
        preserved: 0,
        replaced: 0,
        removed: 0,
    };

    // Every key of the union of base and new.
    let mut all: Vec<Key> = base_map.keys().cloned().collect();
    for key in new_map.keys() {
        if !all.contains(key) {
            all.push(key.clone());
        }
    }

    for key in all {
        let base_value = base_map.get(&key).cloned();
        let new_write = new_map.get(&key).copied();
        let new_value = new_write.map(|w| w.value.clone());
        let current_value = document_value(current, scene_id, &key);

        // "Animator-touched" == the document differs from the baked base.
        let touched = current_value != base_value;

        if touched {
            // The new bake wants a different value at a touched key: a
            // conflict. The document value is preserved and the conflict
            // stays visible.
            if new_value != base_value {
                if let (Some(cur), Some(proposed)) =
                    (current_value.clone(), new_value.clone())
                {
                    result.conflicts.push(MergeConflict {
                        node: key.0,
                        property: key.1.clone(),
                        time: key.2,
                        current: cur,
                        proposed,
                    });
                }
            }
            result.preserved += 1;
            continue;
        }

        // Untouched: the new bake wins.
        if new_value != base_value {
            match (new_write, new_value) {
                (Some(write), Some(_)) => {
                    result.writes.push(write.clone());
                    result.replaced += 1;
                }
                (None, None) => {
                    result.removals.push(KeyRef {
                        node: key.0,
                        property: key.1.clone(),
                        time: key.2,
                    });
                    result.removed += 1;
                }
                (Some(write), None) => {
                    // The new bake has the key but no value — impossible for
                    // a generated key, but keep the write.
                    result.writes.push(write.clone());
                    result.replaced += 1;
                }
                (None, Some(_)) => {}
            }
        }
    }

    Ok(result)
}

/// The recorded base bake of an instance.
fn base_record(
    instance: &MechanicInstance,
    document: &ProjectDocument,
) -> ActionResult<(anim_core::SceneId, anim_project::schema::actions::BakeRecord)> {
    for (scene_id, scene) in &document.scenes {
        if let Some(record) = scene.bake_records.get(&instance.id) {
            return Ok((*scene_id, record.clone()));
        }
    }
    Err(ActionError::NoBaseBake(instance.id.0.to_string()))
}

/// The parameters of an instance as a parameter map.
fn params_of(instance: &MechanicInstance) -> crate::types::ParamsMap {
    crate::types::ParamsMap::from_pairs(instance.params.clone())
}

/// The current value of a key in the document.
fn document_value(
    document: &ProjectDocument,
    scene_id: anim_core::SceneId,
    key: &Key,
) -> Option<PropertyValue> {
    let scene = document.scenes.get(&scene_id)?;
    let node = scene.nodes.get(&key.0)?;
    let track = node.properties.get(&key.1)?;
    track.key_at(&key.2).map(|k| k.value.clone())
}

/// The review status of an action.
///
/// An action whose document keys are exactly the baked keys has NOT been
/// reviewed by an animator (`under_authored`).
pub fn review_status(
    instance: &MechanicInstance,
    document: &ProjectDocument,
) -> ActionResult<ReviewStatus> {
    let (scene_id, base) = base_record(instance, document)?;
    let mut touched = 0usize;
    for key in &base.keys {
        let key_ref = (key.node, key.property.clone(), key.time);
        let current = document_value(document, scene_id, &key_ref);
        if current.as_ref() != Some(&key.value) {
            touched += 1;
        }
    }
    if touched == 0 {
        Ok(ReviewStatus::UnderAuthored)
    } else {
        Ok(ReviewStatus::Authored)
    }
}

/// The digest of a merge result (the provenance of the reapply).
pub fn merge_digest(result: &MergeResult) -> crate::ActionResult<anim_assets::ContentHash> {
    // ADR-0022 T2.a: fallible — hashing EMPTY bytes on a serialization
    // failure gave distinct results the same digest.
    let bytes = serde_json::to_vec(result)
        .map_err(|e| crate::error::ActionError::SerializationFailed(e.to_string()))?;
    Ok(anim_assets::ContentHash(anim_core::domain_hash(
        "anim_engine/mechanic_merge_v1",
        &bytes,
    )))
}

/// The digest of a bake, re-exported for the command layer.
pub fn digest_of(
    bake: &crate::types::BakeResult,
) -> crate::ActionResult<anim_assets::ContentHash> {
    crate::baker::bake_digest(bake)
}
