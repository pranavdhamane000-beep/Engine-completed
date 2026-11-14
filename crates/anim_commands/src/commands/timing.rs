//! Timing / dope-sheet commands (spec §43, WP21).
//!
//! Every command follows the WP03 contract: validate against the CURRENT
//! transactional state, mutate forward, and return the EXACT inverse that
//! restores the pre-state. An error leaves the document UNCHANGED (the
//! processor executes on a clone, and every handler here validates the
//! WHOLE batch before the first write).
//!
//! Key identity in this engine is `(node, property, exact time)`; moving a
//! key therefore creates a NEW derived view id (`timing::model::KeySlot`),
//! which is exactly §43's "paste assigns new IDs" rule.

use crate::command::Command;
use crate::CommandError;
use anim_core::{NodeId, Rational, SceneId};
use anim_project::property::{Easing, PropertyTrack};
use anim_project::schema::annotations::{Annotation, AnnotationId};
use anim_project::schema::timing::{
    ClipboardKey, ClipboardPayloadV1, DrawableGroupId, ExposureMapData, MarkerId,
    PhaseMarker, PoseGhostData, PoseGhostId, TimingPreferences,
};
use anim_project::ProjectDocument;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A reference to one authored key by its identity triple.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KeyRef {
    pub node: NodeId,
    pub property: String,
    pub time: Rational,
}

impl KeyRef {
    pub fn new(node: NodeId, property: impl Into<String>, time: Rational) -> Self {
        Self { node, property: property.into(), time }
    }
}

/// One key relocation: `from` must exist, `to` must be free.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyMove {
    pub node: NodeId,
    pub property: String,
    pub from: Rational,
    pub to: Rational,
}

/// How a paste resolves overlap with existing keys (spec §43: shifted,
/// refused or overwritten ONLY by explicit policy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PastePolicy {
    /// Reject the paste when any target time is occupied.
    Refuse,
    /// Shift the WHOLE payload forward by the smallest exact offset that
    /// clears every collision (deterministic candidate search).
    Shift,
    /// Replace the keys sitting at the target times (they are restored
    /// verbatim by undo).
    Overwrite,
}

/// The scene a command mutates.
fn scene_mut(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
) -> Result<&mut anim_project::scene::SceneData, CommandError> {
    txn.scenes
        .get_mut(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))
}

fn node_track(
    txn: &ProjectDocument,
    scene_id: SceneId,
    node: NodeId,
    property: &str,
) -> Result<PropertyTrack, CommandError> {
    let scene = txn
        .scenes
        .get(&scene_id)
        .ok_or_else(|| CommandError::Validation(format!("scene {scene_id} not found")))?;
    let node = scene
        .nodes
        .get(&node)
        .ok_or_else(|| CommandError::Validation(format!("node {node} not found")))?;
    Ok(node.properties.get(property).cloned().unwrap_or_default())
}

fn require_key(
    track: &PropertyTrack,
    time: &Rational,
    what: &str,
) -> Result<anim_project::property::PropertyKey, CommandError> {
    track.key_at(time).cloned().ok_or_else(|| {
        CommandError::Validation(format!("{what}: no key at exact time {time}"))
    })
}

/// Write a computed track state back into the document.
fn set_track(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node: NodeId,
    property: &str,
    track: PropertyTrack,
) -> Result<(), CommandError> {
    // Invariant: a defaultless, key-less track is an execution artifact of
    // the read-materialize-write path, never authored data — an absent map
    // entry and an empty track are DIFFERENT documents. Purge it so a
    // deletion that empties a track restores the absent shape byte-exactly.
    // A track whose authored default survives (default.is_none() gate) is
    // project data and stays.
    if track.keys.is_empty() && track.default.is_none() {
        return remove_track(txn, scene_id, node, property);
    }
    let scene = scene_mut(txn, scene_id)?;
    let node = scene
        .nodes
        .get_mut(&node)
        .ok_or_else(|| CommandError::Validation(format!("node {node} not found")))?;
    node.properties.insert(property.to_string(), track);
    Ok(())
}

