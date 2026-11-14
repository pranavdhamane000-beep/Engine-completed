//! Timing clipboard: canonical copy payloads and paste transactions
//! (spec §43 clipboard rules).
//!
//! Copy produces a CANONICAL payload plus its domain-separated digest, so
//! the same selection always yields the same bytes and the same hash —
//! regardless of selection order or cache state. Paste is one command
//! (= one transaction) that assigns new identities (key identity includes
//! time) and applies an EXPLICIT collision policy. External clipboard text
//! is parsed by versioned schema with unknown fields rejected; a version
//! mismatch is refused unless the caller issues an explicit re-import.
//!
//! Face rows are deliberately NOT copyable through this route: the face
//! timeline has its own WP19 command set (`AddFaceKey`/`RestoreFaceKeys`)
//! with different identity rules, and silently re-targeting a face key
//! into a node property track would corrupt both.

use super::error::{TimingError, TimingResult};
use super::model::{ChannelOwner, ChannelRole, DopeSheetModel};
use super::selection::KeySelection;
use anim_commands::commands::timing::PastePolicy;
use anim_commands::Command;
use anim_core::{NodeId, Rational, SceneId};
use anim_project::schema::{ClipboardKey, ClipboardPayloadV1};
use serde_json::Value;

/// A completed copy: the canonical payload, its digest and the handles it
/// came from (kept so a later paste can re-target the selection).
#[derive(Debug, Clone, PartialEq)]
pub struct CopiedSelection {
    pub payload: ClipboardPayloadV1,
    pub digest: [u8; 32],
    pub handles: Vec<super::model::KeyHandle>,
}

/// Copy the selection out of `document` (property/action/camera rows).
///
/// Stale handles abort the whole copy with a typed error — a partial
/// payload would silently lose animator work (§43: commands do not
/// partially apply).
pub fn copy(
    document: &anim_project::ProjectDocument,
    model: &DopeSheetModel,
    scene: SceneId,
    selection: &KeySelection,
) -> TimingResult<CopiedSelection> {
    if selection.is_empty() {
        return Err(TimingError::Validation("copy: empty selection".into()));
    }
    let resolved = selection.resolve(model);
    if !resolved.stale.is_empty() {
        return Err(TimingError::Validation(format!(
            "copy: {} stale selection entries ({}); refresh the view first",
            resolved.stale.len(),
            resolved.stale.iter().map(|h| format!("{h:?}")).collect::<Vec<_>>().join(", ")
        )));
    }
    let mut entries = Vec::with_capacity(resolved.live.len());
    for handle in &resolved.live {
        let row = model.rows.iter().find(|r| r.id == handle.row).ok_or_else(|| {
            TimingError::UnknownChannel(format!("row {} vanished", handle.row.0))
        })?;
        if row.channel.role == ChannelRole::Face {
            return Err(TimingError::Validation(format!(
                "copy: face channel '{}' is edited through the WP19 face commands, not the timing clipboard",
                row.name
            )));
        }
        let node = match row.channel.owner {
            ChannelOwner::Node(node) => node,
            ChannelOwner::Face(owner) => {
                return Err(TimingError::Validation(format!(
                    "copy: row '{}' is owned by face scene {owner}, no node target",
                    row.name
                )));
            }
        };
        let slot = row.keys.iter().find(|k| k.key == handle.key).ok_or_else(|| {
            TimingError::UnknownChannel(format!("key {} vanished", handle.key.0))
        })?;
        let track = document
            .scenes
            .get(&scene)
            .and_then(|s| s.nodes.get(&node))
            .and_then(|n| n.properties.get(&row.name))
            .ok_or_else(|| {
                TimingError::UnknownChannel(format!(
                    "copy: ({node}, {}) is not a property track of scene {scene}",
                    row.name
                ))
            })?;
        let key = track.key_at(&slot.time).ok_or_else(|| {
            TimingError::Validation(format!(
                "copy: model key at exact time {} is absent from the document",
                slot.time
            ))
        })?;
        entries.push(ClipboardKey {
            node,
            property: row.name.clone(),
            time: slot.time,
            value: key.value.clone(),
            easing: key.easing,
        });
    }
    let payload = ClipboardPayloadV1::new(entries);
    let digest =
        payload.digest().map_err(|e| TimingError::Validation(format!("copy: {e}")))?;
    Ok(CopiedSelection { payload, digest, handles: resolved.live })
}

