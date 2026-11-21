//! Fresh-process determinism gate via CARGO_BIN_EXE_anim_headless
//! (spec §20.7: two independent processes over the same frozen scene must agree
//! exactly on all artifact hashes and frame counts).
//!
//! These tests drive the BINARY, not the library, so they cover the CLI parsing,
//! the frozen-fixture format and the report schema the release gate reads —
//! everything `crates/anim_headless/src/determinism.rs`'s own unit tests sit
//! behind.
//!
//! Rewritten 2026-11-18 for task #12 (ADR-0023 §9). Before that, the file
//! carried `characterization_the_determinism_hashes_ignore_scene_content_entirely`,
//! which pinned the runner's blindness (4 nodes vs 400 hashed identically) and
//! existed so nobody could quote "determinism verified over the frozen scene" as
//! evidence about scene behaviour. The runner now loads `project.anim.json`,
//! steps `anim_sim` and mixes through `anim_audio`, so that test is deleted and
//! its replacement is the opposite claim: `different_scenes_produce_different_hashes`.
//! Every hash in this file moved on 2026-11-18; the user approved that
//! re-baseline, and `the_pinned_digest_is_the_current_engine_output` records it.

use anim_assets::hash::ContentHash;
use anim_test_support::determinism::frozen_scene_path;
use anim_test_support::scenes::TestSceneId;
use std::path::Path;
use std::process::Command;

/// The report schema, including the `engine` echo added by task #12.
#[derive(serde::Deserialize, Debug, PartialEq)]
struct DeterminismReport {
    frames: u64,
    frame_input_hash: String,
    pcm_hash: String,
    simulation_hash: String,
    event_hash: String,
    peak_rss_bytes: u64,
    engine: EngineEcho,
}

/// What the runner says it actually consumed. Pinned because these numbers, not
/// the hashes, are what make a green comparison mean something: a run over an
/// empty scene and a run over a character look identical otherwise.
#[derive(serde::Deserialize, Debug, PartialEq)]
struct EngineEcho {
    document_hash: String,
    ticks: u64,
    ticks_per_frame: u32,
    cadence_ticks: u64,
    schedule_occurrences: usize,
    audio_sample_frames: u64,
    measured_nodes: u32,
    measured_tracks: u32,
    measured_events: u32,
    readback_slots: u32,
    readback_exercised: bool,
}

fn runner() -> String {
    std::env::var("CARGO_BIN_EXE_anim_headless")
        .expect("CARGO_BIN_EXE_anim_headless not set; test must run via cargo test")
        .to_string()
}

/// One runner invocation. Returns the exit status plus the parsed report; a
/// nonzero status is a caller's expectation, not a panic, because the refusal
/// tests below assert on it.
fn invoke(
    scene: &Path,
    out: &Path,
    frames: u64,
    cadence: u64,
    audio_chunk: u64,
    readback_slots: u32,
) -> Result<DeterminismReport, String> {
    std::fs::create_dir_all(out).expect("mkdir out");
    let output = Command::new(runner())
        .arg("determinism")
        .arg("--scene")
        .arg(scene)
        .arg("--frames")
        .arg(frames.to_string())
        .arg("--cadence")
        .arg(cadence.to_string())
        .arg("--audio-chunk")
        .arg(audio_chunk.to_string())
        .arg("--readback-slots")
        .arg(readback_slots.to_string())
        .arg("--out")
        .arg(out)
        .output()
        .expect("spawn runner");
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let text = std::fs::read_to_string(out.join("report.json"))
        .unwrap_or_else(|e| panic!("exited 0 but no report.json: {e}"));
    // The turbofish is load-bearing: without it `from_str` infers this
    // function's OWN return type (`Result<DeterminismReport, String>`) and
    // serde then wants an `"Ok"`/`"Err"` envelope, which is exactly the
    // "unknown variant `cadence`" red this test produced on its first run.
    let report: DeterminismReport = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("report.json parses: {e}\n{text}"));
    Ok(report)
}