/// Remove a property track entry entirely (the exact shape of "this
/// property never had keys").
fn remove_track(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node: NodeId,
    property: &str,
) -> Result<(), CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let node = scene
        .nodes
        .get_mut(&node)
        .ok_or_else(|| CommandError::Validation(format!("node {node} not found")))?;
    node.properties.remove(property);
    Ok(())
}

// ------------------------------------------------------------------ moves

/// Relocate keys on the timeline (spec §43 `MoveKeys`).
///
/// All moves validate before any write: every source key must exist, no
/// two sources may share an identity, every target time must be positive,
/// and the resulting track must keep strictly increasing unique times.
pub fn move_keys(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    moves: Vec<KeyMove>,
) -> Result<Command, CommandError> {
    if moves.is_empty() {
        return Err(CommandError::Validation("move_keys: empty selection".into()));
    }
    // Group by track; validate identity uniqueness inside the batch.
    let mut by_track: BTreeMap<(NodeId, String), Vec<(Rational, Rational)>> =
        BTreeMap::new();
    for mv in &moves {
        if mv.property.is_empty() {
            return Err(CommandError::Validation("move_keys: empty property name".into()));
        }
        let group = by_track.entry((mv.node, mv.property.clone())).or_default();
        if group.iter().any(|(from, _)| *from == mv.from) {
            return Err(CommandError::Validation(format!(
                "move_keys: duplicate source key ({}, {}, {})",
                mv.node, mv.property, mv.from
            )));
        }
        group.push((mv.from, mv.to));
    }
    // Compute every final track BEFORE mutating.
    let mut computed: Vec<((NodeId, String), PropertyTrack)> = Vec::new();
    for ((node, property), pairs) in &by_track {
        let mut track = node_track(txn, scene_id, *node, property)?;
        if track.keys.is_empty() {
            return Err(CommandError::Validation(format!(
                "move_keys: property {property} on node {node} has no keys"
            )));
        }
        // Remove the movers, remember their payload. `carried[i]` is the
        // payload of `pairs[i]` by construction — pairing by index, never
        // by re-searching times, because a contiguous chain ((1→2) then
        // (2→3)) makes an earlier rewrite satisfy a later `from` and
        // silently walk every payload one key too far.
        let mut carried: Vec<anim_project::property::PropertyKey> = Vec::new();
        for (from, _to) in pairs {
            require_key(&track, from, "move_keys")?;
            let idx = track
                .keys
                .iter()
                .position(|k| k.time == *from)
                .expect("presence checked above");
            carried.push(track.keys.remove(idx));
        }
        for (key, (_, to)) in carried.iter_mut().zip(pairs.iter()) {
            key.time = *to;
        }
        for key in carried {
            if track.key_at(&key.time).is_some() {
                return Err(CommandError::Validation(format!(
                    "move_keys: target time {} is already occupied on ({}, {})",
                    key.time, *node, property
                )));
            }
            track.upsert_key(key);
        }
        track
            .validate()
            .map_err(|e| CommandError::Validation(format!("move_keys: {e}")))?;
        computed.push(((*node, property.clone()), track));
    }
    // Commit (no failure path remains).
    for ((node, property), track) in computed {
        set_track(txn, scene_id, node, &property, track)?;
    }
    // Inverse: the same moves reversed.
    let inverse = moves
        .into_iter()
        .map(|mv| KeyMove {
            node: mv.node,
            property: mv.property,
            from: mv.to,
            to: mv.from,
        })
        .collect();
    Ok(Command::MoveKeys { scene_id, moves: inverse })
}

