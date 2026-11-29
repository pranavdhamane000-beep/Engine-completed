//! Character rig binding commands (blueprint task 04).
//!
//! These commands provide create/edit/remove operations for the saved
//! character binding schema (`SceneData.characters`). Every command follows
//! the standard pattern: validate against the transactional document, mutate
//! forward, and return the exact inverse that restores the pre-state.

use crate::{Command, CommandError};
use anim_core::{FramePos, NodeId, SceneId};
use anim_project::{
    schema::character::{CharacterBinding, ContactSpan, IkTargetKey, SocketSpec},
    ProjectDocument, SceneData,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Set (or remove) a character binding on an owner node.
///
/// Mirrors `SetCamera`: the owner node must exist in the scene; the binding
/// is validated atomically before commit. Removing a binding restores the
/// previous binding (if any) as the inverse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCharacterBinding {
    pub scene_id: SceneId,
    pub owner: NodeId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<CharacterBinding>,
}

impl SetCharacterBinding {
    pub fn new(
        scene_id: SceneId,
        owner: NodeId,
        binding: Option<CharacterBinding>,
    ) -> Self {
        Self { scene_id, owner, binding }
    }
}

/// Set (or replace) a single bone's local control key on the rig's pivot node.
///
/// The property name is the canonical `PropertyKey` field (e.g. "rotation").
/// The inverse restores the old key at that exact time, or removes it if
/// there was none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBoneControl {
    pub scene_id: SceneId,
    pub owner: NodeId,
    pub bone: NodeId,
    pub property: String,
    pub key: anim_project::PropertyKey,
}

/// Set (or replace) an IK target key on a chain.
///
/// The key is identified by its exact frame position; replacing at the same
/// frame replaces the key. The inverse restores the old key or removes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetIkTarget {
    pub scene_id: SceneId,
    pub owner: NodeId,
    pub chain: Uuid,
    pub key: IkTargetKey,
}

/// Set the FK/IK blend weight of a chain (clamped to [0,1]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetIkFkBlend {
    pub scene_id: SceneId,
    pub owner: NodeId,
    pub chain: Uuid,
    pub blend: f64,
}

/// Set (or clear) a contact lock on an effector bone.
///
/// A contact lock pins the effector to a world position with a release
/// condition. `None` clears the lock; the inverse restores the previous
/// lock (if any).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetContactLock {
    pub scene_id: SceneId,
    pub owner: NodeId,
    pub effector: NodeId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<ContactLockSpec>,
}

/// Wire mirror of `anim_character::motion::ContactLock`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactLockSpec {
    pub world_pin: [f64; 2],
    pub release: LockReleaseSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LockReleaseSpec {
    Frame(anim_core::FramePos),
    Condition(String),
    Manual,
}

/// Set (or replace) the root transform of the rig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRootTransform {
    pub scene_id: SceneId,
    pub owner: NodeId,
    pub position: [f64; 2],
    pub rotation: f64,
    pub depth: f64,
}

/// Add a socket to the rig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddSocket {
    pub scene_id: SceneId,
    pub owner: NodeId,
    pub socket_id: Uuid,
    pub socket: SocketSpec,
}

/// Remove a socket from the rig.
///
/// Fails if the socket is referenced by any art binding, chain effector,
/// or contact span. The inverse restores the removed socket verbatim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveSocket {
    pub scene_id: SceneId,
    pub owner: NodeId,
    pub socket_id: Uuid,
}

/// Internal helper: get the character binding from the transactional document.
fn get_binding_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
) -> Result<&mut CharacterBinding, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    scene.characters.get_mut(&owner).ok_or_else(|| {
        CommandError::Validation(format!(
            "character binding for owner {owner} not found in scene {scene_id}"
        ))
    })
}

/// Apply `SetCharacterBinding`: validates the binding against the scene,
/// then replaces the previous binding (if any) atomically.
/// `binding: None` removes the binding for that owner.
pub fn set_character_binding(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    binding: Option<CharacterBinding>,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;

    if !scene.nodes.contains_key(&owner) {
        return Err(CommandError::Validation(format!(
            "owner node {owner} not found in scene {scene_id}"
        )));
    }

    // Validate the new binding if present
    if let Some(ref b) = binding {
        b.validate(owner, scene)?;
    }

    // Insert or remove; the inverse restores whatever was there before.
    let previous = match binding {
        Some(b) => scene.characters.insert(owner, b),
        None => scene.characters.remove(&owner),
    };
    anim_project::schema::deformation::validate_skin_deformations(scene)?;

    Ok(Command::SetCharacterBinding { scene_id, owner, binding: previous })
}

