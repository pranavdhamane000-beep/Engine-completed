//! Action mechanics data types (spec §42).
//!
//! The AUTHORED vocabulary (a mechanic instance, a baked channel write, the
//! bake provenance and the phase events) lives in `anim_project::schema::actions`
//! — it is saved project data and the command layer needs it without
//! depending on this crate. The types here are the TEMPLATE and ALGORITHM
//! vocabulary plus re-exports of the authored ones.

use anim_core::{
    FramePos, FrameRate, MechanicInstanceId, MechanicParamId, NodeId, Rational,
};
use anim_project::property::PropertyValue;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub use anim_project::schema::actions::{
    ActionPhaseEvent, ActionPhaseLeg, ActionTick, BakeRecord, ChannelWrite,
    ConflictResolution, CorrectionKind, MechanicInstance, MechanicKeyValue, ParamValue,
    RootKey,
};

/// The kind of a mechanic — the catalogue entry point.
///
/// Twenty kinds cover the Level 3 action set (spec §42).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum MechanicKind {
    Walk,
    Run,
    SprintStart,
    SprintStop,
    Turn,
    Jump,
    Fall,
    LightLanding,
    HeavyLanding,
    Dodge,
    Dash,
    Anticipation,
    AttackWindup,
    AttackStrike,
    AttackFollowThrough,
    Block,
    Hit,
    Knockback,
    Recovery,
    BalanceCorrection,
}

impl MechanicKind {
    /// Every kind, in catalogue order.
    pub const ALL: [MechanicKind; 20] = [
        MechanicKind::Walk,
        MechanicKind::Run,
        MechanicKind::SprintStart,
        MechanicKind::SprintStop,
        MechanicKind::Turn,
        MechanicKind::Jump,
        MechanicKind::Fall,
        MechanicKind::LightLanding,
        MechanicKind::HeavyLanding,
        MechanicKind::Dodge,
        MechanicKind::Dash,
        MechanicKind::Anticipation,
        MechanicKind::AttackWindup,
        MechanicKind::AttackStrike,
        MechanicKind::AttackFollowThrough,
        MechanicKind::Block,
        MechanicKind::Hit,
        MechanicKind::Knockback,
        MechanicKind::Recovery,
        MechanicKind::BalanceCorrection,
    ];

    /// The stable kebab-case name (the catalogue key and the JSON key).
    pub fn name(&self) -> &'static str {
        match self {
            MechanicKind::Walk => "walk",
            MechanicKind::Run => "run",
            MechanicKind::SprintStart => "sprint_start",
            MechanicKind::SprintStop => "sprint_stop",
            MechanicKind::Turn => "turn",
            MechanicKind::Jump => "jump",
            MechanicKind::Fall => "fall",
            MechanicKind::LightLanding => "light_landing",
            MechanicKind::HeavyLanding => "heavy_landing",
            MechanicKind::Dodge => "dodge",
            MechanicKind::Dash => "dash",
            MechanicKind::Anticipation => "anticipation",
            MechanicKind::AttackWindup => "attack_windup",
            MechanicKind::AttackStrike => "attack_strike",
            MechanicKind::AttackFollowThrough => "attack_follow_through",
            MechanicKind::Block => "block",
            MechanicKind::Hit => "hit",
            MechanicKind::Knockback => "knockback",
            MechanicKind::Recovery => "recovery",
            MechanicKind::BalanceCorrection => "balance_correction",
        }
    }

    /// The kind of a stable name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.name() == name)
    }

    /// The group the kind belongs to (the mechanics modules).
    pub fn group(&self) -> MechanicGroup {
        match self {
            MechanicKind::Walk
            | MechanicKind::Run
            | MechanicKind::SprintStart
            | MechanicKind::SprintStop => MechanicGroup::Locomotion,
            MechanicKind::Jump
            | MechanicKind::Fall
            | MechanicKind::LightLanding
            | MechanicKind::HeavyLanding => MechanicGroup::Vertical,
            MechanicKind::Dodge | MechanicKind::Dash => MechanicGroup::Lateral,
            MechanicKind::Turn => MechanicGroup::Turn,
            MechanicKind::Anticipation
            | MechanicKind::AttackWindup
            | MechanicKind::AttackStrike
            | MechanicKind::AttackFollowThrough
            | MechanicKind::Block => MechanicGroup::Combat,
            MechanicKind::Hit
            | MechanicKind::Knockback
            | MechanicKind::Recovery
            | MechanicKind::BalanceCorrection => MechanicGroup::Reactive,
        }
    }
}