/// Stretch/compress key times about an anchor (spec §43 `ScaleKeys`).
///
/// `new_time = anchor + (time - anchor) * factor` on exact rationals. The
/// inverse scales by the reciprocal about the same anchor.
pub fn scale_keys(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    keys: Vec<KeyRef>,
    anchor: Rational,
    factor: Rational,
) -> Result<Command, CommandError> {
    if keys.is_empty() {
        return Err(CommandError::Validation("scale_keys: empty selection".into()));
    }
    if factor.is_zero() {
        return Err(CommandError::Validation(
            "scale_keys: factor must be nonzero (a zero scale collapses all keys)".into(),
        ));
    }
    // 1/factor exactly: swap the reduced num/den.
    let reciprocal = Rational::new(factor.den(), factor.num()).map_err(|e| {
        CommandError::Validation(format!("scale_keys: reciprocal of {factor}: {e}"))
    })?;
    let mut by_track: BTreeMap<(NodeId, String), Vec<(Rational, Rational)>> =
        BTreeMap::new();
    for key in &keys {
        let track = node_track(txn, scene_id, key.node, &key.property)?;
        require_key(&track, &key.time, "scale_keys")?;
        let scaled = key
            .time
            .checked_sub(anchor)
            .and_then(|d| d.checked_mul(factor))
            .and_then(|s| s.checked_add(anchor))
            .map_err(|e| CommandError::Validation(format!("scale_keys: {e}")))?;
        by_track
            .entry((key.node, key.property.clone()))
            .or_default()
            .push((key.time, scaled));
    }
    // Reuse the move machinery (same final-state validation).
    let moves: Vec<KeyMove> = by_track
        .into_iter()
        .flat_map(|((node, property), pairs)| {
            pairs.into_iter().map(move |(from, to)| KeyMove {
                node,
                property: property.clone(),
                from,
                to,
            })
        })
        .collect();
    move_keys(txn, scene_id, moves.clone())?;
    // The inverse scales by the reciprocal about the same anchor, applied
    // to the keys AT THEIR NEW TIMES (identity includes time).
    let scaled_keys: Vec<KeyRef> = {
        let mut refs: Vec<KeyRef> = moves
            .iter()
            .map(|mv| KeyRef::new(mv.node, mv.property.clone(), mv.to))
            .collect();
        refs.sort_unstable();
        refs
    };
    Ok(Command::ScaleKeys { scene_id, keys: scaled_keys, anchor, factor: reciprocal })
}

/// Shift keys by an exact relative delta (spec §43 `NudgeKeys`).
pub fn nudge_keys(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    keys: Vec<KeyRef>,
    delta: Rational,
) -> Result<Command, CommandError> {
    if delta.is_zero() {
        return Err(CommandError::Validation(
            "nudge_keys: zero delta changes nothing".into(),
        ));
    }
    let moves: Vec<KeyMove> = keys
        .iter()
        .map(|k| {
            let to = k
                .time
                .checked_add(delta)
                .map_err(|e| CommandError::Validation(format!("nudge_keys: {e}")))?;
            Ok(KeyMove { node: k.node, property: k.property.clone(), from: k.time, to })
        })
        .collect::<Result<_, CommandError>>()?;
    move_keys(txn, scene_id, moves)
}

// ------------------------------------------------------------------ keys

/// Place (or replace) one key. Inverse restores the previous track state
/// exactly: either the replaced key or a removal of the new key.
pub fn place_key(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node: NodeId,
    property: String,
    key: anim_project::property::PropertyKey,
) -> Result<Command, CommandError> {
    if property.is_empty() {
        return Err(CommandError::Validation("place_key: empty property name".into()));
    }
    key.value
        .validate()
        .map_err(|e| CommandError::Validation(format!("place_key: {e}")))?;
    let mut track = node_track(txn, scene_id, node, &property)?;
    let replaced = track.key_at(&key.time).cloned();
    track.upsert_key(key.clone());
    track.validate().map_err(|e| CommandError::Validation(format!("place_key: {e}")))?;
    set_track(txn, scene_id, node, &property, track)?;
    Ok(match replaced {
        Some(old) => Command::PlaceKey { scene_id, node, property, key: old },
        None => Command::DeleteSelection {
            scene_id,
            keys: vec![KeyRef::new(node, property, key.time)],
        },
    })
}

