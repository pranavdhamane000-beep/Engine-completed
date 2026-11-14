//! The mechanic template library (spec §42).
//!
//! The library is the INDEX of the available mechanics: the built-in
//! Level 3 catalogue plus any templates loaded from disk. Templates are
//! immutable; a project PINS a template id and revision so the base bake
//! stays reproducible.

use crate::error::{ActionError, ActionResult};
use crate::template::{MechanicTemplate, TEMPLATE_SCHEMA_VERSION};
use crate::types::{
    ActionPhase, ActionPhaseLeg, BlendMode, BoneRequirement, ClipRole, CorrectionKind,
    CorrectionMask, LayerRequirement, MechanicKind, ParamSpec, RootMotionLeg,
};
use anim_assets::ContentHash;
use anim_core::{MechanicParamId, MechanicTemplateId, Rational};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The library schema version.
pub const MECHANIC_LIBRARY_VERSION: u32 = 1;

/// The hash domain of a library document.
pub const LIBRARY_HASH_DOMAIN: &str = "anim_engine/mechanic_library_v1";

/// The template id of a kind (fixed, so the catalogue is stable).
pub fn template_id(kind: MechanicKind) -> MechanicTemplateId {
    let index =
        MechanicKind::ALL.iter().position(|k| k == &kind).unwrap_or_default() as u128;
    MechanicTemplateId::from_u128(0x4D45_4348_414E_4943_0000_0000_0000_0000u128 + index)
}

/// The parameter id of a named parameter (fixed, so it is stable across
/// processes).
pub fn param_id(name: &str) -> MechanicParamId {
    let digest = anim_core::domain_hash("anim_engine/mechanic_param_v1", name.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    MechanicParamId::from_u128(u128::from_le_bytes(bytes))
}

/// A builder for the built-in templates.
#[derive(Debug, Clone)]
pub struct TemplateBuilder {
    kind: MechanicKind,
    phases: Vec<ActionPhase>,
    params: Vec<ParamSpec>,
    bones: Vec<BoneRequirement>,
    layers: Vec<LayerRequirement>,
    corrections: CorrectionMask,
    root_motion: Vec<RootMotionLeg>,
    channels: Vec<String>,
}

impl TemplateBuilder {
    /// A builder for a kind.
    pub fn new(kind: MechanicKind) -> Self {
        Self {
            kind,
            phases: Vec::new(),
            params: Vec::new(),
            bones: Vec::new(),
            layers: Vec::new(),
            corrections: CorrectionMask::new(0.25),
            root_motion: Vec::new(),
            channels: Vec::new(),
        }
    }

    /// Add a leg with a rational share of the total duration.
    pub fn phase(mut self, leg: ActionPhaseLeg, num: i64, den: i64) -> Self {
        let ratio =
            Rational::new(num as i128, den as i128).unwrap_or_else(|_| Rational::zero());
        self.phases.push(ActionPhase::spec(leg, ratio));
        self
    }

    /// Add a parameter.
    pub fn param(mut self, spec: ParamSpec) -> Self {
        self.params.push(spec);
        self
    }

    /// Add the standard duration parameter.
    pub fn duration(self, frames: i64) -> Self {
        self.param(ParamSpec::int(
            param_id("duration"),
            "duration",
            frames,
            Some(1.0),
            None,
        ))
    }

    /// Add a required bone.
    pub fn bone(mut self, name: &str) -> Self {
        self.bones.push(BoneRequirement::required(name));
        self
    }

    /// Add a layer.
    pub fn layer(
        mut self,
        slot: u32,
        role: ClipRole,
        clip: &str,
        weight_param: Option<&str>,
        blend: BlendMode,
        required: bool,
    ) -> Self {
        self.layers.push(LayerRequirement {
            slot,
            role,
            clip: clip.to_string(),
            weight_param: weight_param.map(param_id),
            blend,
            required,
        });
        self
    }

    /// Permit a correction kind on a set of bones.
    pub fn correction(mut self, kind: CorrectionKind, bones: &[&str]) -> Self {
        self.corrections = std::mem::take(&mut self.corrections).permit(kind, bones);
        self
    }

    /// Set the correction cap.
    pub fn cap(mut self, cap: f64) -> Self {
        self.corrections.cap = cap;
        self
    }

    /// Add a root-motion profile entry.
    pub fn root(mut self, leg: ActionPhaseLeg, speed: f64, acceleration: f64) -> Self {
        self.root_motion.push(RootMotionLeg { leg, speed, acceleration });
        self
    }

    /// Declare a channel the mechanic writes.
    pub fn channel(mut self, path: &str) -> Self {
        self.channels.push(path.to_string());
        self
    }

    /// Build the template (sealed with its content hash).
    pub fn build(self) -> MechanicTemplate {
        let mut template = MechanicTemplate {
            id: template_id(self.kind),
            schema_version: TEMPLATE_SCHEMA_VERSION,
            revision: 1,
            kind: self.kind,
            content_hash: ContentHash([0u8; 32]),
            phases: self.phases,
            params: self.params,
            required_bones: self.bones,
            required_layers: self.layers,
            corrections: self.corrections,
            root_motion: self.root_motion,
            channels: self.channels,
        };
        template.seal();
        template
    }
}

/// The library of mechanic templates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MechanicLibrary {
    /// The library schema version.
    pub version: u32,
    /// The templates, keyed by id; each id holds its revisions.
    pub templates: BTreeMap<MechanicTemplateId, Vec<MechanicTemplate>>,
}

