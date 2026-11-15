//! Authored action mechanics data (spec §42, WP20).
//!
//! A mechanic INSTANCE is project data: it pins a template revision, the
//! parameter values, the anchor frame and the digest of the keys the bake
//! currently produces. The template itself is immutable library data and
//! lives in `anim_actions` — the crate cycle rules forbid `anim_project`
//! from depending on it.
//!
//! The bake PROVENANCE (the generated keys themselves) is stored per
//! instance so that a reapply can compare base / new / current without
//! re-baking the base (spec §42: "Reapplying a template after
//! parameter/template changes compares: base bake output, new bake output,
//! current document output").

use crate::property::{Easing, PropertyValue};
use anim_assets::ContentHash;
use anim_core::{
    FramePos, MechanicInstanceId, MechanicParamId, MechanicTemplateId, NodeId, Rational,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The canonical time unit of an action: a frame index on the project grid.
///
/// The action clock is the PROJECT grid (one tick = one frame). Simulation
/// ticks (`anim_sim::clock::SimTick`) are converted to frames by the
/// action-phase stage.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ActionTick(pub i64);

impl ActionTick {
    /// The tick before the first.
    pub const ZERO: ActionTick = ActionTick(0);

    /// The frame index.
    pub fn frame(&self) -> i64 {
        self.0
    }
}

/// A parameter value authored on a mechanic instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ParamValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Text(String),
}

impl ParamValue {
    /// The numeric value, when the parameter is numeric.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ParamValue::Float(f) => Some(*f),
            ParamValue::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// The integer value, when the parameter is an integer.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            ParamValue::Int(i) => Some(*i),
            ParamValue::Float(f) if f.fract() == 0.0 => Some(*f as i64),
            _ => None,
        }
    }

    /// The boolean value, when the parameter is a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            ParamValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The value must be finite (JSON cannot carry NaN/inf).
    pub fn validate(&self) -> Result<(), String> {
        match self {
            ParamValue::Float(f) if !f.is_finite() => {
                Err("parameter float is not finite".into())
            }
            _ => Ok(()),
        }
    }
}

/// The kinds of bounded correction a mechanic may apply.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum CorrectionKind {
    /// Pin a foot to the ground.
    FootPlant,
    /// Raise or lower the pelvis.
    PelvisHeight,
    /// Lean into the acceleration.
    AccelerationLean,
    /// Extend the reach of the weapon arm.
    WeaponReach,
    /// Correct the balance of the whole body.
    Balance,
}

/// How a merge conflict is resolved.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ConflictResolution {
    /// Keep the animator's value (the generated value is discarded).
    KeepCurrent,
    /// Take the generated value (the animator's value is overwritten).
    TakeGenerated,
}

/// One document key value (the payload of a key restore).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MechanicKeyValue {
    /// The node.
    pub node: NodeId,
    /// The property.
    pub property: String,
    /// The time.
    pub time: Rational,
    /// The value (None = the key was absent).
    pub value: Option<PropertyValue>,
}

/// The ordered legs of a mechanic.
///
/// The canonical order is the order in which the leftover ticks of a phase
/// allocation are distributed (spec §42: "distribute remaining ticks in
/// canonical leg order").
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ActionPhaseLeg {
    /// Stance before the action starts.
    Setup,
    /// The wind-up that reads as preparation.
    Anticipation,
    /// The loaded pose before the action.
    Windup,
    /// The active part of the action.
    Strike,
    /// The overshoot after the action.
    FollowThrough,
    /// The contact with the ground or the target.
    Contact,
    /// The settling after the contact.
    Settle,
    /// The return to neutral.
    Recovery,
    /// A phase with no authored content.
    Neutral,
}

impl ActionPhaseLeg {
    /// The canonical allocation order.
    pub const CANONICAL_ORDER: [ActionPhaseLeg; 9] = [
        ActionPhaseLeg::Setup,
        ActionPhaseLeg::Anticipation,
        ActionPhaseLeg::Windup,
        ActionPhaseLeg::Strike,
        ActionPhaseLeg::FollowThrough,
        ActionPhaseLeg::Contact,
        ActionPhaseLeg::Settle,
        ActionPhaseLeg::Recovery,
        ActionPhaseLeg::Neutral,
    ];

    /// The canonical index of the leg (used for the canonical leg order).
    pub fn canonical_index(&self) -> usize {
        Self::CANONICAL_ORDER.iter().position(|l| l == self).unwrap_or(usize::MAX)
    }
}

