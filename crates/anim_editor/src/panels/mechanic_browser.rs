//! The mechanic browser (spec §42, WP21-facing UI).
//!
//! The browser lists the catalogue: every mechanic kind, its duration, its
//! legs and its content hash. It is pure data — the editor draws it.

use anim_actions::library::MechanicLibrary;
use anim_actions::types::{ActionPhaseLeg, MechanicGroup, MechanicKind};
use anim_core::MechanicTemplateId;

/// One catalogue entry.
#[derive(Debug, Clone, PartialEq)]
pub struct MechanicBrowserEntry {
    /// The template id.
    pub id: MechanicTemplateId,
    /// The mechanic kind.
    pub kind: MechanicKind,
    /// The group (the mechanics module) the kind belongs to.
    pub group: MechanicGroup,
    /// The default duration in frames.
    pub duration_frames: i64,
    /// The legs of the mechanic, in order.
    pub phases: Vec<ActionPhaseLeg>,
    /// The content hash (hex) — the pin of this revision.
    pub content_hash: String,
}

/// The mechanic browser.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MechanicBrowser {
    entries: Vec<MechanicBrowserEntry>,
    filter: Option<MechanicGroup>,
}

impl MechanicBrowser {
    /// A browser over a library.
    pub fn new(library: &MechanicLibrary) -> Self {
        let mut entries = Vec::new();
        for kind in library.kinds() {
            for template in library.by_kind(kind) {
                let duration = template
                    .param_by_name(anim_actions::baker::DURATION_PARAM)
                    .and_then(|spec| spec.default.as_i64())
                    .unwrap_or(0);
                entries.push(MechanicBrowserEntry {
                    id: template.id,
                    kind: template.kind,
                    group: template.kind.group(),
                    duration_frames: duration,
                    phases: template.phases.iter().map(|p| p.leg).collect(),
                    content_hash: template.content_hash.to_hex(),
                });
            }
        }
        entries.sort_by_key(|e| (e.group as u8, e.kind as u8, e.id));
        Self { entries, filter: None }
    }

    /// The visible entries.
    pub fn entries(&self) -> &[MechanicBrowserEntry] {
        &self.entries
    }

    /// The entries of one group.
    pub fn visible(&self) -> Vec<&MechanicBrowserEntry> {
        match self.filter {
            Some(group) => self.entries.iter().filter(|e| e.group == group).collect(),
            None => self.entries.iter().collect(),
        }
    }

    /// Filter by group (None = everything).
    pub fn filter_by_group(&mut self, group: Option<MechanicGroup>) {
        self.filter = group;
    }

    /// The active filter.
    pub fn filter(&self) -> Option<MechanicGroup> {
        self.filter
    }

    /// The groups the catalogue offers.
    pub fn groups(&self) -> Vec<MechanicGroup> {
        let mut groups: Vec<MechanicGroup> = self.entries.iter().map(|e| e.group).collect();
        groups.sort_by_key(|g| *g as u8);
        groups.dedup();
        groups
    }

    /// One entry.
    pub fn find(&self, id: MechanicTemplateId) -> Option<&MechanicBrowserEntry> {
        self.entries.iter().find(|e| e.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_lists_every_kind() {
        let browser = MechanicBrowser::new(&MechanicLibrary::builtin());
        assert_eq!(browser.entries().len(), MechanicKind::ALL.len());
        assert_eq!(browser.groups().len(), 6);
    }

    #[test]
    fn the_filter_narrows_the_list() {
        let mut browser = MechanicBrowser::new(&MechanicLibrary::builtin());
        browser.filter_by_group(Some(MechanicGroup::Combat));
        let visible = browser.visible();
        assert!(!visible.is_empty());
        assert!(visible.iter().all(|e| e.group == MechanicGroup::Combat));
    }
}