/// The mechanic module a kind is implemented in.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum MechanicGroup {
    Locomotion,
    Vertical,
    Lateral,
    Turn,
    Combat,
    Reactive,
}

/// The kind of a template parameter.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ParamKind {
    Float,
    Int,
    Bool,
}

/// The specification of one template parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
    /// The parameter id.
    pub id: MechanicParamId,
    /// The stable name (the catalogue key).
    pub name: String,
    /// The value kind.
    pub kind: ParamKind,
    /// The default value.
    pub default: ParamValue,
    /// The lower bound (inclusive) for numeric parameters.
    pub min: Option<f64>,
    /// The upper bound (inclusive) for numeric parameters.
    pub max: Option<f64>,
    /// The quantization step (values are floored to a multiple of it).
    pub quantum: Option<f64>,
    /// Whether the parameter must be authored explicitly.
    pub required: bool,
}

impl ParamSpec {
    /// A float parameter with a range.
    pub fn float(
        id: MechanicParamId,
        name: &str,
        default: f64,
        min: Option<f64>,
        max: Option<f64>,
        quantum: Option<f64>,
    ) -> Self {
        Self {
            id,
            name: name.to_string(),
            kind: ParamKind::Float,
            default: ParamValue::Float(default),
            min,
            max,
            quantum,
            required: false,
        }
    }

    /// An integer parameter with a range.
    pub fn int(
        id: MechanicParamId,
        name: &str,
        default: i64,
        min: Option<f64>,
        max: Option<f64>,
    ) -> Self {
        Self {
            id,
            name: name.to_string(),
            kind: ParamKind::Int,
            default: ParamValue::Int(default),
            min,
            max,
            quantum: None,
            required: false,
        }
    }

    /// A boolean parameter.
    pub fn boolean(id: MechanicParamId, name: &str, default: bool) -> Self {
        Self {
            id,
            name: name.to_string(),
            kind: ParamKind::Bool,
            default: ParamValue::Bool(default),
            min: None,
            max: None,
            quantum: None,
            required: false,
        }
    }
}

/// The authored parameter values of one instance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParamsMap {
    /// The values, keyed by parameter id.
    pub values: BTreeMap<MechanicParamId, ParamValue>,
}

impl ParamsMap {
    /// An empty map.
    pub fn new() -> Self {
        Self::default()
    }

    /// A map built from pairs.
    pub fn from_pairs(pairs: Vec<(MechanicParamId, ParamValue)>) -> Self {
        Self { values: pairs.into_iter().collect() }
    }

    /// One value.
    pub fn get(&self, id: MechanicParamId) -> Option<&ParamValue> {
        self.values.get(&id)
    }

    /// Set one value.
    pub fn set(&mut self, id: MechanicParamId, value: ParamValue) {
        self.values.insert(id, value);
    }

    /// The number of authored values.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether nothing is authored.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// The resolved parameter values plus the diagnostics of the resolution.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedParams {
    /// The resolved values (defaults filled in, ranges applied).
    pub values: BTreeMap<MechanicParamId, ParamValue>,
    /// The diagnostics produced while resolving.
    pub diagnostics: Vec<MechanicDiagnostic>,
}

impl ResolvedParams {
    /// One resolved value.
    pub fn get(&self, id: MechanicParamId) -> Option<&ParamValue> {
        self.values.get(&id)
    }

    /// One resolved value as a float.
    pub fn float(&self, id: MechanicParamId) -> Option<f64> {
        self.values.get(&id).and_then(ParamValue::as_f64)
    }

    /// One resolved value as an integer.
    pub fn int(&self, id: MechanicParamId) -> Option<i64> {
        self.values.get(&id).and_then(ParamValue::as_i64)
    }

    /// One resolved value as a boolean.
    pub fn bool(&self, id: MechanicParamId) -> Option<bool> {
        self.values.get(&id).and_then(ParamValue::as_bool)
    }
}

