//! Face authoring commands (spec §41, `crates/anim_commands/src/commands/face.rs`).
//!
//! Every face command follows the WP03 contract: validate against the
//! CURRENT transactional state, mutate forward, and return the EXACT inverse
//! that restores the pre-state. An error leaves the document UNCHANGED.
//!
//! The face data lives in `ProjectDocument::face` — the authored rig,
//! expression library, face timeline, cel library and dialogue script are
//! saved project data, so they are mutated only through these commands.

use crate::command::Command;
use crate::CommandError;
use anim_project::schema::dialogue::{DialogueLine, StableId, VisemeCue};
use anim_project::schema::expression_library::ExpressionPresetId;
use anim_project::schema::face_blink::{BlinkEvent, BlinkProfile};
use anim_project::schema::face_gaze::GazeFixation;
use anim_project::schema::face_override::FaceCelOverride;
use anim_project::schema::face_rig::FaceChannelId;
use anim_project::schema::face_timeline::{
    ActingLane, ActingLaneId, FaceKeyframe, FaceTimeline,
};
use anim_project::ProjectDocument;

/// The face container of a document.
fn face_mut(txn: &mut ProjectDocument) -> &mut anim_project::schema::face_data::FaceData {
    &mut txn.face
}

/// Reject a non-finite value before it reaches the document.
fn finite(value: f64, what: &str) -> Result<f64, CommandError> {
    if !value.is_finite() {
        return Err(CommandError::Validation(format!("{what} must be finite")));
    }
    Ok(value)
}

/// Add (or replace) one keyed face channel value.
///
/// The inverse restores the previous key at that position, or removes the
/// key when there was none.
pub fn add_face_key(
    txn: &mut ProjectDocument,
    key: FaceKeyframe,
) -> Result<Command, CommandError> {
    finite(key.value, "face key value")?;
    let face = face_mut(txn);
    let previous = face
        .timeline
        .keys
        .iter()
        .find(|k| k.channel == key.channel && k.tick == key.tick)
        .cloned();
    face.timeline.keys.retain(|k| !(k.channel == key.channel && k.tick == key.tick));
    face.timeline.keys.push(key.clone());
    face.timeline.keys.sort_by(|a, b| {
        a.channel.0.cmp(&b.channel.0).then(a.tick.to_f64().total_cmp(&b.tick.to_f64()))
    });
    Ok(match previous {
        Some(old) => Command::AddFaceKey { key: old },
        None => Command::RemoveFaceKeys { channel: key.channel, ticks: vec![key.tick] },
    })
}

/// Remove the keyed face values at the given ticks of one channel.
///
/// The inverse restores the removed keys verbatim.
pub fn remove_face_keys(
    txn: &mut ProjectDocument,
    channel: FaceChannelId,
    ticks: &[anim_core::FramePos],
) -> Result<Command, CommandError> {
    let face = face_mut(txn);
    let removed: Vec<FaceKeyframe> = face
        .timeline
        .keys
        .iter()
        .filter(|k| k.channel == channel && ticks.contains(&k.tick))
        .cloned()
        .collect();
    if removed.is_empty() {
        return Err(CommandError::Validation(format!(
            "no face keys at the requested ticks on channel {channel:?}"
        )));
    }
    face.timeline.keys.retain(|k| !(k.channel == channel && ticks.contains(&k.tick)));
    Ok(Command::RestoreFaceKeys { keys: removed })
}

/// Restore keyed face values verbatim (the undo side of a removal).
pub fn restore_face_keys(
    txn: &mut ProjectDocument,
    keys: Vec<FaceKeyframe>,
) -> Result<Command, CommandError> {
    let face = face_mut(txn);
    for key in &keys {
        face.timeline.keys.retain(|k| !(k.channel == key.channel && k.tick == key.tick));
        face.timeline.keys.push(key.clone());
    }
    face.timeline.keys.sort_by(|a, b| {
        a.channel.0.cmp(&b.channel.0).then(a.tick.to_f64().total_cmp(&b.tick.to_f64()))
    });
    // The notional inverse is the removal that created it.
    Ok(Command::RemoveFaceKeys {
        channel: keys.first().map(|k| k.channel).unwrap_or(FaceChannelId::from_u8(0)),
        ticks: keys.iter().map(|k| k.tick).collect(),
    })
}