fn must_run(
    scene: &Path,
    out: &Path,
    frames: u64,
    cadence: u64,
    chunk: u64,
    slots: u32,
) -> DeterminismReport {
    invoke(scene, out, frames, cadence, chunk, slots)
        .unwrap_or_else(|err| panic!("runner refused a valid scene: {err}"))
}

#[test]
fn determinism_two_fresh_processes_agree() {
    let temp = tempfile::tempdir().expect("tempdir");
    let scene = frozen_scene_path(temp.path(), TestSceneId::TestA).expect("fixture");

    let a = must_run(&scene, &temp.path().join("run_a"), 96, 120, 1024, 4);
    let b = must_run(&scene, &temp.path().join("run_b"), 96, 120, 1024, 4);

    assert_eq!(a.frames, b.frames, "frame count differs");
    assert_eq!(a.frame_input_hash, b.frame_input_hash, "frame_input_hash differs");
    assert_eq!(a.pcm_hash, b.pcm_hash, "pcm_hash differs (must be exact per §20.6)");
    assert_eq!(a.simulation_hash, b.simulation_hash, "simulation_hash differs");
    assert_eq!(a.event_hash, b.event_hash, "event_hash differs");
    assert_eq!(a.engine, b.engine, "what the runner consumed differs between runs");
    // peak RSS is a measurement of a process, not of the engine; it may move.
    let ratio = (a.peak_rss_bytes.max(b.peak_rss_bytes) as f64)
        / (a.peak_rss_bytes.min(b.peak_rss_bytes).max(1) as f64);
    assert!(
        ratio < 1.5,
        "peak RSS differs by >50%: a={} b={}",
        a.peak_rss_bytes,
        b.peak_rss_bytes
    );

    for hash in [
        &a.frame_input_hash,
        &a.pcm_hash,
        &a.simulation_hash,
        &a.event_hash,
        &a.engine.document_hash,
    ] {
        assert_eq!(hash.len(), 64, "hash must be 64 hex chars: {hash}");
        ContentHash::parse(hash).expect("valid blake3 hex");
    }

    // The echo is the part that says WHAT was run. test_a is one 4-joint
    // character with 2 authored events over 96 frames.
    assert_eq!(
        (a.engine.measured_nodes, a.engine.measured_tracks, a.engine.measured_events),
        (4, 4, 2),
        "the runner evaluated a different scene than the manifest describes"
    );
    assert_eq!(a.engine.ticks, 96 * u64::from(a.engine.ticks_per_frame));
    assert_eq!(a.engine.cadence_ticks, 120 * u64::from(a.engine.ticks_per_frame));
    assert_eq!(a.engine.schedule_occurrences, 4, "2 events x 2 occurrence times each");
    assert!(a.engine.audio_sample_frames > 0, "the mixer produced no samples");
    assert_eq!(a.engine.readback_slots, 4);
    assert!(
        !a.engine.readback_exercised,
        "readback is reported as exercised - this runner folds no GPU artifact, so \
         re-read ADR-0026 before believing the §20.7 slot-equivalence claim"
    );
}