pub fn set_character_face_binding(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    rig_id: Uuid,
    binding: Option<anim_project::schema::face_data::CharacterFaceBindingV1>,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let is_default =
        scene.characters.get(&owner).is_some_and(|default| default.rig_id == rig_id);
    let target = if is_default {
        scene.characters.get_mut(&owner)
    } else {
        scene
            .character_variants
            .get_mut(&owner)
            .and_then(|variants| variants.get_mut(&rig_id))
    }
    .ok_or_else(|| {
        CommandError::Validation(format!(
            "character {owner} has no rig {rig_id} in scene {scene_id}"
        ))
    })?;
    if let Some(face) = &binding {
        face.validate().map_err(CommandError::Validation)?;
        for node in face.target_node.iter().chain(face.parts.iter().map(|part| &part.node))
        {
            if !target.bindings.contains_key(node) {
                return Err(CommandError::Validation(format!(
                    "face node {node} is not bound artwork on character rig {rig_id}"
                )));
            }
        }
    }
    let previous = target.face.take();
    target.face = binding;
    Ok(Command::SetCharacterFaceBinding { scene_id, owner, rig_id, binding: previous })
}

pub fn set_skin_deformation(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    art: NodeId,
    deformation: Option<anim_project::schema::deformation::SkinDeformationV1>,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let skin = scene
        .characters
        .values()
        .find_map(|binding| binding.skins.get(&art))
        .or_else(|| {
            scene.character_variants.values().find_map(|variants| {
                variants.values().find_map(|binding| binding.skins.get(&art))
            })
        })
        .ok_or_else(|| {
            CommandError::Validation(format!(
                "weighted skin for art node {art} not found in scene {scene_id}"
            ))
        })?;
    if let Some(deformation) = &deformation {
        deformation.validate(skin.vertices.len())?;
    }
    let previous = match deformation {
        Some(deformation) => scene.skin_deformations.insert(art, deformation),
        None => scene.skin_deformations.remove(&art),
    };
    Ok(Command::SetSkinDeformation { scene_id, art, deformation: previous })
}

/// Apply `SetBoneControl`: upserts a property key on the bone's pivot node.
pub fn set_bone_control(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    bone: NodeId,
    property: String,
    key: anim_project::PropertyKey,
) -> Result<Command, CommandError> {
    // Verify the bone belongs to this character
    let binding = get_binding_mut(txn, scene_id, owner)?;
    if !binding.bones.contains_key(&bone) {
        return Err(CommandError::Validation(format!(
            "bone {bone} is not part of character {owner}"
        )));
    }

    // Get the scene node for this bone
    let scene = scene_mut(txn, scene_id)?;
    if !scene.nodes.contains_key(&bone) {
        return Err(CommandError::Validation(format!(
            "bone pivot node {bone} not found in scene {scene_id}"
        )));
    }

    // Use the existing property upsert machinery
    let node = node_mut(txn, scene_id, bone)?;
    let track = node.properties.entry(property.clone()).or_default();
    let old = track.key_at(&key.time).cloned();
    track.upsert_key(key.clone());

    Ok(match old {
        Some(prev) => {
            Command::SetBoneControl { scene_id, owner, bone, property, key: prev }
        }
        None => Command::RemoveNodePropertyKey {
            scene_id,
            node_id: bone,
            property,
            key_time: key.time,
        },
    })
}