/// Apply the baseline expression of the face.
pub fn apply_expression(
    txn: &mut ProjectDocument,
    preset: ExpressionPresetId,
    intensity: f64,
) -> Result<Command, CommandError> {
    finite(intensity, "expression intensity")?;
    if !(0.0..=1.0).contains(&intensity) {
        return Err(CommandError::Validation(format!(
            "expression intensity {intensity} is outside [0,1]"
        )));
    }
    let face = face_mut(txn);
    if face.expressions.resolve(preset).is_none() {
        return Err(CommandError::Validation(format!(
            "expression preset {preset:?} not found"
        )));
    }
    let previous = (face.baseline_preset, face.baseline_intensity);
    face.baseline_preset = Some(preset);
    face.baseline_intensity = intensity;
    Ok(Command::RestoreFaceData { face: restore_face_data_from(txn, previous) })
}

/// Set (or replace) an acting lane.
pub fn set_acting_lane(
    txn: &mut ProjectDocument,
    lane: ActingLane,
) -> Result<Command, CommandError> {
    finite(lane.weight, "lane weight")?;
    if !(0.0..=1.0).contains(&lane.weight) {
        return Err(CommandError::Validation(format!(
            "lane weight {} is outside [0,1]",
            lane.weight
        )));
    }
    if lane.range.1.to_f64() < lane.range.0.to_f64() {
        return Err(CommandError::Validation("acting lane range is inverted".into()));
    }
    if let Some(preset) = lane.preset {
        if txn.face.expressions.resolve(preset).is_none() {
            return Err(CommandError::Validation(format!(
                "expression preset {preset:?} not found"
            )));
        }
    }
    let lane_id = lane.id;
    let previous = txn.face.timeline.lanes.iter().find(|l| l.id == lane_id).cloned();
    let face = face_mut(txn);
    face.timeline.lanes.retain(|l| l.id != lane_id);
    face.timeline.lanes.push(lane);
    face.timeline
        .lanes
        .sort_by(|a, b| a.priority.cmp(&b.priority).then(a.id.0.cmp(&b.id.0)));
    Ok(match previous {
        Some(old) => Command::SetActingLane { lane: old },
        None => Command::RemoveActingLane { id: lane_id },
    })
}

/// Remove an acting lane.
pub fn remove_acting_lane(
    txn: &mut ProjectDocument,
    id: ActingLaneId,
) -> Result<Command, CommandError> {
    let lane =
        txn.face.timeline.lanes.iter().find(|l| l.id == id).cloned().ok_or_else(|| {
            CommandError::Validation(format!("acting lane {id:?} not found"))
        })?;
    face_mut(txn).timeline.lanes.retain(|l| l.id != id);
    Ok(Command::SetActingLane { lane })
}

/// Restore the whole face timeline verbatim.
pub fn restore_face_timeline(
    txn: &mut ProjectDocument,
    timeline: FaceTimeline,
) -> Result<Command, CommandError> {
    let previous = txn.face.timeline.clone();
    txn.face.timeline = timeline;
    Ok(Command::RestoreFaceTimeline { timeline: previous })
}

/// Restore the whole face container verbatim.
pub fn restore_face_data(
    txn: &mut ProjectDocument,
    face: anim_project::schema::face_data::FaceData,
) -> Result<Command, CommandError> {
    let previous = txn.face.clone();
    txn.face = face;
    Ok(Command::RestoreFaceData { face: previous })
}

/// Build a face container that carries the given baseline state.
fn restore_face_data_from(
    txn: &ProjectDocument,
    baseline: (Option<ExpressionPresetId>, f64),
) -> anim_project::schema::face_data::FaceData {
    let mut face = txn.face.clone();
    face.baseline_preset = baseline.0;
    face.baseline_intensity = baseline.1;
    face
}

