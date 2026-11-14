//! Selection model for the timing views (spec §43 implementation step 1:
//! "Define canonical channel/row/selection models").
//!
//! A selection is a SET of key handles held by the editor (session state,
//! never project data). It is canonicalized on construction, so a paste
//! transaction built from it is order-independent, and it is re-resolved
//! against the current model after every revision change — stale entries
//! are reported, never silently kept (§43 error handling).

use super::model::{resolve_selection, DopeSheetModel, KeyHandle, SelectionResolution};
use anim_project::StableId;
use std::collections::BTreeSet;

/// An ordered, de-duplicated set of selected keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeySelection {
    handles: BTreeSet<KeyHandle>,
}

impl KeySelection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_handles(handles: impl IntoIterator<Item = KeyHandle>) -> Self {
        Self { handles: handles.into_iter().collect() }
    }

    pub fn len(&self) -> usize {
        self.handles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }

    /// Canonical handle order (row-major, then key id).
    pub fn handles(&self) -> Vec<KeyHandle> {
        self.handles.iter().copied().collect()
    }

    pub fn contains(&self, handle: &KeyHandle) -> bool {
        self.handles.contains(handle)
    }

    /// Add one key; true when the set changed.
    pub fn insert(&mut self, handle: KeyHandle) -> bool {
        self.handles.insert(handle)
    }

    pub fn remove(&mut self, handle: &KeyHandle) -> bool {
        self.handles.remove(handle)
    }

    /// Add/remove toggle (shift-click semantics).
    pub fn toggle(&mut self, handle: KeyHandle) -> bool {
        if self.handles.remove(&handle) {
            false
        } else {
            self.handles.insert(handle);
            true
        }
    }

    /// Marquee semantics: replace the whole set.
    pub fn replace(&mut self, handles: impl IntoIterator<Item = KeyHandle>) {
        self.handles = handles.into_iter().collect();
    }

    pub fn clear(&mut self) {
        self.handles.clear();
    }

    /// Distinct rows covered by the selection, in canonical row order of
    /// `model` (not handle order) so callers list them as the UI shows
    /// them.
    pub fn rows_in_model(&self, model: &DopeSheetModel) -> Vec<super::model::KeyRowId> {
        let mut rows: Vec<super::model::KeyRowId> = Vec::new();
        for row in &model.rows {
            if self.handles.iter().any(|h| h.row == row.id) {
                rows.push(row.id);
            }
        }
        rows
    }

    /// Re-resolve against the current model (post-revision check).
    pub fn resolve(&self, model: &DopeSheetModel) -> SelectionResolution {
        resolve_selection(model, &self.handles.iter().copied().collect::<Vec<_>>())
    }

    /// Drop stale entries, keeping the live ones (returns what was dropped
    /// so the caller can report it — commands never partially apply, so a
    /// stale entry is a REASON to stop, not to trim silently).
    pub fn prune(&mut self, model: &DopeSheetModel) -> Vec<KeyHandle> {
        let resolved = self.resolve(model);
        self.handles = resolved.live.iter().copied().collect();
        resolved.stale
    }

    /// The key ids only (channel-agnostic), canonically sorted.
    pub fn key_ids(&self) -> Vec<StableId> {
        let mut ids: Vec<StableId> = self.handles.iter().map(|h| h.key).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}
