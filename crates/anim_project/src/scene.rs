//! Raw scenes, nodes, tracks and markers (spec 12.3).
//!
//! These are AUTHORITATIVE data (not evaluated snapshots — WP04 produces
//! those and reads them read-only). Structure is plain data with invariants
//! enforced by schema validation + commands:
//!   - nodes are parent-linked within their scene; cycles impossible
//!   - an asset reference must exist in the WP02 manifest
//!   - tracks target existing nodes
//!   - event definitions reference existing nodes and carry strictly
//!     increasing occurrence times (WP04 §13 prerequisite)

use crate::property::{PropertyTrack, PropertyValue};
use crate::schema::CombatData;
use crate::{ProjectError, ProjectResult};
use anim_core::{
    AssetId, EmitterSettings, EventDefinitionId, FramePos, NodeId, Rational, SpringEdge,
    SpringEdgeId, TrackId,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SceneData {
    pub name: String,
    /// Ordered by NodeId byte order (BTreeMap) — canonical serialization
    /// never depends on insertion order.
    pub nodes: BTreeMap<NodeId, NodeData>,
    pub tracks: BTreeMap<TrackId, TrackData>,
    pub markers: Vec<SceneMarker>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub authored_cameras: BTreeMap<NodeId, crate::schema::camera::AuthoredCamera>,
    #[serde(default, skip_serializing_if = "crate::schema::camera::ShotBoardV1::is_empty")]
    pub shot_board: crate::schema::camera::ShotBoardV1,
    /// Event definitions per spec §13 — WP04 derives concrete occurrences
    /// from these at evaluation time. Ordered by EventDefinitionId byte
    /// order; `serde(default)` keeps WP03-era documents loadable.
    #[serde(default)]
    pub events: BTreeMap<EventDefinitionId, EventDefinition>,
    /// Stochastic emitters per spec §14 (WP05): node → settings. Ordered by
    /// NodeId; `serde(default)` keeps WP04-era documents loadable.
    #[serde(default)]
    pub emitters: BTreeMap<NodeId, EmitterSettings>,
    /// Spring edges between scene nodes (WP05). Ordered by SpringEdgeId;
    /// `serde(default)` keeps former documents loadable.
    #[serde(default)]
    pub springs: BTreeMap<SpringEdgeId, SpringEdge>,
    /// WP14 secondary motion chains. Ordered by ChainId; `serde(default)`
    /// keeps former documents loadable.
    #[serde(default)]
    pub chains:
        BTreeMap<anim_core::ChainId, crate::schema::secondary::SecondaryChainComponent>,
    /// WP14 particle emitters. Ordered by EmitterId.
    #[serde(default)]
    pub vfx_emitters:
        BTreeMap<crate::schema::vfx::EmitterId, crate::schema::vfx::EmitterSpec>,
    /// WP14 stylized effect requests. Ordered by StylizedEffectId.
    #[serde(default)]
    pub stylized: BTreeMap<
        crate::schema::vfx::StylizedEffectId,
        crate::schema::vfx::StylizedEffectRequest,
    >,
    /// WP14 post-effect requests. Ordered by PostEffectId.
    #[serde(default)]
    pub post_effects:
        BTreeMap<crate::schema::vfx::PostEffectId, crate::schema::vfx::PostEffectRequest>,
    /// WP14 collider shapes. Ordered by ColliderId.
    #[serde(default)]
    pub colliders: BTreeMap<
        crate::schema::secondary::ColliderId,
        crate::schema::secondary::ColliderShape,
    >,
    /// WP14 follow drivers. Ordered by NodeId.
    #[serde(default)]
    pub follow_drivers: BTreeMap<NodeId, crate::schema::secondary::FollowDriverComponent>,
    /// WP14 registered cinematic effect templates, keyed by name.
    #[serde(default)]
    pub cinematic_effects: BTreeMap<String, crate::schema::vfx::CinematicEffect>,
    /// WP14 per-effect intensity curves, keyed by stylized effect id.
    #[serde(default)]
    pub intensity_curves:
        BTreeMap<crate::schema::vfx::StylizedEffectId, crate::schema::vfx::IntensityCurve>,
    /// WP20 applied mechanic instances. Ordered by MechanicInstanceId;
    /// `serde(default)` keeps former documents loadable (additive field, no
    /// schema-version bump).
    #[serde(default)]
    pub mechanic_instances:
        BTreeMap<anim_core::MechanicInstanceId, crate::schema::actions::MechanicInstance>,
    /// WP20 bake provenance per instance (the generated keys + digest).
    #[serde(default)]
    pub bake_records:
        BTreeMap<anim_core::MechanicInstanceId, crate::schema::actions::BakeRecord>,
    /// WP21 timing-section (markers, ghosts, exposure maps, preferences).
    /// Editor overlay data only — never evaluated, never exported.
    /// `serde(default)` keeps former documents loadable (additive field,
    /// no schema-version bump).
    #[serde(default)]
    pub timing: crate::schema::timing::TimingData,
    /// WP21 review annotations. Editor overlay data only — never evaluated,
    /// never exported.
    #[serde(default)]
    pub annotations: crate::schema::annotations::TimingAnnotations,
    /// Saved character rig bindings (blueprint task 03), keyed by the owner
    /// node. Ordered by NodeId; `serde(default)` keeps pre-feature documents
    /// byte-identical (the field is omitted when empty).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub characters: BTreeMap<NodeId, crate::schema::character::CharacterBinding>,
    /// Additional rig bindings for the same actor. The default remains in
    /// `characters`; variants are selected without replacing the actor node.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub character_variants:
        BTreeMap<NodeId, BTreeMap<uuid::Uuid, crate::schema::character::CharacterBinding>>,
    /// Saved combat choreography (blueprint task 10). Optional section
    /// containing weapons, grips, sequences, tracks and proposals.
    /// `serde(default)` keeps pre-feature documents loadable (additive field,
    /// no schema-version bump). Omitted when empty.
    #[serde(default, skip_serializing_if = "CombatData::is_empty")]
    pub combat: crate::schema::combat::CombatData,
    /// General per-art-node sprite cel tables. Empty maps are omitted so
    /// pre-cel documents retain byte-identical canonical serialization.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cel_tables: BTreeMap<NodeId, crate::schema::cel::CelTable>,
    /// Rest-space morph/FFD channels keyed by weighted artwork node.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skin_deformations: BTreeMap<NodeId, crate::schema::deformation::SkinDeformationV1>,
}

/// What an event occurrence MEANS downstream (kept in the authoritative
/// document; anim_scene re-exports it — dependency direction forbids the
/// reverse). MVP taxonomy matches proved consumer needs: emitter spawns,
/// audio cues and inspection notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    /// Animation-layer emission event (WP05 compiles it to a tick).
    Spawn,
    /// Audio cue with an optional bound asset (WP11 converts to samples).
    Cue,
    /// Editorial/annotation event with no simulation side effect.
    Note,
}