/// Add a blink to the stored schedule.
///
/// The schedule is stored project data so a redo never re-runs the
/// generator.
pub fn add_blink(
    txn: &mut ProjectDocument,
    blink: BlinkEvent,
) -> Result<Command, CommandError> {
    finite(blink.amplitude, "blink amplitude")?;
    let face = face_mut(txn);
    let index = face.blinks.iter().position(|b| b.start == blink.start);
    match index {
        Some(i) => {
            let previous = face.blinks[i].clone();
            face.blinks[i] = blink;
            Ok(Command::AddBlink { blink: previous })
        }
        None => {
            let start = blink.start;
            face.blinks.push(blink);
            face.blinks.sort_by(|a, b| a.start.to_f64().total_cmp(&b.start.to_f64()));
            Ok(Command::RemoveBlink { start })
        }
    }
}

/// Remove a blink from the stored schedule.
pub fn remove_blink(
    txn: &mut ProjectDocument,
    start: anim_core::FramePos,
) -> Result<Command, CommandError> {
    let face = face_mut(txn);
    let index =
        face.blinks.iter().position(|b| b.start == start).ok_or_else(|| {
            CommandError::Validation(format!("no blink at frame {start:?}"))
        })?;
    let removed = face.blinks.remove(index);
    Ok(Command::AddBlink { blink: removed })
}

/// Replace the stored blink schedule.
///
/// The schedule is supplied by the caller (the generator is a pure function
/// of the epoch and the profile); the command stores the RESULT so a redo
/// never re-runs it.
pub fn regenerate_blinks(
    txn: &mut ProjectDocument,
    profile: BlinkProfile,
    blinks: Vec<BlinkEvent>,
) -> Result<Command, CommandError> {
    for blink in &blinks {
        finite(blink.amplitude, "blink amplitude")?;
    }
    for w in blinks.windows(2) {
        if w[1].start.to_f64() < w[0].start.to_f64() {
            return Err(CommandError::Validation(
                "the blink schedule is not in ascending order".into(),
            ));
        }
    }
    let face = face_mut(txn);
    let previous = (face.blink_profile, std::mem::replace(&mut face.blinks, blinks));
    face.blink_profile = profile;
    Ok(Command::RestoreFaceData { face: restore_blink_data_from(txn, previous) })
}

/// Build a face container that carries the given blink state.
fn restore_blink_data_from(
    txn: &ProjectDocument,
    previous: (BlinkProfile, Vec<BlinkEvent>),
) -> anim_project::schema::face_data::FaceData {
    let mut face = txn.face.clone();
    face.blink_profile = previous.0;
    face.blinks = previous.1;
    face
}

/// Add an authored gaze fixation.
pub fn add_gaze_fixation(
    txn: &mut ProjectDocument,
    fixation: GazeFixation,
) -> Result<Command, CommandError> {
    let face = face_mut(txn);
    let index = face
        .fixations
        .iter()
        .position(|f| f.onset == fixation.onset && f.target == fixation.target);
    match index {
        Some(i) => {
            let previous = face.fixations[i];
            face.fixations[i] = fixation;
            Ok(Command::AddGazeFixation { fixation: previous })
        }
        None => {
            face.fixations.push(fixation);
            face.fixations.sort_by(|a, b| a.onset.to_f64().total_cmp(&b.onset.to_f64()));
            Ok(Command::RemoveGazeFixation { onset: fixation.onset })
        }
    }
}

/// Remove an authored gaze fixation.
pub fn remove_gaze_fixation(
    txn: &mut ProjectDocument,
    onset: anim_core::FramePos,
) -> Result<Command, CommandError> {
    let face = face_mut(txn);
    let index = face.fixations.iter().position(|f| f.onset == onset).ok_or_else(|| {
        CommandError::Validation(format!("no gaze fixation at {onset:?}"))
    })?;
    let removed = face.fixations.remove(index);
    Ok(Command::AddGazeFixation { fixation: removed })
}

