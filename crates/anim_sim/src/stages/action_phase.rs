//! The action phase resolution stage (spec §42, WP20).
//!
//! The stage is LIGHTWEIGHT by contract: it never re-bakes and never
//! allocates from template files. It resolves which leg of an already baked
//! action is active at a tick and publishes canonical action markers.
//!
//! The markers travel as a SIDE CHANNEL: the simulation frame hash stays
//! exactly as it was (the G4 goldens stay valid), and the markers are
//! published next to the frame.

use anim_actions::{ActionPhaseEvent, ActionTick, MechanicLibrary};
use anim_project::schema::actions::MechanicInstance;

/// The action phase resolution stage.
#[derive(Debug, Clone)]
pub struct ActionPhaseStage {
    instances: Vec<MechanicInstance>,
    library: MechanicLibrary,
}

impl ActionPhaseStage {
    /// A stage over a set of instances.
    pub fn new(instances: Vec<MechanicInstance>, library: MechanicLibrary) -> Self {
        Self { instances, library }
    }

    /// A stage over the built-in catalogue.
    pub fn with_builtin_library(instances: Vec<MechanicInstance>) -> Self {
        Self::new(instances, MechanicLibrary::builtin())
    }

    /// Replace the instances (the document changed).
    pub fn set_instances(&mut self, instances: Vec<MechanicInstance>) {
        self.instances = instances;
    }

    /// The instances the stage resolves.
    pub fn instances(&self) -> &[MechanicInstance] {
        &self.instances
    }

    /// The library the stage resolves against.
    pub fn library(&self) -> &MechanicLibrary {
        &self.library
    }

    /// The action markers active at a tick.
    pub fn step(&self, tick: ActionTick) -> Vec<ActionPhaseEvent> {
        anim_actions::resolve_action_phase(tick, &self.instances, &self.library)
    }

    /// The action markers active at a frame.
    pub fn step_at_frame(&self, frame: i64) -> Vec<ActionPhaseEvent> {
        self.step(ActionTick(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_actions::MechanicLibrary;
    use anim_core::{MechanicInstanceId, Rational};

    fn instance(template_id: u128) -> MechanicInstance {
        MechanicInstance {
            id: MechanicInstanceId::from_u128(0x20),
            character: anim_core::NodeId::from_u128(0x21),
            template: anim_core::MechanicTemplateId::from_u128(template_id),
            template_revision: 1,
            params: Vec::new(),
            anchor: anim_core::FramePos::new(0, Rational::zero()).expect("valid anchor"),
            bake_digest: None,
            enabled: true,
            corrections: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn the_stage_publishes_markers_without_baking() {
        let library = MechanicLibrary::builtin();
        let template = library.by_kind(anim_actions::MechanicKind::Walk)[0].clone();
        let stage = ActionPhaseStage::new(vec![instance(template.id.0.as_u128())], library);
        let events = stage.step_at_frame(2);
        assert!(!events.is_empty());
        assert_eq!(events[0].instance, MechanicInstanceId::from_u128(0x20));
    }

    #[test]
    fn a_disabled_instance_publishes_nothing() {
        let library = MechanicLibrary::builtin();
        let template = library.by_kind(anim_actions::MechanicKind::Walk)[0].clone();
        let mut inst = instance(template.id.0.as_u128());
        inst.enabled = false;
        let stage = ActionPhaseStage::new(vec![inst], library);
        assert!(stage.step_at_frame(2).is_empty());
    }
}