/// Cadence- and chunk-equivalence variant (§20.7): different cadence and audio
/// chunk size must produce IDENTICAL hashes. This is the claim that was structural
/// before #12, because nothing read the parameters.
///
/// The slot count rides along in this variant but must NOT be read as proving
/// slot-equivalence: nothing in this runner consumes it, so identical hashes here
/// are what an ignored input always produces. Slot-equivalence is a claim about the
/// export path and is asserted there - the ring capacity is a live `ExportSettings`
/// field, echoed in `ExportReport`, byte-invariant across 1/3/8 and refused at 0
/// (ADR-0026). The `readback_exercised: false` assertion in the report test is what
/// stops this test from quietly upgrading itself into evidence it does not hold.
#[test]
fn determinism_cadence_variant_produces_identical_hashes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let scene = frozen_scene_path(temp.path(), TestSceneId::TestA).expect("fixture");

    let base = must_run(&scene, &temp.path().join("base"), 96, 120, 1024, 4);
    let variant = must_run(&scene, &temp.path().join("variant"), 96, 247, 576, 5);

    assert_eq!(base.frame_input_hash, variant.frame_input_hash);
    assert_eq!(base.pcm_hash, variant.pcm_hash);
    assert_eq!(base.simulation_hash, variant.simulation_hash);
    assert_eq!(base.event_hash, variant.event_hash);
    assert_ne!(
        base.engine.cadence_ticks, variant.engine.cadence_ticks,
        "the variant did not change the cadence it claims to have changed, so the \
         equality assertions above proved nothing"
    );
    assert_ne!(
        base.engine.readback_slots, variant.engine.readback_slots,
        "the variant did not change the slot count either"
    );
}

/// THE INVERSE OF THE DELETED CHARACTERIZATION TEST. Two scenes that differ only
/// in authored content must now hash differently, on every artifact.
#[test]
fn different_scenes_produce_different_hashes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let a =
        frozen_scene_path(&temp.path().join("a"), TestSceneId::TestA).expect("fixture a");
    let d =
        frozen_scene_path(&temp.path().join("d"), TestSceneId::TestD).expect("fixture d");

    let ra = must_run(&a, &temp.path().join("ra"), 96, 120, 1024, 4);
    let rd = must_run(&d, &temp.path().join("rd"), 96, 120, 1024, 4);

    assert_eq!((ra.engine.measured_nodes, ra.engine.measured_events), (4, 2));
    assert_eq!((rd.engine.measured_nodes, rd.engine.measured_events), (8, 6));
    for (field, x, y) in [
        ("frame_input_hash", &ra.frame_input_hash, &rd.frame_input_hash),
        ("simulation_hash", &ra.simulation_hash, &rd.simulation_hash),
        ("event_hash", &ra.event_hash, &rd.event_hash),
        ("document_hash", &ra.engine.document_hash, &rd.engine.document_hash),
    ] {
        assert_ne!(
            x, y,
            "{field} is identical for two different scenes - the runner is \
                 blind to scene content again, which is the defect ADR-0023 §9 closed"
        );
    }
    // pcm_hash is NOT asserted to differ: the acceptance events carry no audio
    // asset, so both plans are empty and the mixed output is exact-length silence
    // for both. That is a fact about the fixtures (see the module header of
    // src/determinism.rs), and asserting otherwise would be asserting a fiction.
    assert_eq!(
        ra.pcm_hash, rd.pcm_hash,
        "silent plans started to differ by scene - either an asset entered the \
         acceptance fixtures or the mixer gained a scene dependency it should not have"
    );
}

/// A frozen scene without its document is a refusal, not a zero-content run.
#[test]
fn a_scene_without_its_document_is_refused() {
    let temp = tempfile::tempdir().expect("tempdir");
    let scene = frozen_scene_path(temp.path(), TestSceneId::TestA).expect("fixture");
    std::fs::remove_file(temp.path().join("test_a").join("project.anim.json"))
        .expect("remove doc");

    let err = invoke(&scene, &temp.path().join("out"), 8, 120, 1024, 4)
        .expect_err("a scene with no document must not produce hashes");
    assert!(
        err.contains("project.anim.json"),
        "refusal does not name the missing artifact: {err}"
    );
}

/// A document with none of the declared scene content must be refused.
#[test]
fn a_scene_with_no_content_in_its_document_is_refused() {
    let temp = tempfile::tempdir().expect("tempdir");
    let scene = frozen_scene_path(temp.path(), TestSceneId::TestB).expect("fixture");
    let path = scene.with_file_name("project.anim.json");
    let mut doc = anim_project::load_document(&path).unwrap();
    doc.face = Default::default();
    doc.scenes.clear();
    std::fs::write(path, anim_project::canonical_json(&doc).unwrap()).unwrap();
    let err = invoke(&scene, &temp.path().join("out"), 8, 120, 1024, 4)
        .expect_err("empty document must be refused");
    assert!(
        err.contains("#14") || err.contains("NotSynthesized"),
        "the refusal should say where the debt is tracked: {err}"
    );
}