/// Add a viseme cue to a dialogue line.
pub fn add_viseme_cue(
    txn: &mut ProjectDocument,
    line_index: usize,
    cue: VisemeCue,
) -> Result<Command, CommandError> {
    finite(cue.strength, "viseme cue strength")?;
    if cue.end.to_f64() <= cue.start.to_f64() {
        return Err(CommandError::Validation(
            "viseme cue has a non-positive duration".into(),
        ));
    }
    let line = txn.face.dialogue.lines.get_mut(line_index).ok_or_else(|| {
        CommandError::Validation(format!("dialogue line {line_index} not found"))
    })?;
    let cue_id = cue.id;
    if let Some(existing) = line.cues.iter_mut().find(|c| c.id == cue.id) {
        let previous = existing.clone();
        *existing = cue;
        return Ok(Command::AddVisemeCue { line: line_index, cue: previous });
    }
    line.cues.push(cue);
    line.cues.sort_by(|a, b| a.start.to_f64().total_cmp(&b.start.to_f64()));
    Ok(Command::RemoveVisemeCue { line: line_index, id: cue_id })
}

/// Remove a viseme cue from a dialogue line.
pub fn remove_viseme_cue(
    txn: &mut ProjectDocument,
    line_index: usize,
    id: StableId,
) -> Result<Command, CommandError> {
    let line = txn.face.dialogue.lines.get_mut(line_index).ok_or_else(|| {
        CommandError::Validation(format!("dialogue line {line_index} not found"))
    })?;
    let index =
        line.cues.iter().position(|c| c.id == id).ok_or_else(|| {
            CommandError::Validation(format!("viseme cue {id:?} not found"))
        })?;
    let removed = line.cues.remove(index);
    Ok(Command::AddVisemeCue { line: line_index, cue: removed })
}

/// Replace the whole viseme cue list of a dialogue line.
///
/// The cue list is stored in the transaction, so a redo never re-runs the
/// importer.
pub fn replace_viseme_cues(
    txn: &mut ProjectDocument,
    line_index: usize,
    cues: Vec<VisemeCue>,
) -> Result<Command, CommandError> {
    for cue in &cues {
        finite(cue.strength, "viseme cue strength")?;
        if cue.end.to_f64() <= cue.start.to_f64() {
            return Err(CommandError::Validation(
                "viseme cue has a non-positive duration".into(),
            ));
        }
    }
    for w in cues.windows(2) {
        if w[1].start.to_f64() < w[0].start.to_f64() {
            return Err(CommandError::Validation(
                "the viseme cue list is not in ascending order".into(),
            ));
        }
    }
    let line = txn.face.dialogue.lines.get_mut(line_index).ok_or_else(|| {
        CommandError::Validation(format!("dialogue line {line_index} not found"))
    })?;
    let previous = std::mem::replace(&mut line.cues, cues);
    Ok(Command::ReplaceVisemeCues { line: line_index, cues: previous })
}

/// Attach a dialogue line (with its viseme cues) to the project.
pub fn attach_dialogue(
    txn: &mut ProjectDocument,
    line: DialogueLine,
) -> Result<Command, CommandError> {
    if line.end.to_f64() < line.start.to_f64() {
        return Err(CommandError::Validation("dialogue line range is inverted".into()));
    }
    for cue in &line.cues {
        if cue.end.to_f64() <= cue.start.to_f64() {
            return Err(CommandError::Validation(
                "viseme cue has a non-positive duration".into(),
            ));
        }
    }
    let face = face_mut(txn);
    let index = face.dialogue.lines.len();
    face.dialogue.lines.push(line);
    Ok(Command::RemoveDialogueLine { index })
}

/// Remove an attached dialogue line.
pub fn remove_dialogue_line(
    txn: &mut ProjectDocument,
    index: usize,
) -> Result<Command, CommandError> {
    let face = face_mut(txn);
    if index >= face.dialogue.lines.len() {
        return Err(CommandError::Validation(format!("dialogue line {index} not found")));
    }
    let removed = face.dialogue.lines.remove(index);
    Ok(Command::AttachDialogue { line: removed })
}

