//! VFX and secondary motion commands (spec §29, WP14).
//!
//! Every command follows the WP03 contract: validate against the CURRENT
//! transactional state, mutate forward, and return the EXACT inverse that
//! restores the pre-state. An error leaves the document UNCHANGED.
//!
//! The commands operate on the SCENE's authored VFX collections: secondary
//! chains, colliders, emitters, stylized effects, post-effect requests and
//! the registered cinematic effect templates.

use crate::command::Command;
use crate::CommandError;
use anim_core::{ChainId, FramePos, SceneId};
use anim_project::schema::secondary::{
    ChainParams, ColliderId, ColliderShape, FollowDriverComponent, SecondaryChainComponent,
};
use anim_project::schema::vfx::{
    CinematicEffect, EmitterId, EmitterSpec, IntensityCurve, PostEffectId,
    PostEffectRequest, StylizedEffectId, StylizedEffectRequest,
};
use anim_project::ProjectDocument;

/// The scene a command mutates.
fn scene_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
) -> Result<&mut anim_project::scene::SceneData, CommandError> {
    txn.scenes
        .get_mut(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))
}

/// Attach a secondary motion chain to a scene.
pub fn attach_secondary_chain(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    chain: SecondaryChainComponent,
) -> Result<Command, CommandError> {
    // Unknown anchors, nonpositive segments, mismatched rest lengths or
    // invalid materials reject commands BEFORE mutation (spec §29).
    chain.validate().map_err(|e| CommandError::Validation(format!("chain: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    if scene.chains.contains_key(&chain.id) {
        return Err(CommandError::Validation(format!(
            "chain {} is already attached to scene {scene_id}",
            chain.id.0
        )));
    }
    let id = chain.id;
    scene.chains.insert(id, chain);
    Ok(Command::DetachSecondaryChain { scene_id, chain: id })
}

/// Remove a secondary motion chain from a scene.
pub fn detach_secondary_chain(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    chain: ChainId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.chains.remove(&chain).ok_or_else(|| {
        CommandError::Validation(format!(
            "chain {} is not attached to scene {scene_id}",
            chain.0
        ))
    })?;
    Ok(Command::AttachSecondaryChain { scene_id, chain: removed })
}

/// Set the parameters of a secondary motion chain.
pub fn set_chain_params(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    chain: ChainId,
    params: ChainParams,
) -> Result<Command, CommandError> {
    params
        .validate()
        .map_err(|e| CommandError::Validation(format!("chain params: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.chains.get_mut(&chain).ok_or_else(|| {
        CommandError::Validation(format!(
            "chain {} is not attached to scene {scene_id}",
            chain.0
        ))
    })?;
    let previous = entry.params;
    entry.params = params;
    Ok(Command::SetChainParams { scene_id, chain, params: previous })
}

/// Set the collider filter of a secondary motion chain.
pub fn set_chain_collider_filter(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    chain: ChainId,
    colliders: Vec<ColliderId>,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.chains.get_mut(&chain).ok_or_else(|| {
        CommandError::Validation(format!(
            "chain {} is not attached to scene {scene_id}",
            chain.0
        ))
    })?;
    // Every referenced collider must exist in the scene.
    for id in &colliders {
        if !scene.colliders.contains_key(id) {
            return Err(CommandError::Validation(format!(
                "collider {} does not exist in scene {scene_id}",
                id.0
            )));
        }
    }
    let previous = std::mem::replace(&mut entry.colliders, colliders);
    Ok(Command::SetChainColliderFilter { scene_id, chain, colliders: previous })
}

/// Register a collider shape in a scene.
pub fn register_collider(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: ColliderId,
    shape: ColliderShape,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    scene.colliders.insert(id, shape);
    Ok(Command::RemoveCollider { scene_id, id })
}

/// Remove a collider shape from a scene.
pub fn remove_collider(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: ColliderId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.colliders.remove(&id).ok_or_else(|| {
        CommandError::Validation(format!(
            "collider {} does not exist in scene {scene_id}",
            id.0
        ))
    })?;
    Ok(Command::RegisterCollider { scene_id, id, shape: removed })
}

/// Set a follow driver on a node.
pub fn set_follow_driver(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    bone: anim_core::NodeId,
    driver: FollowDriverComponent,
) -> Result<Command, CommandError> {
    driver
        .validate()
        .map_err(|e| CommandError::Validation(format!("follow driver: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    scene.follow_drivers.insert(bone, driver);
    Ok(Command::RemoveFollowDriver { scene_id, bone })
}

/// Remove a follow driver.
pub fn remove_follow_driver(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    bone: anim_core::NodeId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.follow_drivers.remove(&bone).ok_or_else(|| {
        CommandError::Validation(format!(
            "no follow driver on node {bone} in scene {scene_id}"
        ))
    })?;
    Ok(Command::SetFollowDriver { scene_id, bone, driver: removed })
}

/// Attach a particle emitter to a scene.
pub fn attach_emitter(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    emitter: EmitterSpec,
) -> Result<Command, CommandError> {
    emitter.validate().map_err(|e| CommandError::Validation(format!("emitter: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    if scene.vfx_emitters.contains_key(&emitter.id) {
        return Err(CommandError::Validation(format!(
            "emitter {} already exists in scene {scene_id}",
            emitter.id.0
        )));
    }
    let id = emitter.id;
    scene.vfx_emitters.insert(id, emitter);
    Ok(Command::RemoveEmitter { scene_id, id })
}

/// Remove a particle emitter.
pub fn remove_emitter(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: EmitterId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.vfx_emitters.remove(&id).ok_or_else(|| {
        CommandError::Validation(format!(
            "emitter {} does not exist in scene {scene_id}",
            id.0
        ))
    })?;
    Ok(Command::AttachEmitter { scene_id, emitter: removed })
}

/// Set the preset of a particle emitter.
pub fn set_emitter_preset(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: EmitterId,
    preset: String,
) -> Result<Command, CommandError> {
    if preset.is_empty() {
        return Err(CommandError::Validation("emitter preset must not be empty".into()));
    }
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.vfx_emitters.get_mut(&id).ok_or_else(|| {
        CommandError::Validation(format!(
            "emitter {} does not exist in scene {scene_id}",
            id.0
        ))
    })?;
    let previous = std::mem::replace(&mut entry.preset, preset);
    Ok(Command::SetEmitterPreset { scene_id, id, preset: previous })
}

/// Queue a stylized effect request.
pub fn queue_vfx(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    request: StylizedEffectRequest,
) -> Result<Command, CommandError> {
    request
        .validate()
        .map_err(|e| CommandError::Validation(format!("stylized effect: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    if scene.stylized.contains_key(&request.id) {
        return Err(CommandError::Validation(format!(
            "stylized effect {} already exists in scene {scene_id}",
            request.id.0
        )));
    }
    let id = request.id;
    scene.stylized.insert(id, request);
    Ok(Command::RemoveVfx { scene_id, id })
}

/// Remove a queued stylized effect.
pub fn remove_vfx(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: StylizedEffectId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.stylized.remove(&id).ok_or_else(|| {
        CommandError::Validation(format!(
            "stylized effect {} does not exist in scene {scene_id}",
            id.0
        ))
    })?;
    Ok(Command::QueueVfx { scene_id, request: removed })
}

/// Set the intensity curve of a stylized effect.
pub fn set_vfx_intensity_curve(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: StylizedEffectId,
    curve: IntensityCurve,
) -> Result<Command, CommandError> {
    if curve.keys.iter().any(|(_, v)| !v.is_finite()) {
        return Err(CommandError::Validation(
            "intensity curve values must be finite".into(),
        ));
    }
    let scene = scene_mut(txn, scene_id)?;
    if !scene.stylized.contains_key(&id) {
        return Err(CommandError::Validation(format!(
            "stylized effect {} does not exist in scene {scene_id}",
            id.0
        )));
    }
    // An EMPTY curve means "no curve" — the inverse restores that exactly.
    let previous = if curve.keys.is_empty() {
        scene.intensity_curves.remove(&id)
    } else {
        scene.intensity_curves.insert(id, curve)
    };
    Ok(Command::SetVfxIntensityCurve { scene_id, id, curve: previous.unwrap_or_default() })
}

/// Push a post-effect request onto the stack.
pub fn push_post_effect(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    request: PostEffectRequest,
) -> Result<Command, CommandError> {
    request
        .validate()
        .map_err(|e| CommandError::Validation(format!("post effect: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    if scene.post_effects.contains_key(&request.id) {
        return Err(CommandError::Validation(format!(
            "post effect {} already exists in scene {scene_id}",
            request.id.0
        )));
    }
    let id = request.id;
    scene.post_effects.insert(id, request);
    Ok(Command::RemovePostEffect { scene_id, id })
}

/// Remove a post-effect request.
pub fn remove_post_effect(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: PostEffectId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.post_effects.remove(&id).ok_or_else(|| {
        CommandError::Validation(format!(
            "post effect {} does not exist in scene {scene_id}",
            id.0
        ))
    })?;
    Ok(Command::PushPostEffect { scene_id, request: removed })
}

/// Replace a post-effect request.
pub fn replace_post_effect(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: PostEffectId,
    request: PostEffectRequest,
) -> Result<Command, CommandError> {
    request
        .validate()
        .map_err(|e| CommandError::Validation(format!("post effect: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    let entry = scene.post_effects.get_mut(&id).ok_or_else(|| {
        CommandError::Validation(format!(
            "post effect {} does not exist in scene {scene_id}",
            id.0
        ))
    })?;
    let previous = std::mem::replace(entry, request);
    Ok(Command::ReplacePostEffect { scene_id, id, request: previous })
}

/// Register a reusable cinematic effect template.
pub fn register_cinematic_effect(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    effect: CinematicEffect,
) -> Result<Command, CommandError> {
    effect
        .validate()
        .map_err(|e| CommandError::Validation(format!("cinematic effect: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    let name = effect.name.clone();
    scene.cinematic_effects.insert(name.clone(), effect);
    Ok(Command::RemoveCinematicEffect { scene_id, name })
}

/// Remove a registered cinematic effect template.
pub fn remove_cinematic_effect(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    name: String,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.cinematic_effects.remove(&name).ok_or_else(|| {
        CommandError::Validation(format!(
            "cinematic effect '{name}' does not exist in scene {scene_id}"
        ))
    })?;
    Ok(Command::RegisterCinematicEffect { scene_id, effect: removed })
}

/// Clear every VFX request that is active at a frame.
///
/// The command removes the requests whose span covers the frame — the
/// "clear this instant" authoring gesture.
pub fn clear_vfx_at(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    at: FramePos,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let t = at.to_f64();

    let stylized: Vec<StylizedEffectId> = scene
        .stylized
        .iter()
        .filter(|(_, e)| t >= e.span.0.to_f64() && t <= e.span.1.to_f64())
        .map(|(id, _)| *id)
        .collect();
    let post: Vec<PostEffectId> = scene
        .post_effects
        .iter()
        .filter(|(_, e)| t >= e.span.0.to_f64() && t <= e.span.1.to_f64())
        .map(|(id, _)| *id)
        .collect();

    if stylized.is_empty() && post.is_empty() {
        return Err(CommandError::Validation(format!(
            "no VFX requests are active at frame {at:?}"
        )));
    }

    // The inverse restores every removed request verbatim.
    let mut removed_stylized = Vec::new();
    for id in &stylized {
        if let Some(request) = scene.stylized.remove(id) {
            removed_stylized.push(request);
        }
    }
    let mut removed_post = Vec::new();
    for id in &post {
        if let Some(request) = scene.post_effects.remove(id) {
            removed_post.push(request);
        }
    }

    Ok(Command::RestoreVfx { scene_id, stylized: removed_stylized, post: removed_post })
}

/// Restore removed VFX requests verbatim (the undo side of a clear).
pub fn restore_vfx(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    stylized: Vec<StylizedEffectRequest>,
    post: Vec<PostEffectRequest>,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let mut removed_stylized = Vec::new();
    let mut removed_post = Vec::new();
    for request in stylized {
        removed_stylized.push(scene.stylized.insert(request.id, request));
    }
    for request in post {
        removed_post.push(scene.post_effects.insert(request.id, request));
    }
    Ok(Command::RestoreVfx {
        scene_id,
        stylized: removed_stylized.into_iter().flatten().collect(),
        post: removed_post.into_iter().flatten().collect(),
    })
}