impl Default for MechanicLibrary {
    fn default() -> Self {
        Self::builtin()
    }
}

impl MechanicLibrary {
    /// An empty library.
    pub fn new() -> Self {
        Self { version: MECHANIC_LIBRARY_VERSION, templates: BTreeMap::new() }
    }

    /// The built-in Level 3 catalogue (all twenty kinds).
    pub fn builtin() -> Self {
        let mut library = Self::new();
        for template in crate::mechanics::all_templates() {
            library.insert(template);
        }
        library
    }

    /// Add a template (the revisions of one id are kept in order).
    pub fn insert(&mut self, template: MechanicTemplate) {
        let revisions = self.templates.entry(template.id).or_default();
        revisions.push(template);
        revisions.sort_by_key(|t| t.revision);
    }

    /// The current (highest) revision of a template.
    pub fn current(&self, id: MechanicTemplateId) -> Option<&MechanicTemplate> {
        self.templates.get(&id).and_then(|revisions| revisions.last())
    }

    /// One revision of a template.
    pub fn revision(
        &self,
        id: MechanicTemplateId,
        revision: u32,
    ) -> Option<&MechanicTemplate> {
        self.templates
            .get(&id)
            .and_then(|revisions| revisions.iter().find(|t| t.revision == revision))
    }

    /// The templates of a kind.
    pub fn by_kind(&self, kind: MechanicKind) -> Vec<&MechanicTemplate> {
        let mut out: Vec<&MechanicTemplate> =
            self.templates.values().flatten().filter(|t| t.kind == kind).collect();
        out.sort_by_key(|t| t.id);
        out
    }