/// A lying manifest is refused. This is what stops `node_count` from being a
/// comment that happens to live in a JSON file.
#[test]
fn a_manifest_that_disagrees_with_the_document_is_refused() {
    let temp = tempfile::tempdir().expect("tempdir");
    let scene = frozen_scene_path(temp.path(), TestSceneId::TestA).expect("fixture");
    let text = std::fs::read_to_string(&scene).expect("read frozen");
    let planted = text.replace("\"node_count\": 4", "\"node_count\": 6");
    assert_ne!(planted, text, "the plant did not apply - this test proves nothing");
    std::fs::write(&scene, planted).expect("write planted");

    let err = invoke(&scene, &temp.path().join("out"), 8, 120, 1024, 4)
        .expect_err("a manifest that lies must be refused");
    assert!(
        err.contains("nodes: 6") && err.contains("nodes: 4"),
        "the refusal must quote \
             both triples so the reader can see which side moved: {err}"
    );
}

/// THE SPEC §20.7 ALGORITHM ITSELF, end to end.
///
/// `anim_test_support::determinism::run_determinism` IS the spec's gate
/// algorithm — two fresh processes, exact agreement, then the equivalence
/// variant with different cadence/chunk/slots. Until task #12 it had exactly one
/// caller in the repository (its own zero-frames guard) and its reader expected a
/// report shape the runner never wrote, so the algorithm had never once run
/// against a real child. This test integrates them, and doing so surfaced two
/// further defects recorded in ADR-0023 §9: the reader's schema drift, and
/// `compare_runs` comparing `Environment` by value including `recorded_at`
/// (wall-clock milliseconds), which no two real processes can ever satisfy.
#[test]
fn the_spec_207_algorithm_runs_against_the_real_binary() {
    use anim_test_support::determinism::{run_determinism, RunConfig};
    let temp = tempfile::tempdir().expect("tempdir");
    let scene = frozen_scene_path(temp.path(), TestSceneId::TestA).expect("fixture");
    let cfg = RunConfig {
        checkpoint_cadence_frames: 120,
        audio_chunk_size_samples: 1024,
        readback_slot_count: 4,
        runner_exe: std::path::PathBuf::from(runner()),
        artifacts_dir: temp.path().join("gate"),
    };
    let report = run_determinism(&scene, 24, &cfg).unwrap_or_else(|e| {
        panic!("the §20.7 algorithm failed against the real runner: {e}")
    });

    assert_eq!(report.frames, 24);
    for hash in [
        &report.frame_input_hash,
        &report.simulation_hash,
        &report.event_hash,
        &report.pcm_hash,
    ] {
        assert_ne!(
            *hash,
            ContentHash([0u8; 32]),
            "a zero placeholder came back through \
                 the real harness - the child wrote nothing and the parent believed it"
        );
    }
    // §20.11: every artifact stays on disk for review, including the variant's.
    for dir in ["run_a", "run_b", "variant_cadence"] {
        let kept = temp.path().join("gate").join(dir).join("report.json");
        assert!(
            kept.exists(),
            "{} missing - the gate algorithm did not retain the \
                 artifacts it compared",
            kept.display()
        );
    }

    // NON-VACUITY: the same call must fail when the child cannot run at all.
    let broken = RunConfig {
        runner_exe: std::path::PathBuf::from("definitely-not-a-binary"),
        ..cfg
    };
    let err = run_determinism(&scene, 24, &broken)
        .expect_err("a missing runner must propagate as a typed failure");
    assert!(
        matches!(err, anim_test_support::TestError::Process(_)),
        "expected TestError::Process, got {err:?}"
    );
}

