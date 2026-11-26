//! Reusable deterministic synthetic scene builders (spec §20.3 scenes.rs).
//!
//! Tests A–E are PRIMARY acceptance content (spec §20.13); synthetic
//! micro-scenes may isolate failures but never replace them. Everything
//! built here is deterministic across fresh processes: ALL identities are
//! FIXED UUID constants (parsed, never `new_v4`), so content hashes are
//! stable and two processes can produce byte-identical artifacts.

pub mod clip;
pub mod performance;
pub mod production;

use anim_assets::hash::ContentHash;
use anim_project::ProjectDocument;
use serde::{Deserialize, Serialize};

/// Product test identifiers (spec §20.13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TestSceneId {
    /// A — full body: hierarchical character, keyframes, replacement cel.
    TestA,
    /// B — hands and face: finger pose, expression/viseme, close-up override.
    TestB,
    /// C — weapon handling: prop socket, attachments, draw/swing markers.
    TestC,
    /// D — coordinated fight: two+ rigs, paired tracks, contact reactions.
    TestD,
    /// E — cinematic production: 2.5D layers, camera, VFX, export parity.
    TestE,
}

impl TestSceneId {
    /// Canonical directory name under `benchmarks/scenes/`.
    pub fn dir_name(self) -> &'static str {
        match self {
            TestSceneId::TestA => "test_a",
            TestSceneId::TestB => "test_b",
            TestSceneId::TestC => "test_c",
            TestSceneId::TestD => "test_d",
            TestSceneId::TestE => "test_e",
        }
    }

    /// Ordered for stable iteration.
    pub const ALL: [TestSceneId; 5] = [
        TestSceneId::TestA,
        TestSceneId::TestB,
        TestSceneId::TestC,
        TestSceneId::TestD,
        TestSceneId::TestE,
    ];
}

/// Scene manifest per spec §20.13: documents counts, resolution, duration,
/// expected frames and APPROVED tolerances. Serialized to the frozen scene
/// directory; performance is recorded FROM manifests, never asserted.
///
/// `deny_unknown_fields` is the reason `content_note` no longer exists in the
/// fixtures: a key the Rust type does not model is read by nothing, survives no
/// regeneration, and turns every committed manifest into data the code cannot
/// reproduce. Now such a key is a load error instead of a silent drop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneManifest {
    pub scene_id: TestSceneId,
    pub title: String,
    pub fps_num: u32,
    pub fps_den: u32,
    /// Resolution the acceptance references were approved at.
    pub width: u32,
    pub height: u32,
    pub duration_frames: u64,
    pub node_count: u32,
    pub track_count: u32,
    pub event_count: u32,
    /// Resource accounting (mesh/bone/particle/light) per §20.13; zero until
    /// the engine produces real counts (honest, never asserted).
    pub resource_counts: ResourceCounts,
    /// Approved per-channel byte tolerance for image goldens (cross-hardware).
    pub image_tolerance: u8,
    /// PCM comparisons are EXACT (spec §20.6) — tolerance 0 by construction.
    pub pcm_tolerance: u32,
}

/// Resource counters (mesh/bone/particle/light) per §20.13 manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResourceCounts {
    pub meshes: u32,
    pub bones: u32,
    pub particles: u32,
    pub lights: u32,
}

/// A complete deterministic scene bundle.
#[derive(Debug, Clone)]
pub struct SceneBundle {
    pub document: ProjectDocument,
    pub manifest: SceneManifest,
    /// Fixed scene id used INSIDE the document (stable across processes).
    pub scene_id: anim_core::id::SceneId,
    /// What this builder was ASKED to synthesize. The truth test derives its
    /// structural expectations from here instead of restating them, so a
    /// builder that silently produces a different shape than it declares fails
    /// rather than being measured against the test's own copy of the numbers.
    pub content: SceneContent,
    pub(crate) objects: Vec<(ContentHash, Vec<u8>)>,
}

/// Parse a FIXED UUID constant into a typed id (deterministic primitive).
/// Panics only on a constant typo — a build-time invariant, checked by tests.
pub fn fixed_id<T: std::str::FromStr>(constant: &str) -> T {
    T::from_str(constant)
        .unwrap_or_else(|_| panic!("typed-id constant must be a valid UUID: {constant}"))
}