/// Remove every key listed (spec §43 `DeleteSelection`); the inverse
/// restores the removed key payloads verbatim.
pub fn delete_selection(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    keys: Vec<KeyRef>,
) -> Result<Command, CommandError> {
    if keys.is_empty() {
        return Err(CommandError::Validation("delete_selection: empty selection".into()));
    }
    let mut seen: Vec<(NodeId, String, Rational)> = Vec::new();
    for k in &keys {
        let identity = (k.node, k.property.clone(), k.time);
        if seen.contains(&identity) {
            return Err(CommandError::Validation(format!(
                "delete_selection: duplicate key ({}, {}, {})",
                k.node, k.property, k.time
            )));
        }
        seen.push(identity);
    }
    // Capture payloads first (all-or-nothing).
    let mut removed: Vec<ClipboardKey> = Vec::new();
    for k in &keys {
        let track = node_track(txn, scene_id, k.node, &k.property)?;
        let key = require_key(&track, &k.time, "delete_selection")?;
        removed.push(ClipboardKey {
            node: k.node,
            property: k.property.clone(),
            time: k.time,
            value: key.value,
            easing: key.easing,
        });
    }
    // Group removals per track and write once per track.
    let mut by_track: BTreeMap<(NodeId, String), Vec<Rational>> = BTreeMap::new();
    for k in &keys {
        by_track.entry((k.node, k.property.clone())).or_default().push(k.time);
    }
    for ((node, property), times) in by_track {
        let mut track = node_track(txn, scene_id, node, &property)?;
        for t in &times {
            if let Some(idx) = track.keys.iter().position(|k| k.time == *t) {
                track.keys.remove(idx);
            }
        }
        set_track(txn, scene_id, node, &property, track)?;
    }
    Ok(Command::RestoreKeys { scene_id, keys: removed })
}

/// Re-insert keys captured by a removal (the undo side of
/// `DeleteSelection`/`RemoveHolds`). Every key must land on a free time.
pub fn restore_keys(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    keys: Vec<ClipboardKey>,
) -> Result<Command, CommandError> {
    if keys.is_empty() {
        return Err(CommandError::Validation("restore_keys: empty payload".into()));
    }
    let mut by_track: BTreeMap<(NodeId, String), Vec<&ClipboardKey>> = BTreeMap::new();
    for k in &keys {
        by_track.entry((k.node, k.property.clone())).or_default().push(k);
    }
    for ((node, property), group) in by_track {
        let mut track = node_track(txn, scene_id, node, &property)?;
        for k in group {
            if track.key_at(&k.time).is_some() {
                return Err(CommandError::Validation(format!(
                    "restore_keys: time {} already occupied on ({}, {})",
                    k.time, node, property
                )));
            }
            track.upsert_key(anim_project::property::PropertyKey {
                time: k.time,
                value: k.value.clone(),
                easing: k.easing,
            });
        }
        track
            .validate()
            .map_err(|e| CommandError::Validation(format!("restore_keys: {e}")))?;
        set_track(txn, scene_id, node, &property, track)?;
    }
    let refs =
        keys.iter().map(|k| KeyRef::new(k.node, k.property.clone(), k.time)).collect();
    Ok(Command::DeleteSelection { scene_id, keys: refs })
}

// ------------------------------------------------------------ holds

/// Make every key in `[start, end)` stepped (spec §43 `HoldRange`): the
/// pose holds until the following key, which is the dope-sheet meaning of
/// a hold/exposure extension. The inverse restores each key's previous
/// easing exactly.
pub fn hold_range(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node: NodeId,
    property: String,
    start: Rational,
    end: Rational,
) -> Result<Command, CommandError> {
    if end <= start {
        return Err(CommandError::Validation(format!(
            "hold_range: end {end} must be after start {start}"
        )));
    }
    let mut track = node_track(txn, scene_id, node, &property)?;
    let affected: Vec<usize> = track
        .keys
        .iter()
        .enumerate()
        .filter(|(_, k)| k.time >= start && k.time < end)
        .map(|(i, _)| i)
        .collect();
    if affected.is_empty() {
        return Err(CommandError::Validation(format!(
            "hold_range: no key lies in [{start}, {end}) of ({node}, {property})"
        )));
    }
    let mut previous: Vec<(Rational, Easing)> = Vec::with_capacity(affected.len());
    for i in affected {
        previous.push((track.keys[i].time, track.keys[i].easing));
        track.keys[i].easing = Easing::Step;
    }
    set_track(txn, scene_id, node, &property, track)?;
    Ok(Command::SetKeyEasings { scene_id, node, property, easings: previous })
}