/// One schedulable event definition: WHO fires it, at WHAT exact times,
/// with WHAT priority and optional parameters (WP04 §13).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventDefinition {
    pub name: String,
    pub kind: EventKind,
    /// Sort priority in the canonical event key.
    pub priority: i32,
    /// The node producing occurrences (must exist in the scene).
    pub source: NodeId,
    /// Optional audio asset binding (Cue events; must exist in manifest).
    #[serde(default)]
    pub asset: Option<AssetId>,
    /// EXACT occurrence times, strictly increasing (validation invariant;
    /// the index in this vec IS the occurrence_index — a stable source key,
    /// never enumeration order per §13.7).
    pub times: Vec<Rational>,
    /// Named parameters carried into the occurrence payload.
    #[serde(default)]
    pub params: BTreeMap<String, PropertyValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeData {
    pub name: String,
    /// Parent within the SAME scene; None = root-level.
    pub parent: Option<NodeId>,
    /// Optional immutable asset reference (must exist in the manifest).
    pub asset: Option<AssetId>,
    /// Per-property key tracks keyed by canonical property name.
    pub properties: BTreeMap<String, PropertyTrack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackData {
    pub name: String,
    /// The animated node this track drives.
    pub target: NodeId,
    /// Blend priority layer (WP04: layers blend in authored priority order).
    pub layer: u32,
    /// The node property this track writes (must be nonempty).
    pub property: String,
}

/// A named marker in the scene timeline (camera cut or an editorial note).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneMarker {
    pub name: String,
    pub at: FramePos,
    pub kind: MarkerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_override: Option<uuid::Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkerKind {
    Cut,
    Note,
}

/// What a scene ACTUALLY holds, in the three quantities the §20.13 acceptance
/// manifest claims. One home on purpose: `anim_test_support` compares this with
/// its manifest (tools/scene_content_waivers.txt ratchets the difference) and
/// the §20.7 determinism runner refuses a document whose counts disagree with
/// the manifest it ships beside. Two definitions of "how many tracks is that"
/// would let those two checks drift apart, which is the defect class ADR-0023
/// exists to close.
///
/// A "track" is the scene-level track list PLUS every node property track: a
/// manifest line calling keyframe channels "tracks" covers both, and the union
/// is the only reading under which the claim can be false in an interesting way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneCounts {
    pub nodes: u32,
    pub tracks: u32,
    pub events: u32,
}