///
/// These four hashes are the output of the real pipeline over
/// `benchmarks/scenes/test_a` (1 character, 4 joints, 2 events, 96 frames). They
/// were re-baselined on 2026-11-18 when task #12 landed, because the previous
/// values were digests of `frame * golden-ratio constants` and no mapping between
/// the old and new numbers exists; the user approved that re-baseline explicitly
/// (ADR-0010 territory: a pinned digest is only ever moved with approval).
///
/// A failure here is NOT automatically a regression to fix: it means engine
/// behaviour on the pinned stack changed. Read the diff, decide whether the change
/// is intended, and re-pin with the user's approval — never by editing this line.
#[test]
fn the_pinned_digest_is_the_current_engine_output() {
    const PINNED_TEST_A_96: (&str, &str, &str, &str) = (
        // frame_input_hash — canonical document bytes + document hash + each
        // frame's exact rational start time.
        "596a65520dc557e9707300ff911a61126635a165518d778a697c12d7332c238b",
        // simulation_hash — SimState::canonical_hash() folded over all 96 ticks.
        "17b5e488335864cc1a5a1c6f96f1e580a8181015590fc49b04f760c2d16dd0b0",
        // event_hash — TickSchedule occurrence sequence + per-frame events_hash.
        "35868bb2d73105037fe151d25d3ea26d6ae813ecb575628bbfceaf242682dccc",
        // pcm_hash — anim_audio mix over the measured 192,000 sample frames
        // (96 frames × 48 kHz ÷ 24 fps) in 1024-sample chunks.
        "1233934aa61279082a75699f24f76111974a6695051399330bdf670bbcf14e98",
    );
    /// The document identity the four hashes above were taken over, recorded
    /// separately so a moved digest can be read as "the fixture changed" or
    /// "the engine changed" instead of both at once.
    const PINNED_TEST_A_DOCUMENT: &str =
        "56b867728e31809b83a8a35dd58f9f50ddbf54b665895693b35a287ed162c03f";
    // A placeholder that passes is worse than no pin at all: it would bless
    // whatever the engine emits. Reject the all-zeros stand-in specifically
    // (NOT "contains no zero digit" — real digests are full of them, and that
    // is exactly what this guard got wrong on its first run).
    const ALL_ZEROS: &str =
        "0000000000000000000000000000000000000000000000000000000000000000";
    for (name, value) in [
        ("frame_input", PINNED_TEST_A_96.0),
        ("simulation", PINNED_TEST_A_96.1),
        ("event", PINNED_TEST_A_96.2),
        ("pcm", PINNED_TEST_A_96.3),
        ("document", PINNED_TEST_A_DOCUMENT),
    ] {
        assert_ne!(
            value, ALL_ZEROS,
            "the {name} pin is still the all-zeros placeholder - fill it from a measured \
             run and say so in ADR-0023 §9, do not let a placeholder become the baseline"
        );
    }
    let temp = tempfile::tempdir().expect("tempdir");
    let scene = frozen_scene_path(temp.path(), TestSceneId::TestA).expect("fixture");
    let report = must_run(&scene, &temp.path().join("pinned"), 96, 120, 1024, 4);
    assert_eq!(
        report.engine.document_hash.as_str(),
        PINNED_TEST_A_DOCUMENT,
        "the document itself moved, so every hash below would move with it - this is a \
         fixture change, not an engine change, and the two are separated deliberately"
    );
    let got = (
        report.frame_input_hash.as_str(),
        report.simulation_hash.as_str(),
        report.event_hash.as_str(),
        report.pcm_hash.as_str(),
    );
    assert_eq!(
        got, PINNED_TEST_A_96,
        "the §20.7 digest moved (frame_input / simulation / event / pcm). This is NOT \
         automatically a regression to fix: read which one moved and why, then re-pin \
         with the user's approval per ADR-0010."
    );
}
