//! The mechanic template (spec §42).
//!
//! A template is IMMUTABLE library data: an id, a schema version, a kind, a
//! content hash, the phase ratios, the parameter specs, the required bones
//! and layers and the correction permissions. The content hash pins the
//! template bytes so a project can prove which revision produced its keys.

use crate::error::{ActionError, ActionResult};
use crate::types::{
    ActionPhase, ActionPhaseLeg, BoneRequirement, CorrectionMask, LayerRequirement,
    MechanicKind, ParamSpec, RootMotionLeg,
};
use anim_assets::ContentHash;
use anim_core::MechanicTemplateId;
use serde::{Deserialize, Serialize};

/// The hash domain of a mechanic template.
pub const TEMPLATE_HASH_DOMAIN: &str = "anim_engine/mechanic_template_v1";

/// The template schema version this build produces.
pub const TEMPLATE_SCHEMA_VERSION: u32 = 1;

/// An immutable mechanic template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MechanicTemplate {
    /// The template id.
    pub id: MechanicTemplateId,
    /// The template schema version.
    pub schema_version: u32,
    /// The template revision (a project pins the revision it baked).
    pub revision: u32,
    /// The mechanic kind.
    pub kind: MechanicKind,
    /// The content hash of the template bytes.
    pub content_hash: ContentHash,
    /// The legs of the mechanic with their duration ratios.
    pub phases: Vec<ActionPhase>,
    /// The parameter specs.
    pub params: Vec<ParamSpec>,
    /// The bones the mechanic needs.
    pub required_bones: Vec<BoneRequirement>,
    /// The layers (clips) the mechanic samples.
    pub required_layers: Vec<LayerRequirement>,
    /// The correction permissions.
    pub corrections: CorrectionMask,
    /// The root-motion profile per leg.
    pub root_motion: Vec<RootMotionLeg>,
    /// The channels the mechanic writes.
    pub channels: Vec<String>,
}

impl MechanicTemplate {
    /// The canonical bytes of the template (everything but the hash).
    pub fn canonical_bytes(&self) -> ActionResult<Vec<u8>> {
        #[derive(Serialize)]
        struct Digest<'a> {
            id: MechanicTemplateId,
            schema_version: u32,
            revision: u32,
            kind: MechanicKind,
            phases: &'a [ActionPhase],
            params: &'a [ParamSpec],
            required_bones: &'a [BoneRequirement],
            required_layers: &'a [LayerRequirement],
            corrections: &'a CorrectionMask,
            root_motion: &'a [RootMotionLeg],
            channels: &'a [String],
        }
        serde_json::to_vec(&Digest {
            id: self.id,
            schema_version: self.schema_version,
            revision: self.revision,
            kind: self.kind,
            phases: &self.phases,
            params: &self.params,
            required_bones: &self.required_bones,
            required_layers: &self.required_layers,
            corrections: &self.corrections,
            root_motion: &self.root_motion,
            channels: &self.channels,
        })
        .map_err(|e| ActionError::InvalidTemplate(format!("canonical bytes: {e}")))
    }

    /// The content hash of the template bytes.
    pub fn compute_hash(&self) -> ContentHash {
        let bytes = self.canonical_bytes().unwrap_or_default();
        ContentHash(anim_core::domain_hash(TEMPLATE_HASH_DOMAIN, &bytes))
    }

    /// Recompute and store the content hash.
    pub fn seal(&mut self) {
        self.content_hash = self.compute_hash();
    }

    /// The parameter spec with a name.
    pub fn param_by_name(&self, name: &str) -> Option<&ParamSpec> {
        self.params.iter().find(|p| p.name == name)
    }

    /// The parameter spec with an id.
    pub fn param(&self, id: anim_core::MechanicParamId) -> Option<&ParamSpec> {
        self.params.iter().find(|p| p.id == id)
    }

    /// The phase specification of a leg.
    pub fn phase(&self, leg: ActionPhaseLeg) -> Option<&ActionPhase> {
        self.phases.iter().find(|p| p.leg == leg)
    }

    /// The root-motion profile of a leg.
    pub fn root_motion_leg(&self, leg: ActionPhaseLeg) -> Option<&RootMotionLeg> {
        self.root_motion.iter().find(|r| r.leg == leg)
    }

    /// Validate the template.
    ///
    /// The checks are the preflight the bake relies on: the schema version
    /// must be supported, the ratios must sum to exactly 1, the parameter
    /// names must be unique and the layer slots must be unique.
    pub fn validate(&self) -> ActionResult<()> {
        if self.schema_version != TEMPLATE_SCHEMA_VERSION {
            return Err(ActionError::UnsupportedSchema {
                found: self.schema_version,
                supported: TEMPLATE_SCHEMA_VERSION,
            });
        }
        if self.phases.is_empty() {
            return Err(ActionError::InvalidTemplate(
                "the template declares no phases".into(),
            ));
        }
        // The ratios must sum to EXACTLY 1 (spec §42 validation).
        let mut sum = anim_core::Rational::zero();
        for phase in &self.phases {
            sum = sum
                .checked_add(phase.ratio)
                .map_err(|e| ActionError::InvalidTemplate(format!("phase ratio: {e:?}")))?;
        }
        let one = anim_core::Rational::new(1, 1)
            .map_err(|e| ActionError::InvalidTemplate(e.to_string()))?;
        if sum != one {
            return Err(ActionError::PhaseRatioMismatch { sum: sum.to_string() });
        }
        let mut names: Vec<&str> = self.params.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        for pair in names.windows(2) {
            if pair[0] == pair[1] {
                return Err(ActionError::InvalidTemplate(format!(
                    "duplicate parameter name: {}",
                    pair[0]
                )));
            }
        }
        let mut slots: Vec<u32> = self.required_layers.iter().map(|l| l.slot).collect();
        slots.sort_unstable();
        for pair in slots.windows(2) {
            if pair[0] == pair[1] {
                return Err(ActionError::InvalidTemplate(format!(
                    "duplicate layer slot: {}",
                    pair[0]
                )));
            }
        }
        if !self.corrections.cap.is_finite() || self.corrections.cap < 0.0 {
            return Err(ActionError::InvalidTemplate(
                "the correction cap must be finite and non-negative".into(),
            ));
        }
        Ok(())
    }

    /// Verify the pinned content hash.
    pub fn verify_hash(&self) -> ActionResult<()> {
        let computed = self.compute_hash();
        if computed != self.content_hash {
            return Err(ActionError::HashMismatch {
                expected: self.content_hash.to_hex(),
                found: computed.to_hex(),
            });
        }
        Ok(())
    }
}