impl SceneData {
    /// Measure this scene against the §20.13 triple (see [`SceneCounts`]).
    pub fn counts(&self) -> SceneCounts {
        let deformation_tracks = self
            .skin_deformations
            .values()
            .map(|deformation| {
                deformation.morphs.len()
                    + deformation
                        .ffd_lattices
                        .iter()
                        .map(|lattice| 2 * lattice.controls.len())
                        .sum::<usize>()
            })
            .sum::<usize>();
        SceneCounts {
            nodes: self.nodes.len() as u32,
            tracks: self.tracks.len() as u32
                + self.nodes.values().map(|n| n.properties.len()).sum::<usize>() as u32
                + deformation_tracks as u32,
            events: self.events.len() as u32,
        }
    }

    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            nodes: BTreeMap::new(),
            tracks: BTreeMap::new(),
            markers: Vec::new(),
            authored_cameras: BTreeMap::new(),
            shot_board: crate::schema::camera::ShotBoardV1::default(),
            events: BTreeMap::new(),
            emitters: BTreeMap::new(),
            springs: BTreeMap::new(),
            chains: BTreeMap::new(),
            vfx_emitters: BTreeMap::new(),
            stylized: BTreeMap::new(),
            post_effects: BTreeMap::new(),
            colliders: BTreeMap::new(),
            follow_drivers: BTreeMap::new(),
            cinematic_effects: BTreeMap::new(),
            intensity_curves: BTreeMap::new(),
            mechanic_instances: BTreeMap::new(),
            bake_records: BTreeMap::new(),
            timing: crate::schema::timing::TimingData::new(),
            annotations: crate::schema::annotations::TimingAnnotations::new(),
            characters: BTreeMap::new(),
            character_variants: BTreeMap::new(),
            combat: crate::schema::combat::CombatData::new(),
            cel_tables: BTreeMap::new(),
            skin_deformations: BTreeMap::new(),
        }
    }

    /// Ancestors of `node` following persisted parent refs; empty root set.
    pub(crate) fn ancestors(&self, node: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut cursor = self.nodes.get(&node).and_then(|n| n.parent);
        while let Some(p) = cursor {
            if chain.contains(&p) {
                break; // validator guarantees this can't happen; belt + braces
            }
            chain.push(p);
            cursor = self.nodes.get(&p).and_then(|n| n.parent);
        }
        chain
    }

    pub(crate) fn validate_node_parents(&self) -> Result<(), ProjectError> {
        for (id, node) in &self.nodes {
            if let Some(p) = node.parent {
                if !self.nodes.contains_key(&p) {
                    return Err(ProjectError::Validation(format!(
                        "node {id}: parent {p} missing from scene"
                    )));
                }
                // cycle = self in own ancestor chain
                if self.ancestors(*id).contains(id) {
                    return Err(ProjectError::Validation(format!(
                        "node {id}: parent cycle detected"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Simulation authoring invariants (WP05 §14.2): emitter/spring nodes
    /// exist in the scene, endpoints differ, and every numeric setting is
    /// finite/in-range (delegated to the anim_core validators).
    pub(crate) fn validate_simulation_inputs(&self) -> Result<(), ProjectError> {
        for (node, settings) in &self.emitters {
            if !self.nodes.contains_key(node) {
                return Err(ProjectError::Validation(format!(
                    "emitter: node {node} missing from scene"
                )));
            }
            settings
                .validate()
                .map_err(|e| ProjectError::Validation(format!("emitter {node}: {e}")))?;
        }
        for (id, edge) in &self.springs {
            if !self.nodes.contains_key(&edge.a) {
                return Err(ProjectError::Validation(format!(
                    "spring edge {id}: endpoint A {} missing from scene",
                    edge.a
                )));
            }
            if !self.nodes.contains_key(&edge.b) {
                return Err(ProjectError::Validation(format!(
                    "spring edge {id}: endpoint B {} missing from scene",
                    edge.b
                )));
            }
            if edge.a == edge.b {
                return Err(ProjectError::Validation(format!(
                    "spring edge {id}: endpoints A and B are the same node"
                )));
            }
            edge.validate()
                .map_err(|e| ProjectError::Validation(format!("spring edge {id}: {e}")))?;
        }
        Ok(())
    }

    /// Event definition invariants (WP04 §13.5 step 1): source node exists,
    /// cue assets exist in the manifest, occurrence times strictly
    /// increasing, params finite. Public: the evaluator crate re-validates
    /// on the evaluation path (spec §13.11 — never evaluate a malformed
    /// definition silently).
    pub fn validate_event_definitions(
        &self,
        manifest: &anim_assets::AssetManifest,
    ) -> ProjectResult<()> {
        for (id, def) in &self.events {
            if !self.nodes.contains_key(&def.source) {
                return Err(ProjectError::Validation(format!(
                    "event definition {id}: source node {} missing from scene",
                    def.source
                )));
            }
            if let Some(a) = def.asset {
                if manifest.get(&a).is_none() {
                    return Err(ProjectError::Validation(format!(
                        "event definition {id}: asset {a} not present in manifest"
                    )));
                }
            }
            for w in def.times.windows(2) {
                if w[0] >= w[1] {
                    return Err(ProjectError::Validation(format!(
                        "event definition {id}: occurrence times not strictly increasing"
                    )));
                }
            }
            for (name, value) in &def.params {
                if name.is_empty() {
                    return Err(ProjectError::Validation(format!(
                        "event definition {id}: empty parameter name"
                    )));
                }
                value
                    .validate()
                    .map_err(|e| ProjectError::Validation(format!("event {id}: {e}")))?;
            }
        }
        Ok(())
    }
}