/// Set explicit easings on listed keys (the inverse of `HoldRange`, and a
/// command in its own right). Returns the easings it replaced.
pub fn set_key_easings(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node: NodeId,
    property: String,
    easings: Vec<(Rational, Easing)>,
) -> Result<Command, CommandError> {
    if easings.is_empty() {
        return Err(CommandError::Validation("set_key_easings: empty payload".into()));
    }
    let mut track = node_track(txn, scene_id, node, &property)?;
    let mut replaced: Vec<(Rational, Easing)> = Vec::with_capacity(easings.len());
    for (time, easing) in &easings {
        let idx = track.keys.iter().position(|k| &k.time == time).ok_or_else(|| {
            CommandError::Validation(format!(
                "set_key_easings: no key at {time} on ({node}, {property})"
            ))
        })?;
        replaced.push((track.keys[idx].time, track.keys[idx].easing));
        track.keys[idx].easing = *easing;
    }
    set_track(txn, scene_id, node, &property, track)?;
    Ok(Command::SetKeyEasings { scene_id, node, property, easings: replaced })
}

/// Delete redundant hold keys in `[start, end)` (spec §43 step 7 — the
/// compaction proposed by `timing::spacing::detect_redundant_holds`).
/// A key is redundant when it repeats the previous key's value exactly.
/// Removal is one transaction: everything validates, then one write.
pub fn remove_holds(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    node: NodeId,
    property: String,
    start: Rational,
    end: Rational,
) -> Result<Command, CommandError> {
    if end <= start {
        return Err(CommandError::Validation(format!(
            "remove_holds: end {end} must be after start {start}"
        )));
    }
    let mut track = node_track(txn, scene_id, node, &property)?;
    let drop: Vec<usize> = track
        .keys
        .iter()
        .enumerate()
        .filter(|(i, k)| {
            *i > 0 && k.time >= start && k.time < end && track.keys[i - 1].value == k.value
        })
        .map(|(i, _)| i)
        .collect();
    if drop.is_empty() {
        return Err(CommandError::Validation(format!(
            "remove_holds: no redundant duplicate-value key lies in [{start}, {end}) of ({node}, {property})"
        )));
    }
    let mut removed: Vec<ClipboardKey> = Vec::with_capacity(drop.len());
    for i in drop.iter().rev() {
        let k = &track.keys[*i];
        removed.push(ClipboardKey {
            node,
            property: property.clone(),
            time: k.time,
            value: k.value.clone(),
            easing: k.easing,
        });
    }
    removed.reverse();
    for i in drop.iter().rev() {
        track.keys.remove(*i);
    }
    track.validate().map_err(|e| CommandError::Validation(format!("remove_holds: {e}")))?;
    set_track(txn, scene_id, node, &property, track)?;
    Ok(Command::RestoreKeys { scene_id, keys: removed })
}

// ---------------------------------------------------------- exposure

/// Install or clear a drawable group's exposure schedule (spec §43
/// `ReexposeRange`). Clearing is explicit (`map: None`) — no automatic
/// exposure change ever happens.
pub fn reexpose_range(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    group: DrawableGroupId,
    map: Option<ExposureMapData>,
) -> Result<Command, CommandError> {
    {
        let scene = scene_mut(txn, scene_id)?;
        if !scene.nodes.contains_key(&group.0) {
            return Err(CommandError::Validation(format!(
                "reexpose_range: group node {} missing from scene {scene_id}",
                group.0
            )));
        }
    }
    if let Some(map) = &map {
        if map.group != group {
            return Err(CommandError::Validation(format!(
                "reexpose_range: payload group {} disagrees with requested group {}",
                map.group.0, group.0
            )));
        }
        map.validate()
            .map_err(|e| CommandError::Validation(format!("reexpose_range: {e}")))?;
    }
    let scene = scene_mut(txn, scene_id)?;
    let previous = scene.timing.exposures.remove(&group);
    if let Some(map) = map {
        scene.timing.exposures.insert(group, map);
    }
    Ok(Command::ReexposeRange { scene_id, group, map: previous })
}

