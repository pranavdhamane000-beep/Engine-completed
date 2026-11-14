//! anim_actions — the character action mechanics library (spec §42, WP20).
//!
//! A mechanic is an AUTHORING ACCELERATOR: it applies layered animation
//! clips, phase timing, root motion, IK/contact overrides and bounded
//! corrections to create ordinary editable keyframe data. It never renders
//! or simulates a hidden animation track, and it never claims unique
//! artistic performance.
//!
//! The crate is a pure data + algorithm crate: it depends on `anim_core`,
//! `anim_assets` and `anim_project` only, and never on the renderer, the
//! editor or the audio system. `anim_sim` consumes it to resolve action
//! phases; `anim_commands` consumes it to apply and reapply mechanics.
//!
//! The application pipeline (spec §42):
//! validate requirements → calculate rational phase durations → sample the
//! required layers → resample to the project grid → generate root motion
//! and IK/contact proposals → apply bounded corrections → produce editable
//! channel writes → record provenance → merge through one command
//! transaction → emit an action phase marker plan.
//!
//! The runtime NEVER re-bakes: [`resolve_action_phase`] only resolves
//! which phase of an already baked action is active.

#![deny(clippy::all)]
#![allow(clippy::multiple_crate_versions)]
#![allow(clippy::indexing_slicing)]

pub mod baker;
pub mod contacts;
pub mod corrections;
pub mod error;
pub mod layers;
pub mod library;
pub mod mechanics;
pub mod merge;
pub mod overrides;
pub mod params;
pub mod phases;
pub mod registry;
pub mod resample;
pub mod root_motion;
pub mod template;
pub mod types;

pub use baker::{apply_bake, bake_digest, bake_mechanic};
pub use error::{ActionError, ActionResult};
pub use library::{MechanicLibrary, TemplateBuilder};
pub use merge::{reapply_instance, review_status};
pub use registry::MechanicRegistry;
pub use template::{MechanicTemplate, TEMPLATE_SCHEMA_VERSION};
pub use types::{
    ActionPhase, ActionPhaseEvent, ActionPhaseLeg, ActionTick, BakeContext, BakeRecord,
    ChannelWrite, CorrectionKind, CorrectionMask, MechanicInstance, MechanicKind,
    MergeResult, ParamSpec, ParamValue, ParamsMap, ReviewStatus,
};

use crate::phases::phase_at;

/// Resolve the action phases active at a tick.
///
/// The resolution NEVER re-bakes and never reads template files: it uses
/// the phase allocation of the pinned template and the instance's anchor.
/// Disabled instances publish nothing.
pub fn resolve_action_phase(
    tick: ActionTick,
    instances: &[MechanicInstance],
    library: &MechanicLibrary,
) -> Vec<ActionPhaseEvent> {
    let mut events = Vec::new();
    for instance in instances {
        if !instance.enabled {
            continue;
        }
        let template = match library.revision(instance.template, instance.template_revision)
        {
            Some(template) => template,
            None => match library.current(instance.template) {
                Some(template) => template,
                None => continue,
            },
        };
        // The duration is the authored value, or the template's default.
        let total_frames = template
            .param_by_name(baker::DURATION_PARAM)
            .and_then(|spec| {
                instance
                    .param(spec.id)
                    .and_then(ParamValue::as_i64)
                    .or_else(|| spec.default.as_i64())
            })
            .unwrap_or(0);
        let allocated = match phases::allocate(&template.phases, total_frames) {
            Ok(allocated) => allocated,
            Err(_) => continue,
        };
        let relative = tick.frame() - instance.anchor.frame();
        let phase = match phase_at(&allocated, relative) {
            Some(phase) => phase,
            None => continue,
        };
        events.push(ActionPhaseEvent {
            instance: instance.id,
            leg: phase.leg,
            start: shift(instance.anchor.frame(), phase.start.frame()),
            end: shift(instance.anchor.frame(), phase.end.frame()),
            tick,
        });
    }
    events.sort_by(|a, b| {
        a.instance.0.cmp(&b.instance.0).then(a.start.cmp(&b.start)).then(a.leg.cmp(&b.leg))
    });
    events
}

/// Shift a frame by the anchor offset.
fn shift(anchor: i64, frame: i64) -> anim_core::FramePos {
    anim_core::FramePos::new(anchor + frame, anim_core::Rational::zero())
        .unwrap_or_else(|_| anim_core::FramePos::zero())
}