/// A bone the mechanic needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneRequirement {
    /// The bone name.
    pub name: String,
    /// Whether the bake fails without it.
    pub required: bool,
}

impl BoneRequirement {
    /// A required bone.
    pub fn required(name: &str) -> Self {
        Self { name: name.to_string(), required: true }
    }

    /// An optional bone.
    pub fn optional(name: &str) -> Self {
        Self { name: name.to_string(), required: false }
    }
}

/// The role a clip plays in the layered pose.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ClipRole {
    /// The full-body base pose.
    Base,
    /// An additive layer.
    Additive,
    /// An overriding layer (replaces the base on its channels).
    Override,
    /// The upper body.
    UpperBody,
    /// The lower body.
    LowerBody,
    /// The weapon arm.
    Weapon,
}

/// How a layer blends onto the accumulated pose.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum BlendMode {
    /// The layer replaces the accumulated value (weighted).
    Replace,
    /// The layer adds to the accumulated value (weighted).
    Add,
}

/// A layer of the mechanic: one clip in one slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerRequirement {
    /// The fixed slot order (lower slots are sampled first).
    pub slot: u32,
    /// The role of the layer.
    pub role: ClipRole,
    /// The clip name bound to the slot.
    pub clip: String,
    /// The parameter carrying the layer weight (None = weight 1).
    pub weight_param: Option<MechanicParamId>,
    /// The blend mode.
    pub blend: BlendMode,
    /// Whether the bake fails without the clip.
    pub required: bool,
}

impl Default for CorrectionMask {
    fn default() -> Self {
        Self::new(0.25)
    }
}

/// The correction permissions of a mechanic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorrectionMask {
    /// The permitted correction kinds.
    pub kinds: BTreeSet<CorrectionKind>,
    /// The bones each kind may move.
    pub bones: BTreeMap<CorrectionKind, Vec<String>>,
    /// The correction magnitude cap (units).
    pub cap: f64,
}

impl CorrectionMask {
    /// An empty mask with a cap.
    pub fn new(cap: f64) -> Self {
        Self { kinds: BTreeSet::new(), bones: BTreeMap::new(), cap }
    }

    /// Permit a kind on a set of bones.
    pub fn permit(mut self, kind: CorrectionKind, bones: &[&str]) -> Self {
        self.kinds.insert(kind);
        self.bones.insert(kind, bones.iter().map(|b| (*b).to_string()).collect::<Vec<_>>());
        self
    }

    /// Whether the kind is permitted.
    pub fn allows(&self, kind: CorrectionKind) -> bool {
        self.kinds.contains(&kind)
    }

    /// The bones a kind may move.
    pub fn bones_for(&self, kind: CorrectionKind) -> &[String] {
        self.bones.get(&kind).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// How a clip repeats past its end.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum LoopMode {
    /// Hold the last frame (the clip cannot cover more than its duration).
    Clamp,
    /// Repeat from the start.
    Loop,
    /// Alternate forward and backward.
    PingPong,
}

/// One key of a clip channel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClipKey {
    /// The exact time of the key (frames on the clip's own grid).
    pub time: Rational,
    /// The value.
    pub value: f64,
}

/// A sampled animation clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionClip {
    /// The clip name.
    pub name: String,
    /// The clip duration in frames.
    pub duration: Rational,
    /// The repeat mode.
    pub loop_mode: LoopMode,
    /// The authored playback rate (clip frames per action frame).
    pub rate: Rational,
    /// The channels of the clip, keyed by `bone.channel`.
    pub channels: BTreeMap<String, Vec<ClipKey>>,
}

impl ActionClip {
    /// A clip with a single channel.
    pub fn single(
        name: &str,
        duration: Rational,
        loop_mode: LoopMode,
        channel: &str,
        keys: Vec<(Rational, f64)>,
    ) -> Self {
        let mut channels = BTreeMap::new();
        channels.insert(
            channel.to_string(),
            keys.into_iter().map(|(time, value)| ClipKey { time, value }).collect(),
        );
        Self {
            name: name.to_string(),
            duration,
            loop_mode,
            rate: Rational::new(1, 1).expect("1/1 is valid"),
            channels,
        }
    }