// ------------------------------------------------------------ markers

/// Place (or replace) a persisted phase marker. Markers are authoring
/// data: nothing generates one implicitly (spec §43 error handling).
pub fn place_marker(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    marker: PhaseMarker,
) -> Result<Command, CommandError> {
    if marker.id.0 == 0 {
        return Err(CommandError::Validation("place_marker: id 0 is reserved".into()));
    }
    marker
        .validate()
        .map_err(|e| CommandError::Validation(format!("place_marker: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    if let Some(instance) = marker.instance {
        if !scene.mechanic_instances.contains_key(&instance) {
            return Err(CommandError::Validation(format!(
                "place_marker: mechanic instance {instance} missing from scene {scene_id}"
            )));
        }
    }
    let id = marker.id;
    let previous = scene.timing.markers.insert(id, marker);
    Ok(match previous {
        Some(old) => Command::PlaceMarker { scene_id, marker: old },
        None => Command::RemoveMarker { scene_id, id },
    })
}

/// Remove a persisted marker; the inverse restores it verbatim.
pub fn remove_marker(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: MarkerId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.timing.markers.remove(&id).ok_or_else(|| {
        CommandError::Validation(format!("remove_marker: marker {id} not present"))
    })?;
    Ok(Command::PlaceMarker { scene_id, marker: removed })
}

// -------------------------------------------------------- annotations

/// Place (or replace) a review annotation.
pub fn edit_annotation(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    annotation: Annotation,
) -> Result<Command, CommandError> {
    if annotation.id.0 == 0 {
        return Err(CommandError::Validation("edit_annotation: id 0 is reserved".into()));
    }
    annotation
        .validate()
        .map_err(|e| CommandError::Validation(format!("edit_annotation: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    if let anim_project::schema::AnnotationSubject::Node(node) = annotation.subject {
        if !scene.nodes.contains_key(&node) {
            return Err(CommandError::Validation(format!(
                "edit_annotation: subject node {node} missing from scene {scene_id}"
            )));
        }
    }
    let id = annotation.id;
    let previous = scene.annotations.items.insert(id, annotation);
    Ok(match previous {
        Some(old) => Command::EditAnnotation { scene_id, annotation: old },
        None => Command::RemoveAnnotation { scene_id, id },
    })
}

/// Remove an annotation; the inverse restores it verbatim.
pub fn remove_annotation(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: AnnotationId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.annotations.items.remove(&id).ok_or_else(|| {
        CommandError::Validation(format!("remove_annotation: annotation {id} not present"))
    })?;
    Ok(Command::EditAnnotation { scene_id, annotation: removed })
}

// -------------------------------------------------------------- ghosts

/// Persist a captured pose ghost (the capture itself is an editor-side
/// read of an evaluated snapshot — this command only stores it).
pub fn set_ghost(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    ghost: PoseGhostData,
) -> Result<Command, CommandError> {
    if ghost.id.0 == 0 {
        return Err(CommandError::Validation("set_ghost: id 0 is reserved".into()));
    }
    ghost.validate().map_err(|e| CommandError::Validation(format!("set_ghost: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    for sample in &ghost.captured {
        if !scene.nodes.contains_key(&sample.node) {
            return Err(CommandError::Validation(format!(
                "set_ghost: captured node {} missing from scene {scene_id}",
                sample.node
            )));
        }
        sample
            .value
            .validate()
            .map_err(|e| CommandError::Validation(format!("set_ghost: {e}")))?;
    }
    let id = ghost.id;
    let previous = scene.timing.ghosts.insert(id, ghost);
    Ok(match previous {
        Some(old) => Command::SetGhost { scene_id, ghost: old },
        None => Command::RemoveGhost { scene_id, id },
    })
}

/// Remove a pose ghost; the inverse restores it verbatim.
pub fn remove_ghost(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    id: PoseGhostId,
) -> Result<Command, CommandError> {
    let scene = scene_mut(txn, scene_id)?;
    let removed = scene.timing.ghosts.remove(&id).ok_or_else(|| {
        CommandError::Validation(format!("remove_ghost: ghost {id} not present"))
    })?;
    Ok(Command::SetGhost { scene_id, ghost: removed })
}

// ------------------------------------------------------------ clipboard

/// Paste a canonical clipboard payload at an exact offset (spec §43
/// clipboard: one transaction, explicit collision policy, new identities
/// because key identity includes time).
pub fn clipboard_paste(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    payload: ClipboardPayloadV1,
    offset: Rational,
    policy: PastePolicy,
) -> Result<Command, CommandError> {
    payload
        .validate()
        .map_err(|e| CommandError::Validation(format!("clipboard_paste: {e}")))?;
    if payload.version != anim_project::schema::timing::TIMING_CLIPBOARD_VERSION {
        return Err(CommandError::Validation(format!(
            "clipboard_paste: clipboard version mismatch (found {}, supported {})",
            payload.version,
            anim_project::schema::timing::TIMING_CLIPBOARD_VERSION
        )));
    }
    // Every subject node must exist in the scene.
    {
        let scene = scene_mut(txn, scene_id)?;
        for entry in &payload.entries {
            if !scene.nodes.contains_key(&entry.node) {
                return Err(CommandError::Validation(format!(
                    "clipboard_paste: node {} missing from scene {scene_id}",
                    entry.node
                )));
            }
        }
    }
    // First collision among (node, property) at the shifted times.
    let occupied = |document: &ProjectDocument,
                    entries: &[ClipboardKey],
                    shift: Rational|
     -> Option<Rational> {
        let mut by_track: BTreeMap<(NodeId, String), Vec<Rational>> = BTreeMap::new();
        for e in entries {
            by_track
                .entry((e.node, e.property.clone()))
                .or_default()
                .push(e.time.checked_add(shift).ok()?);
        }
        for ((node, property), times) in by_track {
            let track = node_track(document, scene_id, node, &property).ok()?;
            for t in times {
                if track.key_at(&t).is_some() {
                    return Some(t);
                }
            }
        }
        None
    };
    // Resolve the effective shift.
    let mut shift = offset;
    match policy {
        PastePolicy::Shift => {
            let mut attempts = 0usize;
            while let Some(collision) = occupied(txn, &payload.entries, shift) {
                attempts += 1;
                if attempts > payload.entries.len() * 4 + 8 {
                    return Err(CommandError::Validation(format!(
                        "clipboard_paste: no collision-free placement found within {attempts} shifts"
                    )));
                }
                // Advance by the gap to the next existing key after the
                // collision (payload's own minimum span when last).
                let step = next_free_step(txn, scene_id, &payload, collision, shift)?;
                shift = shift.checked_add(step).map_err(|e| {
                    CommandError::Validation(format!(
                        "clipboard_paste: shift overflow: {e}"
                    ))
                })?;
            }
        }
        PastePolicy::Refuse => {
            if let Some(collision) = occupied(txn, &payload.entries, shift) {
                return Err(CommandError::Validation(format!(
                    "clipboard_paste: target time {collision} is occupied and the policy is Refuse"
                )));
            }
        }
        PastePolicy::Overwrite => {}
    }
    // Build the final entries + capture overwritten keys.
    let mut placed: Vec<ClipboardKey> = Vec::with_capacity(payload.entries.len());
    let mut overwritten: Vec<ClipboardKey> = Vec::new();
    for entry in &payload.entries {
        let time = entry.time.checked_add(shift).map_err(|e| {
            CommandError::Validation(format!("clipboard_paste: offset overflow: {e}"))
        })?;
        let mut placed_entry = entry.clone();
        placed_entry.time = time;
        placed.push(placed_entry);
        if matches!(policy, PastePolicy::Overwrite) {
            let track = node_track(txn, scene_id, entry.node, &entry.property)?;
            if let Some(existing) = track.key_at(&time) {
                overwritten.push(ClipboardKey {
                    node: entry.node,
                    property: entry.property.clone(),
                    time,
                    value: existing.value.clone(),
                    easing: existing.easing,
                });
            }
        }
    }
    // Apply: upsert every placed key (Overwrite replaces in place).
    let mut by_track: BTreeMap<(NodeId, String), Vec<ClipboardKey>> = BTreeMap::new();
    for entry in &placed {
        by_track
            .entry((entry.node, entry.property.clone()))
            .or_default()
            .push(entry.clone());
    }
    for ((node, property), group) in by_track {
        let mut track = node_track(txn, scene_id, node, &property)?;
        for k in group {
            track.upsert_key(anim_project::property::PropertyKey {
                time: k.time,
                value: k.value,
                easing: k.easing,
            });
        }
        track
            .validate()
            .map_err(|e| CommandError::Validation(format!("clipboard_paste: {e}")))?;
        set_track(txn, scene_id, node, &property, track)?;
    }
    Ok(Command::RemovePastedKeys { scene_id, placed, overwritten })
}

/// The smallest exact advance that clears `collision` in the affected
/// track: the gap to the next existing key after the collision, or the
/// payload's minimum inter-key span when the collision is the last key.
fn next_free_step(
    txn: &ProjectDocument,
    scene_id: SceneId,
    payload: &ClipboardPayloadV1,
    collision: Rational,
    shift: Rational,
) -> Result<Rational, CommandError> {
    let entry = payload
        .entries
        .iter()
        .find(|e| e.time.checked_add(shift).is_ok_and(|t| t == collision))
        .ok_or_else(|| {
            CommandError::Validation(format!(
                "clipboard_paste: internal — collision {collision} matches no placed entry"
            ))
        })?;
    let track = node_track(txn, scene_id, entry.node, &entry.property)?;
    if let Some(next) = track.keys.iter().find(|k| k.time > collision) {
        return next.time.checked_sub(collision).map_err(|e| {
            CommandError::Validation(format!("clipboard_paste: shift math: {e}"))
        });
    }
    // Past the last key: advance by the payload's own minimum span so a
    // multi-key paste keeps its internal rhythm.
    let mut span: Option<Rational> = None;
    for w in payload.entries.windows(2) {
        if w[0].node == w[1].node && w[0].property == w[1].property {
            if let Ok(d) = w[1].time.checked_sub(w[0].time) {
                if !d.is_zero() && span.is_none_or(|s: Rational| d < s) {
                    span = Some(d);
                }
            }
        }
    }
    span.or_else(|| Rational::new(1, 1).ok()).ok_or_else(|| {
        CommandError::Validation(
            "clipboard_paste: no deterministic shift step available".into(),
        )
    })
}

/// Undo a paste: remove the keys it inserted and re-insert everything it
/// overwrote. Its own inverse re-applies the paste at zero offset with
/// the canonical (already-resolved) payload.
pub fn remove_pasted_keys(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    placed: Vec<ClipboardKey>,
    overwritten: Vec<ClipboardKey>,
) -> Result<Command, CommandError> {
    if placed.is_empty() {
        return Err(CommandError::Validation("remove_pasted_keys: empty payload".into()));
    }
    // Remove placed keys first.
    let keys: Vec<KeyRef> =
        placed.iter().map(|k| KeyRef::new(k.node, k.property.clone(), k.time)).collect();
    delete_selection(txn, scene_id, keys)?;
    // Then restore the overwritten originals (their times are free again).
    if !overwritten.is_empty() {
        restore_keys(txn, scene_id, overwritten.clone())?;
    }
    let payload = ClipboardPayloadV1::new(placed);
    Ok(Command::ClipboardPaste {
        scene_id,
        payload,
        offset: Rational::zero(),
        policy: PastePolicy::Overwrite,
    })
}

// --------------------------------------------------------- preferences

/// Replace the scene's persisted timing preferences.
pub fn set_timing_preferences(
    txn: &mut ProjectDocument,
    scene_id: SceneId,
    preferences: TimingPreferences,
) -> Result<Command, CommandError> {
    preferences
        .validate()
        .map_err(|e| CommandError::Validation(format!("set_timing_preferences: {e}")))?;
    let scene = scene_mut(txn, scene_id)?;
    let previous = std::mem::replace(&mut scene.timing.preferences, preferences);
    Ok(Command::SetTimingPreferences { scene_id, preferences: previous })
}