/// One baked key: ORDINARY scene keyframe data.
///
/// A mechanic never owns a hidden animation track — it writes ordinary
/// property keys on ordinary nodes, so the animator can edit them freely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelWrite {
    /// The node the key is written on.
    pub node: NodeId,
    /// The canonical property name (e.g. `action.spine.rotation`).
    pub property: String,
    /// The exact rational time of the key.
    pub time: Rational,
    /// The value.
    pub value: PropertyValue,
    /// The outgoing easing.
    pub easing: Easing,
    /// The instance that produced the key (provenance).
    pub instance: MechanicInstanceId,
}

/// One root-motion key emitted by the baker.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RootKey {
    /// The exact rational time of the key.
    pub time: Rational,
    /// The root displacement at that time.
    pub position: [f64; 2],
    /// The root velocity at that time.
    pub velocity: [f64; 2],
}

/// Algorithm versions are recorded since WP21-era data predates the
/// fields; pre-existing documents deserialize to 1 (the only versions
/// that ever existed), which is exactly what produced them.
fn default_algorithm_version() -> u32 {
    1
}

/// The provenance of one bake.
///
/// The record holds the GENERATED keys so a later reapply can compare the
/// base bake against the current document without re-baking it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BakeRecord {
    /// The instance the bake belongs to.
    pub instance: MechanicInstanceId,
    /// The template that was baked.
    pub template: MechanicTemplateId,
    /// The template revision that was baked.
    pub template_revision: u32,
    /// The digest of the whole bake output.
    pub digest: ContentHash,
    /// The generated keys (the base bake output).
    pub keys: Vec<ChannelWrite>,
    /// The generated root-motion keys.
    pub root_motion: Vec<RootKey>,
    /// `POSE_MIXER_VERSION` in force when the bake was produced (ADR-0022
    /// T2.a): an algorithm bump must invalidate stored bakes, which is
    /// impossible while the versions live only in code.
    #[serde(default = "default_algorithm_version")]
    pub mixer_version: u32,
    /// `ROOT_MOTION_ALGORITHM_VERSION` in force when the bake was produced.
    #[serde(default = "default_algorithm_version")]
    pub root_motion_version: u32,
}

impl BakeRecord {
    /// The number of generated keys.
    pub fn key_count(&self) -> usize {
        self.keys.len()
    }
}

/// An applied mechanic instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MechanicInstance {
    /// The instance id.
    pub id: MechanicInstanceId,
    /// The character node the action drives.
    pub character: NodeId,
    /// The pinned template.
    pub template: MechanicTemplateId,
    /// The pinned template REVISION (the base bake is reproducible from it).
    pub template_revision: u32,
    /// The authored parameter values.
    pub params: Vec<(MechanicParamId, ParamValue)>,
    /// The frame the action starts at.
    pub anchor: FramePos,
    /// The digest of the keys currently produced (None = never baked).
    pub bake_digest: Option<ContentHash>,
    /// Whether the instance participates in simulation.
    pub enabled: bool,
    /// The per-instance correction overrides (absent = the template's mask
    /// decides). The toggle is an authored, per-instance decision.
    #[serde(default)]
    pub corrections: BTreeMap<CorrectionKind, bool>,
}

impl MechanicInstance {
    /// The parameter value for one parameter.
    pub fn param(&self, id: MechanicParamId) -> Option<&ParamValue> {
        self.params.iter().find(|(p, _)| *p == id).map(|(_, v)| v)
    }

    /// Set a parameter value (replacing an existing entry).
    pub fn set_param(&mut self, id: MechanicParamId, value: ParamValue) {
        if let Some(entry) = self.params.iter_mut().find(|(p, _)| *p == id) {
            entry.1 = value;
        } else {
            self.params.push((id, value));
        }
    }
}

/// A canonical action phase event published by the simulation stage.
///
/// The stage NEVER re-bakes: it resolves which leg of an already baked
/// action is active at a tick and publishes a marker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionPhaseEvent {
    /// The instance the phase belongs to.
    pub instance: MechanicInstanceId,
    /// The leg.
    pub leg: ActionPhaseLeg,
    /// The phase start (inclusive).
    pub start: FramePos,
    /// The phase end (exclusive).
    pub end: FramePos,
    /// The tick the event was resolved at.
    pub tick: ActionTick,
}
