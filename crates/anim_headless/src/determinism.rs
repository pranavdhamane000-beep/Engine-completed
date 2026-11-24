//! The spec §20.7 determinism runner (task #12, ADR-0023 §9).
//!
//! ## What this replaced
//!
//! Until 2026-11-18 this command loaded nothing and simulated nothing. It parsed
//! the two ids out of `scene.frozen`, DISCARDED both, parsed the manifest only to
//! prove it was JSON, and then wrote four artifact hashes that were BLAKE3 over
//! `frame * 0x9E3779B97F4A7C15` / `frame * 0xBF58476D1CE4E5B9` — an arithmetic
//! sequence of the frame index. `--cadence`, `--audio-chunk` and
//! `--readback-slots` were bound to `_name` parameters and never read, so the
//! §20.7 "different tunables, same hashes" agreement was structural rather than
//! behavioural, and the release gate ran it as "10,000-frame determinism".
//! ADR-0023 §7 recorded it; `crates/anim_headless/tests/determinism.rs` pinned
//! the blindness; task #13 gave the acceptance scenes real content to run over.
//!
//! ## What each hash is now
//!
//! Every artifact below is produced by the engine's own CPU code path. No
//! parallel implementation of evaluation, stepping or mixing lives here.
//!
//! * **`frame_input_hash`** — the deterministic INPUT stream: the loaded
//!   document's own `anim_project::document_hash`, the scene id, and each frame's
//!   exact rational start time from `FrameRate::time_of`. It moves when the
//!   document moves, which is the minimum a frame-input digest must do.
//! * **`simulation_hash`** — `SimState::canonical_hash()` folded over EVERY tick
//!   of `anim_sim::step_once`, with the checkpoint cadence actually supplied to
//!   `SimulationContext::build` (`--cadence` frames × `ticks_per_frame`). This is
//!   the same per-tick digest the §14.7 checkpoint machinery and the g4 probe use.
//! * **`event_hash`** — both canonicalizations of the authored events: the sim's
//!   `TickSchedule` occurrence sequence (tick, priority, source, local sequence,
//!   derived occurrence id, kind, payload) and the scene's own
//!   `anim_scene::events_hash` over `events_for_frame` for every frame.
//! * **`pcm_hash`** — `anim_audio`'s real mixer: `compile_plan` over the range's
//!   cue set, then `mix_range` per `--audio-chunk` window across the exact
//!   `OfflineAudioSpec::sample_range()`, folding the interleaved i16 output. The
//!   chunk size is therefore a live input, and chunk invariance of the mixed bytes
//!   becomes a measured claim instead of an untested placeholder (see
//!   `crates/anim_audio/tests/offline.rs`, whose two chunk tests assert nothing).
//!
//! ## Honest residuals
//!
//! * **`--readback-slots` is accepted, echoed and NOT exercised.** The only
//!   readback ring in the workspace is `anim_export::ReadbackRing::new(&wgpu::Device,
//!   …)`, and there is no production adapter helper with a typed "no adapter"
//!   refusal — `budget_report.rs` calls `.expect("no adapter")`. Giving the slot
//!   count a fake CPU consumer here would be exactly the pattern ADR-0023 spends
//!   its existence removing, so the parameter is reported as unexercised instead.
//!   Tracked as open work; the §20.7 slot-equivalence claim must not be quoted
//!   until something real reads it.
//! * **PCM is silence for the current fixtures, and that is a fact about the
//!   scenes, not a proof the mixer works.** `compile_plan` skips cues with
//!   `asset: None`, and the acceptance events authored in
//!   `anim_test_support::scenes` carry no asset, so the plan has zero clips and
//!   `mix_range` writes exact-length digital silence through the engine's own
//!   sample-range arithmetic. It is NOT true that adding a cue with a resolvable
//!   asset would make real samples appear "with no code change" — writing
//!   `crates/anim_audio/tests/offline.rs` measured what actually happens:
//!   `mix_range` indexes its accumulator by frames while iterating interleaved
//!   samples, so the first non-empty clip overruns the buffer and panics
//!   (`mix.rs:114`, "index out of bounds: the len is 2048 but the index is 2048").
//!   Task #22. Until it is fixed, `pcm_hash` is a deterministic digest of silence
//!   plus the plan's shape, and this file must be quoted that way.
//! * **The frozen scene is now two files.** `scene.frozen` (project id, scene id,
//!   manifest) is the §20.13 metadata bundle; the document beside it,
//!   `project.anim.json`, is what gets loaded. Both are written by
//!   `anim_test_support::determinism::frozen_scene_path`, so a fixture and the code
//!   that regenerates it cannot drift apart silently.