/// Which acceptance structure a scene actually carries.
///
/// This exists because `bundle()` used to take the node/track/event NUMBERS and
/// write them straight into the manifest while returning an empty document, so all
/// five scenes claimed a shape and none had one (ADR-0023 §7, task #13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneContent {
    HandsFace,
    PropSocket,
    Cinematic,
    /// `bodies` complete 4-joint characters (root → torso → arm_upper → arm_lower),
    /// each joint carrying one authored keyframe track, plus `events` event
    /// definitions distributed across their roots. A = 1 body / 2 events,
    /// D = 2 bodies / 6 events ("hierarchical character" / "two+ rigs").
    Bodies {
        bodies: usize,
        events: usize,
    },
}

/// The joints an acceptance body is built from, and the property each one is
/// animated on (spec §20.13's "hierarchical character" wording).
const CHAIN: [(&str, &str); 4] = [
    ("root", "position.x"),
    ("torso", "rotation"),
    ("arm_upper", "rotation"),
    ("arm_lower", "rotation"),
];

/// Fixed, deterministic node identity — never `new_v4` (this file's header rule:
/// content hashes must be byte-stable across fresh processes).
fn chain_id(body: usize, joint: usize) -> anim_core::NodeId {
    anim_core::NodeId::from_u128(
        0x5c0e_0000_0000_0000_0000_0000_0000_0000_u128 + (body * 16 + joint) as u128,
    )
}

/// Frame index → exact rational time in SECONDS at `fps`.
///
/// `Rational` is a TIME, never a frame count. Authoring key and event times as
/// `Rational::new(frame, 1)` placed every key one frame-rate too late: the 96-frame
/// test scene at 24 fps got keys at 24 s, 48 s, 72 s and 96 s, i.e. entirely
/// outside its own 4-second duration, and its "2 events" sat at 32 s and 64 s.
/// The §20.7 runner found this (ADR-0023 §9) by stepping the real
/// `TickSchedule`: two scenes with completely different authored content produced
/// identical simulation hashes because no key and no occurrence fell inside the
/// horizon of either. Count-only checks cannot see a unit error — every shape
/// assertion in `tests/scene_content_truth.rs` passed on the broken times.
fn frame_time(fps: (u32, u32), frame: i64) -> anim_core::Rational {
    anim_core::Rational::new(i128::from(frame) * i128::from(fps.1), i128::from(fps.0))
        .expect("integral frame time at a nonzero frame rate")
}

/// Four authored keys spread across the scene duration. The values are a pure
/// function of (joint, key index) — no wall clock, no randomness, finite by
/// construction so `PropertyValue::validate` cannot trip on them.
fn authored_track(
    joint: usize,
    duration_frames: u64,
    fps: (u32, u32),
) -> anim_project::PropertyTrack {
    use anim_project::{Easing, PropertyKey, PropertyValue};
    let span = duration_frames.max(4);
    let mut track = anim_project::PropertyTrack::new(Some(PropertyValue::Float(0.0)));
    for step in 0..4i64 {
        let frame = (step * (span as i64 / 4)).max(step);
        let value = 0.05 * (joint as f64 + 1.0) * (step as f64 - 1.5);
        track.upsert_key(PropertyKey {
            time: frame_time(fps, frame),
            value: PropertyValue::Float(value),
            easing: Easing::Smooth,
        });
    }
    track
}

/// One character as a real parent chain: `joint n` is a child of `joint n-1`,
/// so this is hierarchy, not four unrelated nodes wearing a chain's name.
fn chain_nodes(
    body: usize,
    label: &str,
    duration_frames: u64,
    fps: (u32, u32),
) -> Vec<(anim_core::NodeId, anim_project::scene::NodeData)> {
    let mut out = Vec::with_capacity(CHAIN.len());
    for (joint, (name, property)) in CHAIN.iter().enumerate() {
        let mut properties = std::collections::BTreeMap::new();
        properties
            .insert((*property).to_string(), authored_track(joint, duration_frames, fps));
        out.push((
            chain_id(body, joint),
            anim_project::scene::NodeData {
                name: format!("{name}_{label}"),
                parent: if joint == 0 { None } else { Some(chain_id(body, joint - 1)) },
                asset: None,
                properties,
            },
        ));
    }
    out
}

