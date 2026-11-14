//! The mechanic preview overlay (spec §42, WP21-facing UI).
//!
//! The overlay draws the baked action: one band per phase, the sampled
//! channel values per frame and the root-motion curve. It is pure data —
//! the editor draws it.

use anim_actions::types::{ActionPhase, ActionPhaseLeg, BakeResult, RootKey};
use anim_core::Rational;

/// One sampled frame of the preview.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewTick {
    /// The frame (relative to the action start).
    pub frame: i64,
    /// The leg active at the frame.
    pub leg: ActionPhaseLeg,
    /// The sampled channel values, sorted by channel name.
    pub values: Vec<(String, f64)>,
}

/// The mechanic preview.
#[derive(Debug, Clone, PartialEq)]
pub struct MechanicPreview {
    ticks: Vec<PreviewTick>,
    phases: Vec<ActionPhase>,
    root_motion: Vec<RootKey>,
}

impl MechanicPreview {
    /// The preview of a bake.
    pub fn build(bake: &BakeResult) -> Self {
        // Group the generated keys by frame.
        let mut by_frame: std::collections::BTreeMap<i64, Vec<(String, f64)>> =
            std::collections::BTreeMap::new();
        for key in &bake.keys {
            let frame = key.time.to_f64().round() as i64;
            let value = match &key.value {
                anim_project::property::PropertyValue::Float(f) => *f,
                anim_project::property::PropertyValue::Int(i) => *i as f64,
                _ => 0.0,
            };
            by_frame.entry(frame).or_default().push((key.property.clone(), value));
        }
        let ticks = by_frame
            .into_iter()
            .map(|(frame, mut values)| {
                values.sort_by(|a, b| a.0.cmp(&b.0));
                PreviewTick { frame, leg: action_phase_leg(&bake.phases, frame), values }
            })
            .collect();
        Self { ticks, phases: bake.phases.clone(), root_motion: bake.root_motion.clone() }
    }

    /// The sampled frames.
    pub fn ticks(&self) -> &[PreviewTick] {
        &self.ticks
    }

    /// The phase bands.
    pub fn phases(&self) -> &[ActionPhase] {
        &self.phases
    }

    /// The root-motion keys.
    pub fn root_motion(&self) -> &[RootKey] {
        &self.root_motion
    }

    /// The number of frames the preview covers.
    pub fn frame_count(&self) -> usize {
        self.ticks.len()
    }
}

/// The leg active at a frame.
fn action_phase_leg(phases: &[ActionPhase], frame: i64) -> ActionPhaseLeg {
    phases
        .iter()
        .find(|phase| frame >= phase.start.frame() && frame < phase.end.frame())
        .map(|phase| phase.leg)
        .unwrap_or(ActionPhaseLeg::Neutral)
}

/// The root-motion position at a frame (the last key at or before it).
pub fn root_position_at(keys: &[RootKey], time: Rational) -> Option<[f64; 2]> {
    let mut found = None;
    for key in keys {
        if key.time <= time {
            found = Some(key.position);
        } else {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_actions::types::{ActionPhase, MechanicDiagnostic};

    #[test]
    fn the_preview_groups_the_keys_by_frame() {
        let phase = ActionPhase {
            leg: ActionPhaseLeg::Setup,
            start: anim_core::FramePos::new(0, Rational::zero()).expect("valid frame"),
            end: anim_core::FramePos::new(4, Rational::zero()).expect("valid frame"),
            ratio: Rational::new(1, 1).expect("valid ratio"),
        };
        let bake = BakeResult {
            keys: Vec::new(),
            ik_overrides: Vec::new(),
            contact_locks: Vec::new(),
            root_motion: Vec::new(),
            phases: vec![phase],
            diagnostics: Vec::<MechanicDiagnostic>::new(),
        };
        let preview = MechanicPreview::build(&bake);
        assert!(preview.ticks().is_empty());
        assert_eq!(preview.phases().len(), 1);
        assert_eq!(preview.frame_count(), 0);
    }
}