use anim_assets::{AssetResolver, AssetStore, ContentHash};
use anim_audio::{compile_plan, mix_range, OfflineAudioSpec, SampleOffset, SampleRange};
use anim_core::{FramePos, FrameRange, Rational};
use anim_project::{EventKind, ProjectDocument, SceneCounts};
use anim_scene::{events_for_frame, events_hash, AudioCue, SceneEvaluator, SceneSnapshot};
use anim_sim::{step_once, SimulationContext};
use std::path::{Path, PathBuf};

/// File name of the document artifact that must sit beside `scene.frozen`.
pub(crate) const PROJECT_FILE_NAME: &str = "project.anim.json";

/// A refusal that names the stage it happened at. Every message here is written
/// to be actionable from the CLI alone: file, numbers, and which side to fix.
#[derive(Debug)]
pub(crate) struct Refusal {
    stage: &'static str,
    detail: String,
}

impl Refusal {
    fn at(stage: &'static str, detail: impl Into<String>) -> Self {
        Self { stage, detail: detail.into() }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "determinism runner refused at {}: {}", self.stage, self.detail)
    }
}

impl std::error::Error for Refusal {}

macro_rules! stage {
    ($stage:literal, $expr:expr) => {
        match $expr {
            Ok(v) => v,
            Err(e) => return Err(Refusal::at($stage, format!("{e}"))),
        }
    };
}

/// Everything the runner measured, in the units the report and the tests want.
#[derive(Debug)]
pub(crate) struct Artifacts {
    pub frames: u64,
    pub ticks: u64,
    pub frame_input_hash: ContentHash,
    pub simulation_hash: ContentHash,
    pub event_hash: ContentHash,
    pub pcm_hash: ContentHash,
    pub document_hash: ContentHash,
    /// What the loaded document actually holds.
    pub measured: SceneCounts,
    /// What `scene.frozen`'s manifest claimed. Equal by construction — the runner
    /// refuses otherwise, which is what stops a manifest from being decorative.
    pub claimed: SceneCounts,
    pub cadence_frames: u64,
    pub cadence_ticks: u64,
    pub ticks_per_frame: u32,
    pub audio_chunk_samples: u64,
    pub audio_sample_frames: u64,
    pub audio_cue_occurrences: usize,
    pub schedule_occurrences: usize,
    pub readback_slots: u32,
}

/// The manifest triple, read out of the frozen metadata bundle.
fn claimed_counts(manifest: &serde_json::Value) -> Result<SceneCounts, Refusal> {
    let read = |key: &str| -> Result<u32, Refusal> {
        manifest
            .get(key)
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| {
                Refusal::at(
                    "manifest",
                    format!(
                        "`{key}` is absent or not a u32 - the runner cannot check \
                             the manifest against the document without it"
                    ),
                )
            })
    };
    Ok(SceneCounts {
        nodes: read("node_count")?,
        tracks: read("track_count")?,
        events: read("event_count")?,
    })
}