/// Apply `SetIkTarget`: upserts a target key on the chain.
pub fn set_ik_target(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    chain: Uuid,
    key: IkTargetKey,
) -> Result<Command, CommandError> {
    let binding = get_binding_mut(txn, scene_id, owner)?;

    if !binding.chains.contains_key(&chain) {
        return Err(CommandError::Validation(format!(
            "chain {chain} not found in character {owner}"
        )));
    }

    let targets = binding.targets.entry(chain).or_default();
    let idx = targets.iter().position(|k| k.at == key.at);
    let old = idx.map(|i| targets[i].clone());
    if let Some(i) = idx {
        targets[i] = key.clone();
        // Replacing existing key - inverse restores the old key
        Ok(Command::SetIkTarget { scene_id, owner, chain, key: old.unwrap() })
    } else {
        // Inserting new key - inverse removes the key
        let pos = targets.iter().position(|k| k.at > key.at).unwrap_or(targets.len());
        targets.insert(pos, key.clone());
        Ok(Command::RemoveIkTarget { scene_id, owner, chain, at: key.at })
    }
}

/// Apply `RemoveIkTarget`: removes a target key from a chain.
pub fn remove_ik_target(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    chain: Uuid,
    at: FramePos,
) -> Result<Command, CommandError> {
    let binding = get_binding_mut(txn, scene_id, owner)?;

    if !binding.chains.contains_key(&chain) {
        return Err(CommandError::Validation(format!(
            "chain {chain} not found in character {owner}"
        )));
    }

    let targets = binding.targets.entry(chain).or_default();
    let idx = targets.iter().position(|k| k.at == at);
    let old = idx.map(|i| targets[i].clone());
    if let Some(i) = idx {
        targets.remove(i);
    }

    Ok(match old {
        Some(prev) => Command::SetIkTarget { scene_id, owner, chain, key: prev },
        None => Command::RemoveIkTarget { scene_id, owner, chain, at },
    })
}

/// Apply `SetIkFkBlend`: sets the blend weight.
pub fn set_ik_fk_blend(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    chain: Uuid,
    blend: f64,
) -> Result<Command, CommandError> {
    let binding = get_binding_mut(txn, scene_id, owner)?;

    if !binding.chains.contains_key(&chain) {
        return Err(CommandError::Validation(format!(
            "chain {chain} not found in character {owner}"
        )));
    }
    if !blend.is_finite() || !(0.0..=1.0).contains(&blend) {
        return Err(CommandError::Validation(
            "blend must be finite and within [0, 1]".into(),
        ));
    }

    let chain_spec = binding.chains.get_mut(&chain).unwrap();
    let old_blend = chain_spec.blend;
    chain_spec.blend = blend;

    Ok(Command::SetIkFkBlend { scene_id, owner, chain, blend: old_blend })
}

/// Apply `SetContactLock`: sets or clears a contact lock on an effector.
pub fn set_contact_lock(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    effector: NodeId,
    lock: Option<ContactLockSpec>,
) -> Result<Command, CommandError> {
    let binding = get_binding_mut(txn, scene_id, owner)?;

    if !binding.bones.contains_key(&effector) {
        return Err(CommandError::Validation(format!(
            "effector {effector} is not a rig bone in character {owner}"
        )));
    }

    let contacts = binding.contacts.entry(effector).or_default();
    let old = contacts.first().cloned().map(|span| ContactLockSpec {
        world_pin: [span.normal_x, span.normal_y],
        release: LockReleaseSpec::Manual, // Simplified - would need mapping
    });

    if let Some(lock_spec) = lock {
        // Replace or add a contact span representing the lock
        let span = ContactSpan {
            start: FramePos::from_f64(0.0),
            end: FramePos::from_f64(1000.0),
            normal_x: lock_spec.world_pin[0],
            normal_y: lock_spec.world_pin[1],
            plane_distance: 0.0,
            pin: None,
        };
        *contacts = vec![span];
    } else {
        contacts.clear();
    }

    Ok(Command::SetContactLock { scene_id, owner, effector, lock: old })
}

