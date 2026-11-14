//! The mechanic inspector (spec §42, WP21-facing UI).
//!
//! The inspector shows one applied instance: its template, its parameters,
//! its phase plan, the diagnostics of the last bake and the review status
//! (`under_authored` when the animator has not touched a single key).

use anim_actions::library::MechanicLibrary;
use anim_actions::types::{
    ActionPhase, ActionPhaseLeg, MechanicDiagnostic, MechanicInstance, ReviewStatus,
};
use anim_core::MechanicTemplateId;

/// One parameter row of the inspector.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterRow {
    /// The parameter name.
    pub name: String,
    /// The authored value (the default when nothing is authored).
    pub value: String,
    /// Whether the value is the template default.
    pub is_default: bool,
}

/// The mechanic inspector.
#[derive(Debug, Clone, PartialEq)]
pub struct MechanicInspector {
    instance: MechanicInstance,
    template: Option<MechanicTemplateId>,
    kind: Option<String>,
    phases: Vec<ActionPhase>,
    diagnostics: Vec<MechanicDiagnostic>,
    review: ReviewStatus,
    key_count: usize,
}

impl MechanicInspector {
    /// Inspect an instance against a library.
    pub fn inspect(
        instance: &MechanicInstance,
        library: &MechanicLibrary,
        phases: Vec<ActionPhase>,
        diagnostics: Vec<MechanicDiagnostic>,
        review: ReviewStatus,
        key_count: usize,
    ) -> Self {
        let template = library.current(instance.template);
        Self {
            instance: instance.clone(),
            template: template.map(|t| t.id),
            kind: template.map(|t| t.kind.name().to_string()),
            phases,
            diagnostics,
            review,
            key_count,
        }
    }

    /// The inspected instance.
    pub fn instance(&self) -> &MechanicInstance {
        &self.instance
    }

    /// The pinned template.
    pub fn template(&self) -> Option<MechanicTemplateId> {
        self.template
    }

    /// The mechanic kind (the catalogue name).
    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
    }

    /// The phase plan.
    pub fn phases(&self) -> &[ActionPhase] {
        &self.phases
    }

    /// The diagnostics of the last bake.
    pub fn diagnostics(&self) -> &[MechanicDiagnostic] {
        &self.diagnostics
    }

    /// The review status.
    pub fn review(&self) -> ReviewStatus {
        self.review
    }

    /// The number of generated keys.
    pub fn key_count(&self) -> usize {
        self.key_count
    }

    /// Whether the action has been reviewed by an animator.
    pub fn is_authored(&self) -> bool {
        self.review == ReviewStatus::Authored
    }

    /// The parameter rows.
    pub fn parameter_rows(&self, library: &MechanicLibrary) -> Vec<ParameterRow> {
        let mut rows = Vec::new();
        if let Some(template) = library.current(self.instance.template) {
            for spec in &template.params {
                let authored = self.instance.param(spec.id);
                let value = match authored {
                    Some(value) => format!("{value:?}"),
                    None => format!("{:?}", spec.default),
                };
                rows.push(ParameterRow {
                    name: spec.name.clone(),
                    value,
                    is_default: authored.is_none(),
                });
            }
        }
        rows
    }

    /// The one-line summary of the instance.
    pub fn summary(&self) -> String {
        format!(
            "{} @ frame {} — {} keys, {} — {}",
            self.kind.as_deref().unwrap_or("unknown"),
            self.instance.anchor.frame(),
            self.key_count,
            if self.is_authored() { "authored" } else { "under_authored" },
            self.phases
                .iter()
                .map(|p| format!("{:?}", p.leg))
                .collect::<Vec<_>>()
                .join(" → ")
        )
    }

    /// The legs of the instance, in order.
    pub fn legs(&self) -> Vec<ActionPhaseLeg> {
        self.phases.iter().map(|p| p.leg).collect()
    }
}