/// Event definitions on nodes that actually exist (the validator refuses a source
/// node missing from the scene, and occurrence times must strictly increase).
///
/// Occurrence times are authored in FRAMES and converted with [`frame_time`],
/// like the keyframes: two strictly-increasing values are not enough for an
/// event to be testable, they have to fall inside the scene's own duration.
fn event_definitions(
    bodies: usize,
    count: usize,
    duration_frames: u64,
    fps: (u32, u32),
) -> Vec<(anim_core::EventDefinitionId, anim_project::scene::EventDefinition)> {
    use anim_project::scene::{EventDefinition, EventKind};
    let span = duration_frames.max(count as u64 + 2);
    (0..count)
        .map(|i| {
            let body = i % bodies;
            let kind = match i % 3 {
                0 => EventKind::Spawn,
                1 => EventKind::Cue,
                _ => EventKind::Note,
            };
            let base = ((i as u64 + 1) * (span / (count as u64 + 1))) as i64;
            let times = vec![frame_time(fps, base), frame_time(fps, base + 1)];
            (
                anim_core::EventDefinitionId::from_u128(
                    0x5e0e_0000_0000_0000_0000_0000_0000_0000_u128 + i as u128,
                ),
                EventDefinition {
                    name: format!("event_{i}_on_body_{body}"),
                    kind,
                    priority: i as i32,
                    // Fired by the character's root joint, which is in the scene.
                    source: chain_id(body, 0),
                    asset: None,
                    times,
                    params: std::collections::BTreeMap::new(),
                },
            )
        })
        .collect()
}

/// The document the acceptance scenes are supposed to ship with.
fn acceptance_document(
    fps: (u32, u32),
    scene_id: anim_core::SceneId,
    duration_frames: u64,
    bodies: usize,
    events: usize,
) -> ProjectDocument {
    use anim_project::scene::SceneData;
    let mut document = fixed_document(fps);
    let mut nodes = std::collections::BTreeMap::new();
    for body in 0..bodies {
        for (id, data) in chain_nodes(body, &body.to_string(), duration_frames, fps) {
            nodes.insert(id, data);
        }
    }
    let scene = SceneData {
        name: format!("scene_{}", scene_id),
        nodes,
        events: event_definitions(bodies, events, duration_frames, fps)
            .into_iter()
            .collect(),
        ..SceneData::default()
    };
    document.scenes.insert(scene_id, scene);
    document
}

/// Build a fresh document with FIXED project id and rate (deterministic).
fn fixed_document(fps: (u32, u32)) -> ProjectDocument {
    let project_id =
        fixed_id::<anim_core::id::ProjectId>("1e5f0000-0000-4000-8000-000000000001");
    let rate = anim_core::FrameRate::new(fps.0, fps.1).expect("fixed frame rate");
    ProjectDocument::with_id(project_id, rate)
}

/// TEST A — Full body (spec §20.13): hierarchical character, authored
/// keyframes, replacement-cel property. Pose at specified frames matches
/// approved references; save/reopen and export preserve transforms and
/// event order.
pub fn test_a_full_body() -> SceneBundle {
    bundle(
        TestSceneId::TestA,
        "Test A — Full body",
        "2a5f0000-0000-4000-8000-00000000000a",
        (24, 1),
        (1280, 720),
        96,
        4,
        4,
        2,
        ResourceCounts { bones: 4, ..ResourceCounts::default() },
        SceneContent::Bodies { bodies: 1, events: 2 },
    )
}

/// TEST B — Hands and face (spec §20.13): finger pose, expression/viseme
/// tracks, close-up drawing override at exact frames.
pub fn test_b_hands_face() -> SceneBundle {
    bundle(
        TestSceneId::TestB,
        "Test B — Hands and face",
        "2a5f0000-0000-4000-8000-00000000000b",
        (24, 1),
        (1280, 720),
        72,
        6,
        8,
        3,
        ResourceCounts::default(),
        SceneContent::HandsFace,
    )
}

/// TEST C — Weapon handling (spec §20.13): prop socket attachment and
/// draw/swing marker ordering preserved after replay.
pub fn test_c_weapon() -> SceneBundle {
    bundle(
        TestSceneId::TestC,
        "Test C — Weapon handling",
        "2a5f0000-0000-4000-8000-00000000000c",
        (24, 1),
        (1280, 720),
        64,
        3,
        3,
        4,
        ResourceCounts::default(),
        SceneContent::PropSocket,
    )
}