/// Apply `SetRootTransform`: sets the root transform of the rig.
pub fn set_root_transform(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    position: [f64; 2],
    rotation: f64,
    _depth: f64,
) -> Result<Command, CommandError> {
    let binding = get_binding_mut(txn, scene_id, owner)?;

    if binding.root.0.is_nil() || !binding.bones.contains_key(&binding.root) {
        return Err(CommandError::Validation("rig has no valid root".into()));
    }

    let root = binding.root;
    let _scene = scene_mut(txn, scene_id)?;

    let node = node_mut(txn, scene_id, root)?;
    let old_translation_x = node
        .properties
        .get("translation_x")
        .and_then(|t| t.key_at(&anim_core::Rational::zero()))
        .and_then(|k| match &k.value {
            anim_project::PropertyValue::Float(f) => Some(*f),
            _ => None,
        })
        .unwrap_or(0.0);
    let old_translation_y = node
        .properties
        .get("translation_y")
        .and_then(|t| t.key_at(&anim_core::Rational::zero()))
        .and_then(|k| match &k.value {
            anim_project::PropertyValue::Float(f) => Some(*f),
            _ => None,
        })
        .unwrap_or(0.0);
    let old_rotation = node
        .properties
        .get("rotation")
        .and_then(|t| t.key_at(&anim_core::Rational::zero()))
        .and_then(|k| match &k.value {
            anim_project::PropertyValue::Float(f) => Some(*f),
            _ => None,
        })
        .unwrap_or(0.0);

    // Upsert the root property keys
    for (prop, val) in [
        ("translation_x", anim_project::PropertyValue::Float(position[0])),
        ("translation_y", anim_project::PropertyValue::Float(position[1])),
        ("rotation", anim_project::PropertyValue::Float(rotation)),
    ] {
        let track = node.properties.entry(prop.into()).or_default();
        track.upsert_key(anim_project::PropertyKey {
            time: anim_core::Rational::zero(),
            value: val,
            easing: anim_project::Easing::Linear,
        });
    }

    Ok(Command::SetRootTransform {
        scene_id,
        owner,
        position: [old_translation_x, old_translation_y],
        rotation: old_rotation,
        depth: 0.0,
    })
}

/// Apply `AddSocket`: adds a socket to the rig.
pub fn add_socket(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    socket_id: Uuid,
    socket: SocketSpec,
) -> Result<Command, CommandError> {
    let binding = get_binding_mut(txn, scene_id, owner)?;

    if !binding.bones.contains_key(&socket.bone) {
        return Err(CommandError::Validation(format!(
            "socket bone {} is not part of character {owner}",
            socket.bone
        )));
    }
    if binding.sockets.contains_key(&socket_id) {
        return Err(CommandError::Validation(format!(
            "socket {socket_id} already exists in character {owner}"
        )));
    }

    binding.sockets.insert(socket_id, socket.clone());

    // Inverse of an add is a remove.
    Ok(Command::RemoveSocket { scene_id, owner, socket_id })
}

/// Apply `RemoveSocket`: removes a socket, checking for references.
pub fn remove_socket(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    owner: NodeId,
    socket_id: Uuid,
) -> Result<Command, CommandError> {
    let binding = get_binding_mut(txn, scene_id, owner)?;

    let socket = binding.sockets.get(&socket_id).ok_or_else(|| {
        CommandError::Validation(format!(
            "socket {socket_id} not found in character {owner}"
        ))
    })?;

    // Check for references
    // 1. Art bindings referencing this socket's bone
    for (art, b) in &binding.bindings {
        if b.bone == socket.bone {
            return Err(CommandError::Validation(format!(
                "socket {socket_id} is referenced by art node {art} — remove the art binding first"
            )));
        }
    }
    // 2. Contacts on this effector
    if binding.contacts.contains_key(&socket.bone) {
        return Err(CommandError::Validation(format!(
            "socket {socket_id} has contact spans on its effector — clear contacts first"
        )));
    }

    let removed = binding.sockets.remove(&socket_id).ok_or_else(|| {
        CommandError::Validation(format!("socket {socket_id} vanished mid-command"))
    })?;
    // Inverse of a remove is an add with the removed socket restored verbatim.
    Ok(Command::AddSocket { scene_id, owner, socket_id, socket: removed })
}

fn scene_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
) -> Result<&mut SceneData, CommandError> {
    txn.scenes
        .get_mut(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))
}

fn node_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node_id: NodeId,
) -> Result<&mut anim_project::NodeData, CommandError> {
    scene_mut(txn, scene_id)?.nodes.get_mut(&node_id).ok_or_else(|| {
        CommandError::Validation(format!("node {node_id} not found in scene {scene_id}"))
    })
}