/// Load `scene.frozen` and its sibling document, then prove the three artifacts
/// agree before anything is evaluated. Each refusal is a defect class the old
/// runner could not express: it discarded the ids and trusted the manifest.
fn load(
    scene_path: &Path,
) -> Result<(ProjectDocument, anim_core::SceneId, SceneCounts), Refusal> {
    let text = stage!("read scene", std::fs::read_to_string(scene_path));
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let mut lines = text.lines();
    let project_line = lines
        .next()
        .ok_or_else(|| Refusal::at("read scene", "missing project_id line 1"))?
        .to_string();
    let scene_line = lines
        .next()
        .ok_or_else(|| Refusal::at("read scene", "missing scene_id line 2"))?
        .to_string();
    let manifest_text: String = lines.collect::<Vec<_>>().join("\n");

    let project_id =
        stage!("parse project_id", project_line.parse::<anim_core::ProjectId>());
    let scene_id = stage!("parse scene_id", scene_line.parse::<anim_core::SceneId>());
    let manifest: serde_json::Value =
        stage!("parse manifest", serde_json::from_str(&manifest_text));
    let claimed = claimed_counts(&manifest)?;

    let dir = scene_path.parent().unwrap_or(Path::new("."));
    let doc_path: PathBuf = dir.join(PROJECT_FILE_NAME);
    // `load_document` is the production loader: it validates the document AND
    // gates on PROJECT_SCHEMA_VERSION, so a stale or malformed fixture is a
    // typed refusal here rather than a silently wrong hash downstream.
    let document = match anim_project::load_document(&doc_path) {
        Ok(d) => d,
        Err(e) => {
            return Err(Refusal::at(
                "load document",
                format!(
                    "{}: {e} - scene.frozen is the metadata bundle only; the runner \
                     evaluates the document beside it",
                    doc_path.display()
                ),
            ))
        }
    };

    if document.project_id != project_id {
        return Err(Refusal::at(
            "cross-check",
            format!(
                "scene.frozen names project {project_id} but {} names {}",
                doc_path.display(),
                document.project_id
            ),
        ));
    }
    let scene = document.scenes.get(&scene_id).ok_or_else(|| {
        Refusal::at(
            "cross-check",
            format!(
                "the loaded document contains none of the scene {scene_id} that \
                     scene.frozen names. An empty document is what \
                     `SceneContent::NotSynthesized` still produces (tests B/C/E); \
                     synthesizing their content is task #14, and quoting a \
                     determinism result over them is not possible until then."
            ),
        )
    })?;
    let measured = scene.counts();
    if measured != claimed {
        return Err(Refusal::at(
            "cross-check",
            format!(
                "the manifest claims {claimed:?} and the document holds {measured:?} \
                     - either the manifest is a target (then tools/\
                     scene_content_waivers.txt must carry the row and the runner cannot \
                     evaluate this scene) or the two artifacts have drifted"
            ),
        ));
    }
    Ok((document, scene_id, measured))
}

fn cues_for_range(
    schedule: &anim_sim::TickSchedule,
    document: &ProjectDocument,
    scene_id: anim_core::SceneId,
    frames: u64,
) -> Result<Vec<AudioCue>, Refusal> {
    let end = i64::try_from(frames)
        .map_err(|e| Refusal::at("cues", format!("frames out of i64 range: {e}")))?;
    Ok(stage!("cues", schedule.audio_cues_before(document, scene_id, end)))
}

fn kind_tag(kind: EventKind) -> u8 {
    match kind {
        EventKind::Spawn => 0,
        EventKind::Cue => 1,
        EventKind::Note => 2,
    }
}

fn fold_payload(h: &mut blake3::Hasher, payload: &anim_sim::events::EventPayload) {
    use anim_sim::events::EventPayload as P;
    match payload {
        P::Spawn { emitter } => {
            h.update(&[0u8]);
            h.update(emitter.0.as_bytes());
        }
        P::Cue { cue_id } => {
            h.update(&[1u8]);
            h.update(&cue_id.to_le_bytes());
        }
        P::Note { text_hash } => {
            h.update(&[2u8]);
            h.update(text_hash);
        }
        P::ContactSpawn { emitter, prop, local_point_bits } => {
            h.update(&[3u8]);
            h.update(emitter.0.as_bytes());
            h.update(&[u8::from(prop.is_some())]);
            if let Some(prop) = prop {
                h.update(prop.as_bytes());
            }
            for point in local_point_bits {
                h.update(&point.to_le_bytes());
            }
        }
    }
}