    /// The number of frames the clip can supply for a request.
    ///
    /// A clamped clip cannot cover more than its own duration; looping
    /// clips cover any request.
    pub fn usable_frames(&self, requested: Rational) -> Option<i64> {
        match self.loop_mode {
            LoopMode::Clamp => {
                let available = self.duration.to_f64().floor() as i64;
                let needed = requested.to_f64().ceil() as i64;
                if needed > available {
                    None
                } else {
                    Some(available)
                }
            }
            LoopMode::Loop | LoopMode::PingPong => Some(requested.to_f64().ceil() as i64),
        }
    }
}

/// One leg of a mechanic with its share of the total duration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionPhase {
    /// The leg.
    pub leg: ActionPhaseLeg,
    /// The phase start (filled in by the baker).
    pub start: FramePos,
    /// The phase end (filled in by the baker).
    pub end: FramePos,
    /// The share of the total duration (the ratios sum to exactly 1).
    pub ratio: Rational,
}

impl ActionPhase {
    /// A phase specification (the bounds are resolved at bake time).
    pub fn spec(leg: ActionPhaseLeg, ratio: Rational) -> Self {
        Self { leg, start: FramePos::zero(), end: FramePos::zero(), ratio }
    }

    /// The number of frames the phase covers.
    pub fn frames(&self) -> i64 {
        self.end.frame() - self.start.frame()
    }
}

/// The root-motion profile of one leg.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RootMotionLeg {
    /// The leg the profile applies to.
    pub leg: ActionPhaseLeg,
    /// The speed at the start of the leg (units per second).
    pub speed: f64,
    /// The acceleration across the leg (units per second squared).
    pub acceleration: f64,
}

/// An IK override proposal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IkOverride {
    /// The bone the override drives.
    pub bone: String,
    /// The target position.
    pub target: [f64; 2],
    /// The weight (0 = no effect, 1 = full effect).
    pub weight: f64,
    /// The first frame the override is valid at.
    pub valid_from: FramePos,
    /// The frame the override stops being valid at.
    pub valid_to: FramePos,
}

/// A contact lock proposal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactLock {
    /// The bone that holds the contact.
    pub bone: String,
    /// The contact position.
    pub position: [f64; 2],
    /// The weight of the lock.
    pub weight: f64,
    /// The leg the contact happens in.
    pub leg: ActionPhaseLeg,
}

/// The diagnostic codes a mechanic can report.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum DiagnosticCode {
    /// A parameter was clamped into its range.
    ParameterClamped,
    /// A parameter was quantized.
    ParameterQuantized,
    /// A correction was clamped to the cap.
    CorrectionClamped,
    /// A required bone is missing.
    MissingBone,
    /// A required clip is missing.
    MissingClip,
    /// A clip is shorter than the requested phase.
    InsufficientClipFrames,
    /// The phase ratios do not sum to exactly 1.
    PhaseRatioMismatch,
    /// A merge conflict was detected.
    MergeConflict,
    /// The action has no animator-reviewed keys.
    UnderAuthored,
}

/// The severity of a diagnostic.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

/// One diagnostic of a bake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MechanicDiagnostic {
    /// The code.
    pub code: DiagnosticCode,
    /// The phase the diagnostic belongs to.
    pub phase: Option<ActionPhaseLeg>,
    /// The bone the diagnostic belongs to.
    pub bone: Option<String>,
    /// The time the diagnostic belongs to.
    pub time: Option<FramePos>,
    /// The severity.
    pub severity: DiagnosticSeverity,
    /// The human-readable message.
    pub message: String,
}

impl MechanicDiagnostic {
    /// A diagnostic without a phase, bone or time.
    pub fn simple(
        code: DiagnosticCode,
        severity: DiagnosticSeverity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            phase: None,
            bone: None,
            time: None,
            severity,
            message: message.into(),
        }
    }
}

/// The output of one bake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BakeResult {
    /// The generated keys (ordinary scene keyframe data).
    pub keys: Vec<ChannelWrite>,
    /// The IK override proposals.
    pub ik_overrides: Vec<IkOverride>,
    /// The contact lock proposals.
    pub contact_locks: Vec<ContactLock>,
    /// The root-motion keys.
    pub root_motion: Vec<RootKey>,
    /// The resolved phases.
    pub phases: Vec<ActionPhase>,
    /// The diagnostics.
    pub diagnostics: Vec<MechanicDiagnostic>,
}

