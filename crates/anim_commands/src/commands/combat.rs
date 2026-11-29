//! Combat choreography commands (blueprint task 10).
//!
//! Every command validates the complete candidate section before committing it,
//! so failed edits leave the document unchanged. Inverses restore the exact
//! previous value or remove a newly inserted record.

use crate::CommandError;
use anim_project::schema::combat::{
    CombatData, CombatRigBindingV1, WireCombatSequence, WireGripDefinition,
    WireRootCorrectionProposal, WireWeapon, WireWeaponTrack,
};
use anim_project::{ProjectDocument, SceneData};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Replace the entire CombatData section for a scene (atomic replace).
/// Inverse: the previous CombatData.
pub fn set_combat_data(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    data: CombatData,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let previous = scene.combat.clone();
    commit(scene, data)?;
    Ok(crate::Command::SetCombatData { scene_id, data: previous })
}

/// Replace one participant's complete rig mapping catalog atomically.
/// Inverse: the previous mapping catalog (empty when absent).
pub fn set_combat_rig_bindings(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    participant: Uuid,
    bindings: BTreeMap<Uuid, CombatRigBindingV1>,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    if !scene.combat.participants.contains_key(&participant) {
        return Err(CommandError::Validation(format!(
            "participant {participant} not found"
        )));
    }
    for (rig_id, binding) in &bindings {
        if binding.rig_id != *rig_id {
            return Err(CommandError::Validation("combat rig binding id mismatch".into()));
        }
    }
    let mut candidate = scene.combat.clone();
    let previous = if bindings.is_empty() {
        candidate.rig_bindings.remove(&participant).unwrap_or_default()
    } else {
        candidate.rig_bindings.insert(participant, bindings).unwrap_or_default()
    };
    commit(scene, candidate)?;
    Ok(crate::Command::SetCombatRigBindings { scene_id, participant, bindings: previous })
}

/// Replace a single combat sequence in a scene.
/// Inverse: the previous sequence (if any) or RemoveCombatSequence.
pub fn set_combat_sequence(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    sequence_id: Uuid,
    sequence: WireCombatSequence,
) -> Result<crate::Command, CommandError> {
    if sequence.id != sequence_id {
        return Err(CommandError::Validation(format!(
            "combat sequence id {} does not match payload id {}",
            sequence_id, sequence.id
        )));
    }
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let previous = candidate.sequences.insert(sequence_id, sequence);
    commit(scene, candidate)?;
    match previous {
        Some(prev) => {
            Ok(crate::Command::SetCombatSequence { scene_id, sequence_id, sequence: prev })
        }
        None => Ok(crate::Command::RemoveCombatSequence { scene_id, sequence_id }),
    }
}

/// Remove a combat sequence from a scene.
/// Inverse: SetCombatSequence with the removed sequence.
pub fn remove_combat_sequence(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    sequence_id: Uuid,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let removed = candidate.sequences.remove(&sequence_id).ok_or_else(|| {
        CommandError::Validation(format!("combat sequence {} not found", sequence_id))
    })?;
    commit(scene, candidate)?;
    Ok(crate::Command::SetCombatSequence { scene_id, sequence_id, sequence: removed })
}

/// Add or update a weapon definition.
/// Inverse: the previous weapon (if any) or RemoveWeapon.
pub fn upsert_weapon(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    weapon: WireWeapon,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let weapon_id = weapon.id;
    let previous = candidate.weapons.insert(weapon_id, weapon);
    commit(scene, candidate)?;
    match previous {
        Some(prev) => Ok(crate::Command::UpsertWeapon { scene_id, weapon: prev }),
        None => Ok(crate::Command::RemoveWeapon { scene_id, weapon_id }),
    }
}

/// Remove a weapon definition.
/// Inverse: UpsertWeapon with the removed weapon.
pub fn remove_weapon(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    weapon_id: Uuid,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let removed = candidate.weapons.remove(&weapon_id).ok_or_else(|| {
        CommandError::Validation(format!("weapon {} not found", weapon_id))
    })?;
    commit(scene, candidate)?;
    Ok(crate::Command::UpsertWeapon { scene_id, weapon: removed })
}

/// Add or update a grip definition.
/// Inverse: the previous grip (if any) or RemoveGrip.
pub fn upsert_grip(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    grip: WireGripDefinition,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let grip_id = grip.id;
    let previous = candidate.grips.insert(grip_id, grip);
    commit(scene, candidate)?;
    match previous {
        Some(prev) => Ok(crate::Command::UpsertGrip { scene_id, grip: prev }),
        None => Ok(crate::Command::RemoveGrip { scene_id, grip_id }),
    }
}

/// Remove a grip definition.
/// Inverse: UpsertGrip with the removed grip.
pub fn remove_grip(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    grip_id: Uuid,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let removed = candidate
        .grips
        .remove(&grip_id)
        .ok_or_else(|| CommandError::Validation(format!("grip {} not found", grip_id)))?;
    commit(scene, candidate)?;
    Ok(crate::Command::UpsertGrip { scene_id, grip: removed })
}

/// Add or update a weapon track.
/// Inverse: the previous track (if any) or RemoveWeaponTrack.
pub fn upsert_weapon_track(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    track: WireWeaponTrack,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let weapon_id = track.weapon;
    let previous = candidate.weapon_tracks.insert(weapon_id, track);
    commit(scene, candidate)?;
    match previous {
        Some(prev) => Ok(crate::Command::UpsertWeaponTrack { scene_id, track: prev }),
        None => Ok(crate::Command::RemoveWeaponTrack { scene_id, weapon_id }),
    }
}

/// Remove a weapon track.
/// Inverse: UpsertWeaponTrack with the removed track.
pub fn remove_weapon_track(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    weapon_id: Uuid,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let removed = candidate.weapon_tracks.remove(&weapon_id).ok_or_else(|| {
        CommandError::Validation(format!("weapon track {} not found", weapon_id))
    })?;
    commit(scene, candidate)?;
    Ok(crate::Command::UpsertWeaponTrack { scene_id, track: removed })
}

/// Add or update a correction proposal.
/// Inverse: the previous proposal (if any) or RemoveCorrectionProposal.
pub fn upsert_correction_proposal(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    proposal: WireRootCorrectionProposal,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let proposal_id = proposal.contact;
    let previous = candidate.correction_proposals.insert(proposal_id, proposal);
    commit(scene, candidate)?;
    match previous {
        Some(prev) => {
            Ok(crate::Command::UpsertCorrectionProposal { scene_id, proposal: prev })
        }
        None => Ok(crate::Command::RemoveCorrectionProposal { scene_id, proposal_id }),
    }
}

/// Remove a correction proposal.
/// Inverse: UpsertCorrectionProposal with the removed proposal.
pub fn remove_correction_proposal(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    proposal_id: Uuid,
) -> Result<crate::Command, CommandError> {
    let scene = scene_mut(doc, scene_id)?;
    let mut candidate = scene.combat.clone();
    let removed = candidate.correction_proposals.remove(&proposal_id).ok_or_else(|| {
        CommandError::Validation(format!("correction proposal {} not found", proposal_id))
    })?;
    commit(scene, candidate)?;
    Ok(crate::Command::UpsertCorrectionProposal { scene_id, proposal: removed })
}

fn commit(scene: &mut SceneData, candidate: CombatData) -> Result<(), CommandError> {
    candidate
        .validate(scene)
        .map_err(|error| CommandError::Validation(error.to_string()))?;
    scene.combat = candidate;
    Ok(())
}

fn scene_mut(
    doc: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
) -> Result<&mut SceneData, CommandError> {
    doc.scenes
        .get_mut(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))
}