/// TEST D — Coordinated fight (spec §20.13): two rigs, paired tracks,
/// contact-marker canonical ordering reproduced after random seeks.
pub fn test_d_coordinated_fight() -> SceneBundle {
    bundle(
        TestSceneId::TestD,
        "Test D — Coordinated fight",
        "2a5f0000-0000-4000-8000-00000000000d",
        (24, 1),
        (1280, 720),
        144,
        8,
        8,
        6,
        ResourceCounts::default(),
        SceneContent::Bodies { bodies: 2, events: 6 },
    )
}

/// TEST E — Cinematic production (spec §20.13): 2.5D layers, camera moves,
/// VFX, dialogue; clean fixed-quality export, no editor UI involved.
pub fn test_e_cinematic() -> SceneBundle {
    bundle(
        TestSceneId::TestE,
        "Test E — Cinematic production",
        "2a5f0000-0000-4000-8000-00000000000e",
        (24, 1),
        (1280, 720),
        240,
        10,
        10,
        8,
        ResourceCounts::default(),
        SceneContent::Cinematic,
    )
}

/// Shared builder: fixed scene id root derived from the shared prefix and a
/// per-scene final constant; all five scenes share one project id.
#[allow(clippy::too_many_arguments)]
fn bundle(
    id: TestSceneId,
    title: &str,
    scene_uuid: &str,
    fps: (u32, u32),
    resolution: (u32, u32),
    duration_frames: u64,
    nodes: u32,
    tracks: u32,
    events: u32,
    resources: ResourceCounts,
    content: SceneContent,
) -> SceneBundle {
    let scene_id = fixed_id::<anim_core::id::SceneId>(scene_uuid);
    let mut manifest = SceneManifest {
        scene_id: id,
        title: title.to_string(),
        fps_num: fps.0,
        fps_den: fps.1,
        width: resolution.0,
        height: resolution.1,
        duration_frames,
        node_count: nodes,
        track_count: tracks,
        event_count: events,
        resource_counts: resources,
        image_tolerance: 2,
        pcm_tolerance: 0,
    };
    let (document, objects) = match content {
        SceneContent::Bodies { bodies, events } => (
            acceptance_document(fps, scene_id, duration_frames, bodies, events),
            Default::default(),
        ),
        _ => {
            let mut document = fixed_document(fps);
            let objects = performance::author(&mut document, scene_id, content);
            let scene = &document.scenes[&scene_id];
            let counts = scene.counts();
            manifest.node_count = counts.nodes;
            manifest.track_count = counts.tracks;
            manifest.event_count = counts.events;
            // Bone counts here describe the authored joint nodes. Particle counts
            // are the maximum live particles for the fixture's authored bursts.
            manifest.resource_counts = match content {
                SceneContent::HandsFace => {
                    ResourceCounts { bones: 3, ..ResourceCounts::default() }
                }
                SceneContent::PropSocket => {
                    ResourceCounts { bones: 1, particles: 9, ..ResourceCounts::default() }
                }
                SceneContent::Cinematic => {
                    ResourceCounts { particles: 14, ..ResourceCounts::default() }
                }
                SceneContent::Bodies { .. } => unreachable!(),
            };
            (document, objects)
        }
    };
    SceneBundle { document, manifest, scene_id, content, objects }
}

/// Build the bundle for a given test scene id.
pub fn build(scene_id: TestSceneId) -> SceneBundle {
    match scene_id {
        TestSceneId::TestA => test_a_full_body(),
        TestSceneId::TestB => test_b_hands_face(),
        TestSceneId::TestC => test_c_weapon(),
        TestSceneId::TestD => test_d_coordinated_fight(),
        TestSceneId::TestE => test_e_cinematic(),
    }
}

/// BLAKE3 over canonical bytes — G-gate artifact hashing primitive.
/// ContentHash is always a validated 32-byte value (anim_assets).
pub fn hash_bytes(bytes: &[u8]) -> ContentHash {
    ContentHash(*blake3::hash(bytes).as_bytes())
}

/// Hash a bundle's CONTENT (project id + scene id + manifest). Run records
/// key artifacts by this hash (spec §20.6); two processes building the same
/// frozen scene MUST agree byte for byte.
pub fn bundle_hash(bundle: &SceneBundle) -> ContentHash {
    let mut buf = Vec::new();
    buf.extend_from_slice(bundle.document.project_id.to_string().as_bytes());
    buf.push(0);
    buf.extend_from_slice(bundle.scene_id.to_string().as_bytes());
    buf.push(0);
    buf.extend_from_slice(
        &serde_json::to_vec(&bundle.manifest).expect("manifest serialize"),
    );
    hash_bytes(&buf)
}