    /// The kinds the library offers.
    pub fn kinds(&self) -> Vec<MechanicKind> {
        let mut kinds: Vec<MechanicKind> =
            self.templates.values().flatten().map(|t| t.kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    /// The number of templates.
    pub fn len(&self) -> usize {
        self.templates.values().map(Vec::len).sum()
    }

    /// Whether the library is empty.
    pub fn is_empty(&self) -> bool {
        self.templates.is_empty()
    }

    /// The digest of the library (the catalogue is pinned by this hash).
    pub fn digest(&self) -> ContentHash {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        ContentHash(anim_core::domain_hash(LIBRARY_HASH_DOMAIN, &bytes))
    }
}

/// Load a library from its JSON document.
///
/// The document lists the templates with their revisions and content
/// hashes; a template whose hash does not match is rejected.
pub fn load_library(json: &str) -> ActionResult<MechanicLibrary> {
    let document: serde_json::Value = serde_json::from_str(json).map_err(|e| {
        ActionError::InvalidTemplate(format!("mechanic library is not valid JSON: {e}"))
    })?;
    let version = document
        .get("version")
        .and_then(|v| v.as_u64())
        .unwrap_or(MECHANIC_LIBRARY_VERSION as u64) as u32;
    if version != MECHANIC_LIBRARY_VERSION {
        return Err(ActionError::UnsupportedSchema {
            found: version,
            supported: MECHANIC_LIBRARY_VERSION,
        });
    }
    let mut library = MechanicLibrary::new();
    let templates =
        document.get("templates").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    for entry in templates {
        let template: MechanicTemplate = serde_json::from_value(entry).map_err(|e| {
            ActionError::InvalidTemplate(format!("mechanic template is malformed: {e}"))
        })?;
        template.validate()?;
        template.verify_hash()?;
        library.insert(template);
    }
    Ok(library)
}

/// Serialize a library to its JSON document.
pub fn library_json(library: &MechanicLibrary) -> ActionResult<String> {
    serde_json::to_string_pretty(library)
        .map_err(|e| ActionError::InvalidTemplate(format!("mechanic library: {e}")))
}

/// The names of the built-in clips the catalogue binds.
///
/// The built-in clips are deterministic procedural curves: the engine has
/// no external clip format, so a mechanic always has a playable source.
/// A project may bind its own clips instead.
pub const BUILTIN_CLIP_NAMES: [&str; 38] = [
    "walk_base",
    "walk_footsteps",
    "run_base",
    "run_footsteps",
    "sprint_start_base",
    "sprint_stop_base",
    "jump_base",
    "jump_legs",
    "fall_base",
    "fall_arms",
    "land_light_base",
    "land_light_legs",
    "land_heavy_base",
    "land_heavy_legs",
    "dodge_base",
    "dodge_arms",
    "dash_base",
    "dash_arms",
    "turn_base",
    "turn_legs",
    "anticipation_base",
    "anticipation_arm",
    "attack_windup_base",
    "attack_windup_arm",
    "attack_strike_base",
    "attack_strike_arm",
    "attack_follow_base",
    "attack_follow_arm",
    "block_base",
    "block_arm",
    "hit_base",
    "hit_upper",
    "knockback_base",
    "knockback_legs",
    "recovery_base",
    "recovery_upper",
    "balance_base",
    "balance_legs",
];

/// The duration of the built-in clips (frames).
pub const BUILTIN_CLIP_FRAMES: i64 = 48;

/// The built-in clip library.
///
/// The clips are deterministic: the same name always yields the same
/// curve, so a bake is reproducible across processes.
pub fn builtin_clips() -> std::collections::BTreeMap<String, crate::types::ActionClip> {
    let mut clips = std::collections::BTreeMap::new();
    for name in BUILTIN_CLIP_NAMES {
        clips.insert(name.to_string(), builtin_clip(name));
    }
    clips
}

/// One built-in clip.
///
/// The shape is derived from the name: a deterministic swing whose
/// amplitude and phase come from the name's digest.
pub fn builtin_clip(name: &str) -> crate::types::ActionClip {
    use crate::types::{ActionClip, ClipKey, LoopMode};
    let digest = anim_core::domain_hash("anim_engine/mechanic_clip_v1", name.as_bytes());
    let amplitude = 0.2 + (digest[0] as f64 % 40.0) / 100.0;
    let quarter = Rational::new(BUILTIN_CLIP_FRAMES as i128 / 4, 1)
        .unwrap_or_else(|_| Rational::zero());
    let half = Rational::new(BUILTIN_CLIP_FRAMES as i128 / 2, 1)
        .unwrap_or_else(|_| Rational::zero());
    let three = Rational::new(BUILTIN_CLIP_FRAMES as i128 * 3 / 4, 1)
        .unwrap_or_else(|_| Rational::zero());
    let full =
        Rational::new(BUILTIN_CLIP_FRAMES as i128, 1).unwrap_or_else(|_| Rational::zero());
    let keys = vec![
        ClipKey { time: Rational::zero(), value: 0.0 },
        ClipKey { time: quarter, value: amplitude },
        ClipKey { time: half, value: 0.0 },
        ClipKey { time: three, value: -amplitude },
        ClipKey { time: full, value: 0.0 },
    ];
    let mut channels = std::collections::BTreeMap::new();
    channels.insert("spine.rotation".to_string(), keys);
    ActionClip {
        name: name.to_string(),
        duration: full,
        loop_mode: LoopMode::Loop,
        rate: Rational::new(1, 1).unwrap_or_else(|_| Rational::zero()),
        channels,
    }
}