/// Add a close-up cel override.
///
/// The whole record is stored, not just its name: `cels` keeps the
/// `FaceKey -> CelRef` lookup the solver indexes, and `overrides` keeps the
/// `range`/`layer`/`blend`/`cull_mask`/`priority` the author supplied, which is
/// what the renderer needs in order to know which deformed parts to omit
/// (spec WP19). The inverse restores the whole face container, so it restores
/// both halves — including the case where the key had no cel before.
pub fn add_face_cel_override(
    txn: &mut ProjectDocument,
    record: FaceCelOverride,
) -> Result<Command, CommandError> {
    let previous = txn.face.clone();
    txn.face.insert_override(record.clone());
    txn.face.cels.insert(record.key, record.cel);
    Ok(Command::RestoreFaceData { face: previous })
}

/// Remove a close-up cel override.
pub fn remove_face_cel_override(
    txn: &mut ProjectDocument,
    key: anim_project::schema::face_override::FaceKey,
) -> Result<Command, CommandError> {
    if txn.face.cels.get(&key).is_none() {
        return Err(CommandError::Validation(format!("no face cel for key {key:?}")));
    }
    let previous = txn.face.clone();
    txn.face.cels.entries.remove(&key);
    // The record and the name are one authoring act; removing only the name
    // would leave a record pointing at a cel the library no longer holds, which
    // `FaceData::validate` refuses.
    txn.face.remove_overrides_for_key(&key);
    Ok(Command::RestoreFaceData { face: previous })
}

/// Set the project's face-part bindings exactly (spec §41; WP19 cull-mask
/// semantics).
///
/// `FaceData.parts` is what makes an override's `cull_mask` mean anything: a
/// mask bit names a node only through these bindings, and
/// `anim_render::face_draw::apply_face_cel` refuses a mask containing unbound
/// bits. Before this command the only way to populate the list was a raw
/// document edit — the export pixel tests assigned `doc.face.parts` and wrote
/// the file directly, so the partial-cel path was reachable ONLY by bypassing
/// the single mutation boundary (spec §19). Validation mirrors
/// `FaceData::validate` at the command edge (bit < 32, nodes unique, bits
/// unique) so a refusal lands here rather than at load time, and the stored
/// list is canonically sorted by `(mask_bit, node)` for the same reason
/// `insert_override` sorts by `id`: the saved bytes must not depend on the
/// order the author passed the bindings in.
pub fn set_face_parts(
    txn: &mut ProjectDocument,
    mut parts: Vec<anim_project::schema::face_data::FacePartBinding>,
) -> Result<Command, CommandError> {
    let mut seen_nodes = std::collections::BTreeSet::new();
    let mut seen_bits = std::collections::BTreeSet::new();
    for part in &parts {
        if part.mask_bit >= 32 {
            return Err(CommandError::Validation(format!(
                "face part mask bit {} is outside 0..32",
                part.mask_bit
            )));
        }
        if !seen_nodes.insert(part.node) {
            return Err(CommandError::Validation(format!(
                "face part node {:?} is bound twice",
                part.node
            )));
        }
        if !seen_bits.insert(part.mask_bit) {
            return Err(CommandError::Validation(format!(
                "face part mask bit {} is bound twice",
                part.mask_bit
            )));
        }
    }
    parts.sort_by_key(|part| (part.mask_bit, part.node));
    let previous = txn.face.clone();
    txn.face.parts = parts;
    Ok(Command::RestoreFaceData { face: previous })
}

/// Set the global face amplitude.
pub fn set_face_amplitude(
    txn: &mut ProjectDocument,
    amplitude: f64,
) -> Result<Command, CommandError> {
    finite(amplitude, "face amplitude")?;
    if !(0.0..=1.0).contains(&amplitude) {
        return Err(CommandError::Validation(format!(
            "face amplitude {amplitude} is outside [0,1]"
        )));
    }
    let previous = txn.face.amplitude;
    txn.face.amplitude = amplitude;
    Ok(Command::SetFaceAmplitude { amplitude: previous })
}

/// Set the blink epoch (re-keys the blink stream; 0 = default).
pub fn set_blink_epoch(
    txn: &mut ProjectDocument,
    epoch: u32,
) -> Result<Command, CommandError> {
    let previous = txn.face.blink_epoch;
    txn.face.blink_epoch = epoch;
    Ok(Command::SetBlinkEpoch { epoch: previous })
}