/// Serialize the manifest to its frozen JSON form.
pub fn manifest_json(bundle: &SceneBundle) -> String {
    serde_json::to_string_pretty(&bundle.manifest).expect("manifest serialize")
}

/// Name of the document artifact that travels with `scene.frozen`.
///
/// `scene.frozen` is the §20.13 *metadata* bundle — two ids and a manifest — and
/// carries no document by design. That is also why the spec §20.7 determinism
/// gate could hash `frame * constants` for two WP cycles without contradicting
/// anything: there was nothing here to evaluate. The runner now loads this file
/// beside it through `anim_project::load_document`, so a hash claimed over "the
/// frozen scene" is a hash over an actual document.
pub const PROJECT_FILE_NAME: &str = "project.anim.json";

/// The document in `anim_project`'s canonical form (compact, validated, the
/// same bytes `document_hash` digests). Written verbatim to
/// [`PROJECT_FILE_NAME`], so a committed fixture is exactly what the builder
/// produces — the same reproducibility claim already pinned for the manifest.
pub fn project_json(bundle: &SceneBundle) -> String {
    let bytes = anim_project::canonical_json(&bundle.document)
        .expect("canonical document bytes (canonical_json validates first)");
    String::from_utf8(bytes).expect("canonical JSON is UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundles_are_deterministic_across_calls() {
        let a1 = test_a_full_body();
        let a2 = test_a_full_body();
        assert_eq!(a1.scene_id, a2.scene_id);
        assert_eq!(a1.document.project_id, a2.document.project_id);
        assert_eq!(manifest_json(&a1), manifest_json(&a2));
        assert_eq!(bundle_hash(&a1), bundle_hash(&a2), "bundle hash stable");
    }

    #[test]
    fn all_frozen_scenes_have_unique_ids_and_exact_pcm() {
        let mut ids = std::collections::HashSet::new();
        for t in TestSceneId::ALL {
            let b = build(t);
            assert_eq!(b.manifest.scene_id, t, "{t:?} manifest id mismatch");
            assert!(ids.insert(b.scene_id), "duplicate scene id for {t:?}");
            assert!(b.manifest.duration_frames > 0);
            assert_eq!(b.manifest.pcm_tolerance, 0, "PCM must be exact");
        }
    }

    #[test]
    fn fixed_id_rejects_non_uuid_constants() {
        // A mistyped constant panics at build time, not silently diverges.
        let result =
            std::panic::catch_unwind(|| fixed_id::<anim_core::id::SceneId>("not-a-uuid"));
        assert!(result.is_err(), "invalid UUID must panic");
    }

    /// Task #13 made the builder produce content, so the determinism claim above
    /// has to be about the DOCUMENT or it is measuring the manifest twice:
    /// `bundle_hash` covers project id + scene id + manifest only, so a
    /// non-deterministic node, track or event identity would leave every existing
    /// assertion in this file green while making the acceptance scenes unstable
    /// across processes — which is the property this file's header exists to hold.
    #[test]
    fn built_documents_are_deterministic_across_calls() {
        for t in TestSceneId::ALL {
            let a = build(t);
            let b = build(t);
            assert_eq!(
                serde_json::to_string(&a.document).expect("serialize document"),
                serde_json::to_string(&b.document).expect("serialize document"),
                "{t:?}: the built document is not reproducible - the synthesized content \
                 must be fixed identities and pure functions of (body, joint, key), never \
                 new_v4 or a clock"
            );
        }
    }

    /// The scope of the §20.6 artifact hash, pinned rather than assumed: two
    /// bundles whose ids and manifests match hash identically EVEN THOUGH one
    /// carries a synthesized scene and the other carries none. If that ever stops
    /// being true, every committed artifact digest is a content digest, and that
    /// is an ADR-0010 approval decision — not something to notice when a suite
    /// goes red.
    #[test]
    fn bundle_hash_covers_ids_and_manifest_and_not_the_document() {
        let a = build(TestSceneId::TestA);
        let mut other = a.clone();
        other.document.scenes.clear();
        other.scene_id = a.scene_id;
        other.manifest = a.manifest.clone();
        assert_eq!(
            bundle_hash(&a),
            bundle_hash(&other),
            "bundle_hash now reads document content - which means the frozen-scene \
             artifact hashes recorded under §20.6 change meaning, and ADR-0010 owns that"
        );
    }
}