/// Run the whole §20.7 pass and return the artifacts. Pure: the caller owns the
/// report file, the clock and the RSS reading.
pub(crate) fn run(
    scene_path: &Path,
    frames: u64,
    cadence_frames: u64,
    audio_chunk_samples: u64,
    readback_slots: u32,
) -> Result<Artifacts, Refusal> {
    if frames == 0 {
        return Err(Refusal::at("input", "frames must be nonzero"));
    }
    if audio_chunk_samples == 0 {
        return Err(Refusal::at(
            "input",
            "--audio-chunk must be nonzero (it is a real \
                                        input to the mix loop now)",
        ));
    }
    if readback_slots == 0 {
        return Err(Refusal::at("input", "--readback-slots must be nonzero"));
    }
    let (document, scene_id, measured) = load(scene_path)?;
    let claimed = measured;
    let document_hash = stage!("document hash", anim_project::document_hash(&document));
    let ticks_per_frame = document.simulation.ticks_per_frame;
    let tpf = u64::from(ticks_per_frame);
    let ticks = stage!("tick count", tpf.checked_mul(frames).ok_or("tick overflow"));
    let cadence_ticks = cadence_frames.saturating_mul(tpf);

    // ---- frame_input_hash: document identity + each frame's exact start time.
    let mut fi = blake3::Hasher::new();
    fi.update(b"anim_headless/determinism_frame_input_v1");
    fi.update(&document_hash.0);
    fi.update(scene_id.0.as_bytes());
    for frame in 0..i64::try_from(frames).unwrap_or(i64::MAX) {
        fi.update(&frame.to_le_bytes());
        let position = stage!("frame position", FramePos::new(frame, Rational::zero()));
        let start = stage!("frame time", document.frame_rate.time_of(position));
        fi.update(&start.num().to_le_bytes());
        fi.update(&start.den().to_le_bytes());
    }

    // ---- simulation_hash: every tick of the engine's own stepper.
    let mut context = stage!(
        "sim context",
        SimulationContext::build(document.clone(), scene_id, cadence_ticks, 8)
    );
    let schedule = context.schedule.clone();
    let mut state = stage!("sim initial", context.initial());
    let mut sim = blake3::Hasher::new();
    sim.update(b"anim_headless/determinism_simulation_v1");
    sim.update(&state.tick.0.to_le_bytes());
    sim.update(&stage!("sim state hash", state.canonical_hash()).0);
    for _ in 0..ticks {
        stage!("sim step", step_once(&mut state, &schedule, &mut context));
        sim.update(&state.tick.0.to_le_bytes());
        sim.update(&stage!("sim state hash", state.canonical_hash()).0);
    }

    // ---- event_hash: the sim's canonical schedule, then the scene's per-frame
    //      occurrence digest (two canonicalizations of the same authored data).
    let mut ev = blake3::Hasher::new();
    ev.update(b"anim_headless/determinism_event_v1");
    for scheduled in &schedule.events {
        ev.update(&scheduled.tick.0.to_le_bytes());
        ev.update(&scheduled.priority.to_le_bytes());
        ev.update(scheduled.source.0.as_bytes());
        ev.update(&scheduled.local_seq.to_le_bytes());
        ev.update(scheduled.occurrence_id.0.as_bytes());
        ev.update(&[kind_tag(scheduled.kind)]);
        fold_payload(&mut ev, &scheduled.payload);
    }
    for frame in 0..i64::try_from(frames).unwrap_or(i64::MAX) {
        let frame_events =
            stage!("scene events", events_for_frame(&document, scene_id, frame));
        ev.update(&stage!("events hash", events_hash(&frame_events)).0);
    }

    // ---- pcm_hash: the offline mixer, driven chunk by chunk.
    let cues = cues_for_range(&schedule, &document, scene_id, frames)?;
    let cue_count = cues.len();
    let base =
        stage!("evaluate frame 0", SceneEvaluator::evaluate_frame(&document, scene_id, 0));
    let mut aggregate: SceneSnapshot = (*base).clone();
    aggregate.audio_cues = cues.into();
    let store = AssetStore::new(scene_path.parent().unwrap_or(Path::new(".")));
    let resolver = AssetResolver::new(&store, &document.assets);
    let range = stage!(
        "frame range",
        FrameRange::new(0, i64::try_from(frames).unwrap_or(i64::MAX))
    );
    let mut spec = OfflineAudioSpec::new(range, document.frame_rate);
    spec.chunk_samples = u32::try_from(audio_chunk_samples)
        .map_err(|e| Refusal::at("input", format!("--audio-chunk exceeds u32: {e}")))?;
    let plan = stage!("compile plan", compile_plan(&aggregate, &resolver, &spec));
    let samples = stage!("sample range", spec.sample_range());
    let source =
        stage!("load mix assets", anim_audio::offline::load_mix_assets(&plan, &resolver));
    let mut pcm = blake3::Hasher::new();
    pcm.update(b"anim_headless/determinism_pcm_v1");
    let mut offset: u64 = 0;
    while offset < samples.len {
        let window = (samples.len - offset).min(u64::from(spec.chunk_samples));
        let mut buffer = vec![0i16; usize::try_from(window * 2).unwrap_or(usize::MAX)];
        let written = stage!(
            "mix",
            mix_range(
                &plan,
                &source,
                SampleRange::new(SampleOffset(samples.start.0 + offset), window),
                &mut buffer,
            )
        );
        if written != window {
            return Err(Refusal::at(
                "mix",
                format!(
                    "mix_range reported {written} sample frames for a {window}-frame \
                         window - the chunk loop would lose or duplicate audio"
                ),
            ));
        }
        for sample in &buffer {
            pcm.update(&sample.to_le_bytes());
        }
        offset += window;
    }

    Ok(Artifacts {
        frames,
        ticks,
        frame_input_hash: ContentHash(*fi.finalize().as_bytes()),
        simulation_hash: ContentHash(*sim.finalize().as_bytes()),
        event_hash: ContentHash(*ev.finalize().as_bytes()),
        pcm_hash: ContentHash(*pcm.finalize().as_bytes()),
        document_hash,
        measured,
        claimed,
        cadence_frames,
        cadence_ticks,
        ticks_per_frame,
        audio_chunk_samples: u64::from(spec.chunk_samples),
        audio_sample_frames: samples.len,
        audio_cue_occurrences: cue_count,
        schedule_occurrences: schedule.events.len(),
        readback_slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_test_support::scenes::{build, TestSceneId};

    /// Write the fixture pair the runner expects, using the production helper so
    /// the test cannot pass on a format the builder no longer emits.
    fn fixture(dir: &Path, scene: TestSceneId) -> PathBuf {
        anim_test_support::determinism::frozen_scene_path(dir, scene)
            .expect("frozen scene + document written")
    }

    fn run_at(
        scene_path: &Path,
        frames: u64,
        cadence: u64,
        chunk: u64,
        slots: u32,
    ) -> Artifacts {
        run(scene_path, frames, cadence, chunk, slots).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn a_synthesized_scene_runs_and_reports_what_it_measured() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scene = fixture(dir.path(), TestSceneId::TestA);
        let a = run_at(&scene, 24, 120, 1024, 4);
        assert_eq!(a.frames, 24);
        assert_eq!(a.ticks, 24 * u64::from(a.ticks_per_frame));
        assert_eq!(a.measured, a.claimed, "the runner refuses otherwise");
        assert_eq!(a.measured.nodes, 4, "test_a is one 4-joint character");
        assert_eq!(a.measured.events, 2);
        assert!(a.audio_sample_frames > 0, "the mixer produced a real range");
        for hash in [a.frame_input_hash, a.simulation_hash, a.event_hash, a.pcm_hash] {
            assert_eq!(hash.full_hex().len(), 64);
        }
    }

    /// THE CLAIM #12 EXISTS TO MAKE: two runs of the same scene agree, and they
    /// agree ACROSS the tunables the spec says must not matter.
    #[test]
    fn two_runs_agree_across_every_supplied_tunable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scene = fixture(dir.path(), TestSceneId::TestA);
        let base = run_at(&scene, 24, 120, 1024, 4);
        let again = run_at(&scene, 24, 120, 1024, 4);
        let variant = run_at(&scene, 24, 247, 576, 5);
        let variant_cadence_ticks = variant.cadence_ticks;
        for other in [again, variant] {
            assert_eq!(base.frame_input_hash, other.frame_input_hash);
            assert_eq!(base.simulation_hash, other.simulation_hash);
            assert_eq!(base.event_hash, other.event_hash);
            assert_eq!(
                base.pcm_hash, other.pcm_hash,
                "the mixed bytes moved with the \
                     chunk size - mix_range is not chunk-invariant"
            );
        }
        assert_ne!(
            base.cadence_ticks, variant_cadence_ticks,
            "the variant did not vary \
                 what it claims to vary, so this test proved nothing"
        );
    }

    /// Sensitivity: content moves the artifacts. This is the assertion the old
    /// runner could not pass, and the reason 4/4/2 vs 8/8/6 used to be invisible.
    #[test]
    fn different_content_produces_different_hashes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = fixture(&dir.path().join("a"), TestSceneId::TestA);
        let d = fixture(&dir.path().join("d"), TestSceneId::TestD);
        let ra = run_at(&a, 24, 120, 1024, 4);
        let rd = run_at(&d, 24, 120, 1024, 4);
        assert_eq!(ra.measured.nodes, 4);
        assert_eq!(rd.measured.nodes, 8, "test_d is two characters");
        assert_ne!(
            ra.frame_input_hash, rd.frame_input_hash,
            "the document is not an \
                 input to frame_input_hash"
        );
        assert_ne!(
            ra.simulation_hash, rd.simulation_hash,
            "sim state does not depend on \
                 the scene it stepped"
        );
        assert_ne!(ra.event_hash, rd.event_hash, "6 events and 2 events hashed alike");
    }

    #[test]
    fn hands_prop_and_cinematic_scenes_replay_at_different_checkpoint_cadences() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (scene_id, frames) in
            [(TestSceneId::TestB, 72), (TestSceneId::TestC, 64), (TestSceneId::TestE, 240)]
        {
            let scene =
                anim_test_support::determinism::frozen_scene_path(dir.path(), scene_id)
                    .unwrap();
            let first = run(&scene, frames, 10, 1024, 4).unwrap();
            let second = run(&scene, frames, 29, 3072, 4).unwrap();
            assert_eq!(first.simulation_hash, second.simulation_hash, "{scene_id:?}");
            assert_eq!(first.event_hash, second.event_hash, "{scene_id:?}");
            assert_eq!(first.pcm_hash, second.pcm_hash, "{scene_id:?}");
            assert_eq!(first.frame_input_hash, second.frame_input_hash, "{scene_id:?}");
        }
    }

    #[test]
    fn prop_grip_and_tip_trail_reproduce_after_backward_seek() {
        let bundle = build(TestSceneId::TestC);
        let scene = &bundle.document.scenes[&bundle.scene_id];
        let node =
            |name: &str| *scene.nodes.iter().find(|(_, data)| data.name == name).unwrap().0;
        use anim_sim::clock::SimTick;

        let grip = node("hand grip socket");
        let prop = node("practice prop");
        let tip = node("prop tip emitter");
        for frame in [8, 24, 32, 48] {
            let snapshot = anim_scene::SceneEvaluator::evaluate_frame(
                &bundle.document,
                bundle.scene_id,
                frame,
            )
            .unwrap();
            let world =
                |id| snapshot.nodes.iter().find(|n| n.id == id).unwrap().world_transform;
            let grip_pose = world(grip);
            let prop_pose = world(prop);
            for axis in 0..2 {
                let painted_grip = prop_pose[axis][2] - 0.203125 * prop_pose[axis][0];
                assert!((painted_grip - grip_pose[axis][2]).abs() < 1e-12, "frame {frame}");
            }
        }
        let tip_frame = anim_scene::SceneEvaluator::evaluate_frame(
            &bundle.document,
            bundle.scene_id,
            24,
        )
        .unwrap();
        assert_eq!(tip_frame.events.len(), 1);
        assert_eq!(tip_frame.events[0].source_id, tip);
        let tip_world =
            tip_frame.nodes.iter().find(|n| n.id == tip).unwrap().world_transform;

        let mut context =
            SimulationContext::build(bundle.document, bundle.scene_id, 4, 32).unwrap();
        let first = anim_sim::seek(&mut context, SimTick(25), None).unwrap();
        assert_eq!(first.particles.len(), 1);
        let position = first.particles[0].position;
        assert_eq!(position[0], tip_world[0][2] as f32);
        assert_eq!(position[1], tip_world[1][2] as f32);
        let after = anim_sim::seek(&mut context, SimTick(49), None).unwrap();
        assert!(after.particles.is_empty());
        let replay = anim_sim::seek(&mut context, SimTick(25), None).unwrap();
        assert_eq!(first.canonical_hash().unwrap(), replay.canonical_hash().unwrap());
    }

    /// A manifest that disagrees with its document is a refusal, not an input that
    /// gets ignored. This is the check the old runner documented and skipped.
    #[test]
    fn a_manifest_that_disagrees_with_the_document_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scene = fixture(dir.path(), TestSceneId::TestA);
        let text = std::fs::read_to_string(&scene).expect("read frozen");
        let planted = text.replace("\"node_count\": 4", "\"node_count\": 5");
        assert_ne!(planted, text, "the plant did not apply - this test proves nothing");
        std::fs::write(&scene, planted).expect("write planted manifest");
        let err = run(&scene, 8, 120, 1024, 4).expect_err("a lying manifest must refuse");
        assert_eq!(err.stage, "cross-check");
        assert!(
            err.detail.contains("nodes: 5"),
            "refusal does not quote both triples: {err}"
        );
    }

    #[test]
    fn a_missing_document_is_a_typed_refusal_that_names_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scene = fixture(dir.path(), TestSceneId::TestA);
        std::fs::remove_file(
            dir.path().join(TestSceneId::TestA.dir_name()).join(PROJECT_FILE_NAME),
        )
        .expect("remove document");
        let err = run(&scene, 8, 120, 1024, 4).expect_err("no document must refuse");
        assert_eq!(err.stage, "load document");
        assert!(err.detail.contains(PROJECT_FILE_NAME), "{err}");
    }

    /// The range-wide cue set must be the evaluator's own rule, not a second one
    /// that happens to agree today. Union of per-frame snapshots == this fn.
    #[test]
    fn cue_aggregation_reproduces_the_evaluator() {
        let document = build(TestSceneId::TestD).document;
        let scene_id = build(TestSceneId::TestD).scene_id;
        let mut union: Vec<AudioCue> = Vec::new();
        for frame in 0..144i64 {
            let snapshot = SceneEvaluator::evaluate_frame(&document, scene_id, frame)
                .expect("evaluate");
            union.extend(snapshot.audio_cues.iter().cloned());
        }
        union.sort_by(|a, b| a.at.cmp(&b.at).then(a.occurrence.cmp(&b.occurrence)));
        let context =
            SimulationContext::build(document.clone(), scene_id, 0, 0).expect("context");
        let aggregated =
            cues_for_range(&context.schedule, &document, scene_id, 144).expect("cues");
        assert_eq!(
            aggregated, union,
            "the runner's cue aggregation diverged from the evaluator's frame-ownership \
             rule - fix this file to follow evaluator.rs, do not adjust the test"
        );
    }

    #[test]
    fn zero_valued_tunables_are_refused_before_any_work_happens() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scene = fixture(dir.path(), TestSceneId::TestA);
        for (frames, chunk, slots, stage) in
            [(0, 1024, 4, "input"), (8, 0, 4, "input"), (8, 1024, 0, "input")]
        {
            let err = run(&scene, frames, 120, chunk, slots).expect_err("must refuse");
            assert_eq!(err.stage, stage, "{frames}/{chunk}/{slots}: {err}");
        }
    }
}