/// The paste command for a copied payload: one transaction, explicit
/// collision policy, exact offset on the rational timeline.
pub fn paste_command(
    copied: &CopiedSelection,
    scene: SceneId,
    offset: Rational,
    policy: PastePolicy,
) -> Command {
    Command::ClipboardPaste {
        scene_id: scene,
        payload: copied.payload.clone(),
        offset,
        policy,
    }
}

/// Accepted top-level fields of the clipboard schema (v1).
const CLIPBOARD_FIELDS: [&str; 2] = ["version", "entries"];
/// Accepted fields of one clipboard entry (v1).
const CLIPBOARD_ENTRY_FIELDS: [&str; 5] = ["node", "property", "time", "value", "easing"];

/// Parse external clipboard JSON strictly: the version must match, and any
/// unknown field at any level rejects the whole payload (spec §43 error
/// handling — silent field dropping would paste a DIFFERENT animation
/// than the one copied).
pub fn parse_external(json: &Value) -> TimingResult<ClipboardPayloadV1> {
    let root = json.as_object().ok_or_else(|| {
        TimingError::Validation("clipboard: payload is not an object".into())
    })?;
    for key in root.keys() {
        if !CLIPBOARD_FIELDS.contains(&key.as_str()) {
            return Err(TimingError::Validation(format!(
                "clipboard: unknown field '{key}' (v1 accepts {CLIPBOARD_FIELDS:?})"
            )));
        }
    }
    let version = root.get("version").and_then(Value::as_u64).ok_or_else(|| {
        TimingError::Validation("clipboard: missing/invalid 'version'".into())
    })? as u32;
    if version != anim_project::schema::TIMING_CLIPBOARD_VERSION {
        return Err(TimingError::ClipboardVersion {
            found: version,
            supported: anim_project::schema::TIMING_CLIPBOARD_VERSION,
        });
    }
    let entries = root.get("entries").and_then(Value::as_array).ok_or_else(|| {
        TimingError::Validation("clipboard: missing 'entries' array".into())
    })?;
    for (index, entry) in entries.iter().enumerate() {
        let obj = entry.as_object().ok_or_else(|| {
            TimingError::Validation(format!("clipboard: entry {index} is not an object"))
        })?;
        for key in obj.keys() {
            if !CLIPBOARD_ENTRY_FIELDS.contains(&key.as_str()) {
                return Err(TimingError::Validation(format!(
                    "clipboard: entry {index} has unknown field '{key}' \
                     (v1 accepts {CLIPBOARD_ENTRY_FIELDS:?})"
                )));
            }
        }
    }
    let mut payload: ClipboardPayloadV1 = serde_json::from_value(json.clone())
        .map_err(|e| TimingError::Validation(format!("clipboard: schema rejected: {e}")))?;
    // Canonicalize BEFORE validating: `digest()` sorts internally, so
    // rejecting a legitimate payload for its arrival order would make
    // intake disagree with hashing (WP21 repair). Field/version gates
    // above remain strict — this only forgives ORDER, nothing else.
    payload.canonicalize();
    payload.validate().map_err(|e| TimingError::Validation(format!("clipboard: {e}")))?;
    Ok(payload)
}

/// Serialize a payload for the external clipboard (round-trips through
/// [`parse_external`]).
pub fn to_json(payload: &ClipboardPayloadV1) -> TimingResult<Value> {
    serde_json::to_value(payload)
        .map_err(|e| TimingError::Validation(format!("clipboard: serialize: {e}")))
}

/// Node ids referenced by a payload (used to pre-check paste targets in
/// the UI before issuing the command).
pub fn referenced_nodes(payload: &ClipboardPayloadV1) -> Vec<NodeId> {
    let mut nodes: Vec<NodeId> = payload.entries.iter().map(|e| e.node).collect();
    nodes.sort_unstable();
    nodes.dedup();
    nodes
}