impl BakeResult {
    /// The number of generated keys.
    pub fn key_count(&self) -> usize {
        self.keys.len()
    }

    /// The number of diagnostics with error severity.
    pub fn error_count(&self) -> usize {
        self.diagnostics.iter().filter(|d| d.severity == DiagnosticSeverity::Error).count()
    }
}

/// The context a bake runs in.
#[derive(Debug, Clone, PartialEq)]
pub struct BakeContext {
    /// The character node the action drives.
    pub character: NodeId,
    /// The instance the bake belongs to (the provenance of the keys).
    pub instance: MechanicInstanceId,
    /// The anchor frame the action starts at (the produced keys are
    /// absolute document times).
    pub anchor: FramePos,
    /// The project frame grid (one tick = one frame).
    pub frame_rate: FrameRate,
    /// The bones present on the character.
    pub rig: Vec<String>,
    /// The clips available to the bake, keyed by clip name.
    pub clips: BTreeMap<String, ActionClip>,
    /// The current channel values (the base pose), keyed by `bone.channel`.
    pub base_values: BTreeMap<String, f64>,
    /// The current FK positions of the bones, keyed by bone name.
    pub current_positions: BTreeMap<String, [f64; 2]>,
    /// The global correction cap (the effective cap is the smaller one).
    pub correction_cap: f64,
    /// The optional deterministic seed for stylized noise.
    pub seed: Option<u64>,
}

impl BakeContext {
    /// A context with the given character and grid.
    pub fn new(character: NodeId, frame_rate: FrameRate) -> Self {
        Self {
            character,
            instance: MechanicInstanceId::from_u128(0),
            anchor: FramePos::zero(),
            frame_rate,
            rig: Vec::new(),
            clips: BTreeMap::new(),
            base_values: BTreeMap::new(),
            current_positions: BTreeMap::new(),
            correction_cap: 0.25,
            seed: None,
        }
    }

    /// Add a bone to the rig.
    pub fn with_bone(mut self, bone: &str) -> Self {
        self.rig.push(bone.to_string());
        self
    }

    /// Add a clip.
    pub fn with_clip(mut self, clip: ActionClip) -> Self {
        self.clips.insert(clip.name.clone(), clip);
        self
    }
}

/// A reference to one document key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KeyRef {
    /// The node.
    pub node: NodeId,
    /// The property.
    pub property: String,
    /// The time.
    pub time: Rational,
}

/// One merge conflict: an animator-touched key that the new bake would
/// change. Conflicts stay VISIBLE and need an explicit command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeConflict {
    /// The node.
    pub node: NodeId,
    /// The property.
    pub property: String,
    /// The time.
    pub time: Rational,
    /// The value currently in the document.
    pub current: PropertyValue,
    /// The value the new bake proposes.
    pub proposed: PropertyValue,
}

/// The outcome of a three-way reapply merge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeResult {
    /// The keys to write.
    pub writes: Vec<ChannelWrite>,
    /// The generated keys to remove.
    pub removals: Vec<KeyRef>,
    /// The conflicts that need an explicit resolution.
    pub conflicts: Vec<MergeConflict>,
    /// The number of animator-touched keys that were preserved.
    pub preserved: usize,
    /// The number of untouched generated keys that were replaced.
    pub replaced: usize,
    /// The number of untouched generated keys that were removed.
    pub removed: usize,
}

impl MergeResult {
    /// Whether the merge is free of conflicts.
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// Whether an action has been reviewed by an animator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewStatus {
    /// At least one generated key was edited by the animator.
    Authored,
    /// The action is still exactly what the baker produced.
    UnderAuthored,
}

/// The canonical property prefix of the generated keys.
pub const ACTION_PROPERTY_PREFIX: &str = "action.";

/// The canonical property name of a generated channel.
///
/// The channel path is `bone.channel` (e.g. `spine.rotation`), so the
/// property is `action.spine.rotation`.
pub fn action_property(channel: &str) -> String {
    format!("{ACTION_PROPERTY_PREFIX}{channel}")
}
