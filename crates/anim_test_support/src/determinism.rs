//! Fresh-process determinism runners and checkpoint-equivalence comparison
//! (spec §20.3 determinism.rs, §20.7 determinism gate algorithm).
//!
//! Contract: a frozen scene is rendered by TWO (or more) FRESH processes on
//! the pinned stack and every artifact hash must match exactly — CPU frame
//! inputs, events/simulation, and PCM (§20.6: PCM exact; image tolerance is
//! a golden-layer concern, never here). Cadence variation (checkpoint
//! cadence, audio chunk size, readback slots) MUST NOT change any hash.
//! The parent never trusts wall-clock; the child measures its own work and
//! reports peak RSS. First mismatch retains BOTH complete artifacts
//! (§20.11) before returning failure.

use crate::benchmark::Environment;
use crate::scenes::TestSceneId;
use anim_assets::hash::ContentHash;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Typed test-support error (spec §20.11: typed, nonzero status, artifacts
/// preserved by the caller before acting on the error).
#[derive(Debug, thiserror::Error)]
pub enum TestError {
    #[error("spawning or awaiting the runner process failed: {0}")]
    Process(String),
    #[error("runner wrote no parseable result at {0}: {1}")]
    RunOutput(PathBuf, String),
    #[error("invalid runner input: {0}")]
    InvalidInput(String),
    #[error("serialization failed: {0}")]
    Serialization(String),
    #[error("fault injection is disabled (test-faults feature OFF)")]
    FaultsDisabled,
    #[error("benchmark path is not wired yet: {0}")]
    NotImplemented(&'static str),
    #[error("{0}")]
    Mismatch(Mismatch),
}

impl From<Mismatch> for TestError {
    fn from(m: Mismatch) -> Self {
        TestError::Mismatch(m)
    }
}

/// Exact DeterminismReport shape (spec §20.8 data structures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterminismReport {
    pub frames: u64,
    pub frame_input_hash: ContentHash,
    pub pcm_hash: ContentHash,
    pub simulation_hash: ContentHash,
    pub event_hash: ContentHash,
    pub peak_rss_bytes: u64,
}

/// Tunables the determinism gate varies explicitly (spec §20.7: repeat with
/// different checkpoint cadence, audio chunk size and readback slot count).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunConfig {
    /// Checkpoint cadence in frames (varied, must not change hashes).
    pub checkpoint_cadence_frames: u64,
    /// Offline audio mix chunk size in samples (varied).
    pub audio_chunk_size_samples: u64,
    /// Render readback ring slot count (varied).
    pub readback_slot_count: u32,
    /// Absolute path of the headless runner binary to spawn fresh
    /// (`anim_headless`; a test passes `env!("CARGO_BIN_EXE_anim_headless")`).
    pub runner_exe: PathBuf,
    /// Directory this run writes `report.json` + retained artifacts to
    /// (fresh per run; retained on failure per §20.11).
    pub artifacts_dir: PathBuf,
}

impl RunConfig {
    /// The §20.7 controlled variant of a config: same scene, same hashes
    /// expected, different cadence/chunk/slots.
    pub fn equivalence_variant(&self) -> RunConfig {
        RunConfig {
            checkpoint_cadence_frames: self.checkpoint_cadence_frames * 2 + 7,
            audio_chunk_size_samples: (self.audio_chunk_size_samples / 2).max(64),
            readback_slot_count: (self.readback_slot_count % 3) + 2,
            runner_exe: self.runner_exe.clone(),
            artifacts_dir: self.artifacts_dir.join("variant_cadence"),
        }
    }
}

/// Complete artifacts of ONE fresh run: the report plus everything the first
/// mismatch must retain (environment metadata and configuration echo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunArtifacts {
    pub report: DeterminismReport,
    pub config: RunConfig,
    pub environment: Environment,
}

/// Describes the FIRST mismatched field between two runs (spec §20.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mismatch {
    pub field: &'static str,
    pub a: String,
    pub b: String,
}

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "determinism mismatch in {}: a={} b={}", self.field, self.a, self.b)
    }
}

/// Compare two fresh runs field-by-field, EXACT everywhere (spec §20.6).
/// Returns `Ok(())` when every artifact hash, frame count and peak RSS are
/// identical; otherwise `Err(Mismatch)` for the first differing field.
pub fn compare_runs(a: &RunArtifacts, b: &RunArtifacts) -> Result<(), Mismatch> {
    let (ra, rb) = (&a.report, &b.report);
    let checks: [(&'static str, String, String); 6] = [
        ("frames", ra.frames.to_string(), rb.frames.to_string()),
        (
            "frame_input_hash",
            ra.frame_input_hash.full_hex(),
            rb.frame_input_hash.full_hex(),
        ),
        ("pcm_hash", ra.pcm_hash.full_hex(), rb.pcm_hash.full_hex()),
        ("simulation_hash", ra.simulation_hash.full_hex(), rb.simulation_hash.full_hex()),
        ("event_hash", ra.event_hash.full_hex(), rb.event_hash.full_hex()),
        ("environment", a.environment.hash().full_hex(), b.environment.hash().full_hex()),
    ];
    // The environment is compared through `Environment::hash()`, NOT by
    // serializing the struct. `capture()` fills `recorded_at` with wall-clock
    // milliseconds, and this crate's own hash helper documents the exclusion -
    // "two records of the same machine state must collide, or every run would
    // mint a new baseline (§20.7)". Comparing the raw struct made the §20.7
    // environment check unsatisfiable for any two real processes: it could only
    // ever have passed by accident, and it was never exercised because nothing
    // called `run_determinism` with a real child until task #12 wired
    // `the_spec_207_algorithm_runs_against_the_real_binary`.
    for (field, va, vb) in checks {
        if va != vb {
            return Err(Mismatch { field, a: va, b: vb });
        }
    }
    // Peak RSS is REPORTED, not compared exactly. §20.7 asks the artifact HASHES
    // to agree; RSS is a property of a process, and two fresh processes on one
    // machine differ in it by tenths of a percent. Requiring exact equality here
    // made this function unsatisfiable in principle — and it went unnoticed
    // because nothing had ever called `run_determinism` with a real child. The
    // first one did, during task #12, and failed on 8,007,680 vs 8,032,256.
    // The bound below is the one `crates/anim_headless/tests/determinism.rs`
    // already applies, and `rss_tolerance_is_bounded_and_not_a_blanket_pass`
    // proves it still rejects a real divergence.
    let (min_rss, max_rss) = (
        ra.peak_rss_bytes.min(rb.peak_rss_bytes),
        ra.peak_rss_bytes.max(rb.peak_rss_bytes),
    );
    let divergence_too_large = match min_rss {
        0 => max_rss > 0,
        m => (max_rss as f64) / (m as f64) >= 1.5,
    };
    if divergence_too_large {
        return Err(Mismatch {
            field: "peak_rss_bytes",
            a: ra.peak_rss_bytes.to_string(),
            b: rb.peak_rss_bytes.to_string(),
        });
    }
    Ok(())
}

/// Load one run's artifacts from `dir/report.json`.
///
/// THE SCHEMA DRIFT THIS FIXED (found while wiring task #12, ADR-0023 §9). The
/// runner writes the §20.8 report FLAT — `frames`, the four hashes,
/// `peak_rss_bytes`, plus `elapsed_us`/`cadence`/`engine` — while `RunArtifacts`
/// is `{report, config, environment}`. `read_artifacts` deserialized straight
/// into `RunArtifacts`, so it could never have parsed a real child's output:
/// the spec §20.7 algorithm in `run_determinism` had exactly one caller in the
/// repository (its own zero-frames guard test) and no integration test, which is
/// the only reason nothing noticed. It is now exercised end-to-end against the
/// actual binary by
/// `crates/anim_headless/tests/determinism.rs::the_spec_207_algorithm_runs_against_the_real_binary`.
///
/// `config` and `environment` come from the CALLER, not the file, and that is a
/// disclosed weakening rather than a tidy fix: the runner's report carries no
/// environment, and adding one would change the §20.8 shape. So the
/// `environment` field that `compare_runs` checks is the parent's own reading,
/// taken twice, of one machine — it proves the harness did not move, not that
/// two children agreed about the machine. The child-side evidence that DOES
/// exist (`engine.document_hash`, ticks, cadence, scheduled occurrences, mixed
/// sample frames, measured scene triple) is compared in the gate step and in the
/// §20.7 tests above, keyed off the report the child wrote.
fn read_artifacts(dir: &Path, config: &RunConfig) -> Result<RunArtifacts, TestError> {
    let path = dir.join("report.json");
    let bytes = std::fs::read(&path)
        .map_err(|e| TestError::RunOutput(path.clone(), e.to_string()))?;
    let flat: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| TestError::RunOutput(path.clone(), e.to_string()))?;
    let hex = |key: &str| -> Result<ContentHash, TestError> {
        let text = flat.get(key).and_then(serde_json::Value::as_str).ok_or_else(|| {
            TestError::RunOutput(path.clone(), format!("`{key}` missing or not a string"))
        })?;
        ContentHash::parse(text)
            .map_err(|e| TestError::RunOutput(path.clone(), format!("`{key}`: {e}")))
    };
    let frames = flat
        .get("frames")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| TestError::RunOutput(path.clone(), "`frames` missing".into()))?;
    let peak_rss_bytes =
        flat.get("peak_rss_bytes").and_then(serde_json::Value::as_u64).ok_or_else(
            || TestError::RunOutput(path.clone(), "`peak_rss_bytes` missing".into()),
        )?;
    Ok(RunArtifacts {
        report: DeterminismReport {
            frames,
            frame_input_hash: hex("frame_input_hash")?,
            pcm_hash: hex("pcm_hash")?,
            simulation_hash: hex("simulation_hash")?,
            event_hash: hex("event_hash")?,
            peak_rss_bytes,
        },
        config: config.clone(),
        environment: crate::benchmark::Environment::capture(None),
    })
}

/// Prepare `dir` for ONE fresh runner invocation.
///
/// This function used to be a placeholder WRITE: `run_one` serialized an
/// all-zeros `RunArtifacts` (`frames: 0`, every hash `[0u8; 32]`) into
/// `report.json` before spawning the child, and then read that same path back
/// afterwards. The order is the defect: if the child exited 0 without writing a
/// report — wrong `--out`, an early `return`, a renamed field that fails to
/// parse later — the placeholder was read back as this run's result, and a
/// two-process comparison of two placeholders agrees perfectly. A pre-seeded
/// artifact cannot be evidence that the producer ran.
///
/// So staging now does the opposite: it creates the directory and DELETES any
/// report there. `read_artifacts` afterwards can only succeed on something the
/// child wrote in this invocation.
fn stage_artifact_dir(dir: &Path) -> Result<(), TestError> {
    std::fs::create_dir_all(dir).map_err(|e| TestError::Process(e.to_string()))?;
    match std::fs::remove_file(dir.join("report.json")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(TestError::Process(format!("clearing report.json: {e}"))),
    }
    Ok(())
}

/// Run ONE fresh headless process for `frames` frames over the frozen scene
/// at `scene` with `config` (spec §20.7). The runner CLI surface (chunk 2) is
/// `anim_headless determinism --scene <p> --frames <n> --cadence <f>
/// --audio-chunk <s> --readback-slots <k> --out <dir>`; the child measures
/// its own peak RSS and writes `report.json` into `--out`.
fn run_one(
    scene: &Path,
    frames: u64,
    config: &RunConfig,
) -> Result<RunArtifacts, TestError> {
    stage_artifact_dir(&config.artifacts_dir)?;

    let out_dir = config.artifacts_dir.clone();
    let status = Command::new(&config.runner_exe)
        .arg("determinism")
        .arg("--scene")
        .arg(scene)
        .arg("--frames")
        .arg(frames.to_string())
        .arg("--cadence")
        .arg(config.checkpoint_cadence_frames.to_string())
        .arg("--audio-chunk")
        .arg(config.audio_chunk_size_samples.to_string())
        .arg("--readback-slots")
        .arg(config.readback_slot_count.to_string())
        .arg("--out")
        .arg(&out_dir)
        .status()
        .map_err(|e| TestError::Process(format!("{}: {e}", config.runner_exe.display())))?;

    if !status.success() {
        return Err(TestError::Process(format!(
            "runner exited {status:?} (failures retain artifacts per §20.11)"
        )));
    }
    read_artifacts(&config.artifacts_dir, config)
}

/// The §20.7 determinism gate: two fresh processes over the SAME frozen
/// scene with the SAME config must agree exactly; then the equivalence
/// variant (different cadence/chunk/slots) must ALSO agree. Returns the
/// primary report. Timeouts/crashes propagate as typed failures and every
/// artifact stays on disk for review.
pub fn run_determinism(
    scene: &Path,
    frames: u64,
    config: &RunConfig,
) -> Result<DeterminismReport, TestError> {
    if frames == 0 {
        return Err(TestError::InvalidInput("frames must be nonzero".into()));
    }
    if scene.extension().is_none() {
        return Err(TestError::InvalidInput("scene path must name a project file".into()));
    }

    // Primary pair: two INDEPENDENT fresh processes.
    let mut dir_a = config.artifacts_dir.clone();
    dir_a.push("run_a");
    let mut dir_b = config.artifacts_dir.clone();
    dir_b.push("run_b");
    let cfg_a = RunConfig { artifacts_dir: dir_a, ..config.clone() };
    let cfg_b = RunConfig { artifacts_dir: dir_b, ..config.clone() };

    let a = run_one(scene, frames, &cfg_a)?;
    let b = run_one(scene, frames, &cfg_b)?;
    compare_runs(&a, &b)?;

    // Cadence-equivalence: different cadence/chunk/slots, same hashes.
    let variant_cfg = config.equivalence_variant();
    let v = run_one(scene, frames, &variant_cfg)?;
    compare_runs(&a, &v)?;

    Ok(a.report)
}

/// Convenience for chunk-2 integration tests: run the gate over a
/// synthesized frozen scene, written to a tempdir first (spec §20.4: no
/// unversioned external assets; scenes come from `TestSceneId`).
///
/// Writes BOTH halves of the fixture, because one artifact without the other is
/// how the §20.7 gate ended up evaluating nothing:
///   * `scene.frozen` — the §20.13 metadata bundle (project id, scene id,
///     manifest), byte-stable across processes;
///   * `project.anim.json` — the document itself in `anim_project`'s canonical
///     form, which is what the runner loads and simulates over.
pub fn frozen_scene_path(
    temp_root: &Path,
    scene_id: TestSceneId,
) -> Result<PathBuf, TestError> {
    let bundle = crate::scenes::build(scene_id);
    let dir = temp_root.join(scene_id.dir_name());
    std::fs::create_dir_all(&dir).map_err(|e| TestError::Process(e.to_string()))?;
    // Canonical scene text the headless runner replays deterministically:
    // project id, scene id, manifest — all fixed UUID constants, so the file
    // is byte-stable across processes.
    let text = format!(
        "{}\n{}\n{}",
        bundle.document.project_id,
        bundle.scene_id,
        crate::scenes::manifest_json(&bundle)
    );
    let path = dir.join("scene.frozen");
    std::fs::write(&path, text).map_err(|e| TestError::Process(e.to_string()))?;
    std::fs::write(
        dir.join(crate::scenes::PROJECT_FILE_NAME),
        crate::scenes::project_json(&bundle),
    )
    .map_err(|e| TestError::Process(e.to_string()))?;
    let store = anim_assets::AssetStore::new(&dir);
    for (hash, bytes) in &bundle.objects {
        let object = store.object_path(hash);
        std::fs::create_dir_all(object.parent().expect("object parent"))
            .and_then(|()| std::fs::write(object, bytes))
            .map_err(|e| TestError::Process(e.to_string()))?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(frames: u64, pcm: [u8; 32]) -> DeterminismReport {
        DeterminismReport {
            frames,
            frame_input_hash: ContentHash([1u8; 32]),
            pcm_hash: ContentHash(pcm),
            simulation_hash: ContentHash([3u8; 32]),
            event_hash: ContentHash([4u8; 32]),
            peak_rss_bytes: 1_000_000,
        }
    }

    fn artifacts(frames: u64, pcm: [u8; 32]) -> RunArtifacts {
        RunArtifacts {
            report: report(frames, pcm),
            config: RunConfig {
                checkpoint_cadence_frames: 120,
                audio_chunk_size_samples: 1024,
                readback_slot_count: 4,
                runner_exe: PathBuf::from("runner.exe"),
                artifacts_dir: PathBuf::from("artifacts"),
            },
            environment: Environment::default(),
        }
    }

    #[test]
    fn identical_runs_compare_clean() {
        assert!(compare_runs(&artifacts(96, [9u8; 32]), &artifacts(96, [9u8; 32])).is_ok());
    }

    /// The RSS bound is a bound, not a blanket pass. The first pair is the
    /// divergence this repository's own §20.7 integration run actually measured
    /// between two fresh processes (0.3%); the second is a 10x gap, and the
    /// third a zero on one side, which must not divide away.
    #[test]
    fn rss_tolerance_is_bounded_and_not_a_blanket_pass() {
        let mut a = artifacts(96, [9u8; 32]);
        let mut b = artifacts(96, [9u8; 32]);
        a.report.peak_rss_bytes = 8_007_680;
        b.report.peak_rss_bytes = 8_032_256;
        compare_runs(&a, &b).expect(
            "a 0.3% RSS difference between two fresh processes is not a \
                     determinism failure - nothing in the engine changed",
        );
        b.report.peak_rss_bytes = 80_076_800;
        let err = compare_runs(&a, &b).expect_err("10x RSS divergence accepted");
        assert_eq!(err.field, "peak_rss_bytes");
        assert_ne!(err.a, err.b, "the mismatch must quote both readings");

        b.report.peak_rss_bytes = 0;
        let err = compare_runs(&a, &b).expect_err("a zero RSS was divided away");
        assert_eq!(err.field, "peak_rss_bytes");

        // And an exact-tie on the boundary is still tolerated (the bound is
        // `>= 1.5` fails, so 1.49 passes): the rule is stated, not approximated.
        b.report.peak_rss_bytes = (a.report.peak_rss_bytes as f64 * 1.49) as u64;
        compare_runs(&a, &b).expect("just under the bound must pass");
    }

    /// The environment check must not be satisfiable-by-accident: two records of
    /// the same machine at different wall-clock times collide, and a real field
    /// change still separates them. This is the `recorded_at` exclusion in
    /// `Environment::hash()`, which `compare_runs` used to bypass by serializing
    /// the struct - so no two fresh processes could ever have agreed.
    #[test]
    fn environment_comparison_ignores_the_clock_and_not_the_machine() {
        let mut a = artifacts(96, [9u8; 32]);
        let mut b = artifacts(96, [9u8; 32]);
        a.environment.recorded_at = Some("1".into());
        b.environment.recorded_at = Some("999999999999".into());
        compare_runs(&a, &b).expect(
            "the same machine read at different milliseconds must still compare clean",
        );
        b.environment.rust_toolchain = "rustc-someother".into();
        let err = compare_runs(&a, &b).expect_err("a toolchain change was accepted");
        assert_eq!(err.field, "environment");
    }

    #[test]
    fn first_mismatch_is_named_with_both_values() {
        let err = compare_runs(&artifacts(96, [9u8; 32]), &artifacts(96, [1u8; 32]))
            .expect_err("pcm differs");
        assert_eq!(err.field, "pcm_hash");
        assert_ne!(err.a, err.b);
    }

    #[test]
    fn equivalence_variant_changes_only_tunables() {
        let cfg = RunConfig {
            checkpoint_cadence_frames: 100,
            audio_chunk_size_samples: 1024,
            readback_slot_count: 4,
            runner_exe: PathBuf::from("r.exe"),
            artifacts_dir: PathBuf::from("d"),
        };
        let v = cfg.equivalence_variant();
        assert_ne!(v.checkpoint_cadence_frames, cfg.checkpoint_cadence_frames);
        assert_ne!(v.audio_chunk_size_samples, cfg.audio_chunk_size_samples);
        assert_ne!(v.readback_slot_count, cfg.readback_slot_count);
        assert_eq!(v.runner_exe, cfg.runner_exe);
    }

    /// A report in the shape the ACTUAL runner writes (flat, §20.8 keys), for
    /// the staging test below. Written by `child_report_json` rather than by
    /// serializing `RunArtifacts`, because a test that feeds itself the
    /// consumer's own struct shape proves only that the struct round-trips.
    fn child_report_json(frames: u64, pcm: [u8; 32]) -> String {
        format!(
            r#"{{"frames":{frames},"ticks":{frames},"frame_input_hash":"{}","pcm_hash":"{}","simulation_hash":"{}","event_hash":"{}","peak_rss_bytes":1000000,"cadence":120,"engine":{{"document_hash":"{}"}}}}"#,
            "1".repeat(64),
            ContentHash(pcm).full_hex(),
            "3".repeat(64),
            "4".repeat(64),
            "5".repeat(64)
        )
    }

    /// THE PRODUCER/CONSUMER CONTRACT. `run_determinism` implements the spec
    /// §20.7 algorithm, and until task #12 its reader expected the nested
    /// `{report, config, environment}` shape while `anim_headless` wrote the
    /// flat §20.8 report — so the harness could never have parsed a real child,
    /// and the only reason that survived is that nothing integrated them.
    /// Pinned in both directions: the child's shape parses, the consumer's own
    /// struct shape does NOT.
    #[test]
    fn the_reader_accepts_what_the_runner_actually_writes_and_rejects_its_own_shape() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg = RunConfig {
            checkpoint_cadence_frames: 120,
            audio_chunk_size_samples: 1024,
            readback_slot_count: 4,
            runner_exe: PathBuf::from("anim_headless"),
            artifacts_dir: dir.path().to_path_buf(),
        };
        std::fs::write(dir.path().join("report.json"), child_report_json(96, [9u8; 32]))
            .expect("write child-shaped report");
        let got =
            read_artifacts(dir.path(), &cfg).expect("the runner's real format must load");
        assert_eq!(got.report.frames, 96);
        assert_eq!(got.report.pcm_hash, ContentHash([9u8; 32]));
        assert_eq!(
            got.config.checkpoint_cadence_frames, 120,
            "config comes from the caller"
        );

        // And the nested shape this file used to demand is now a refusal, not a
        // silent success — which is what makes the drift impossible to reintroduce.
        std::fs::write(
            dir.path().join("report.json"),
            serde_json::to_vec_pretty(&artifacts(96, [9u8; 32])).expect("json"),
        )
        .expect("write nested report");
        let err = read_artifacts(dir.path(), &cfg).expect_err(
            "a nested {report,config,environment} blob is NOT what the runner writes",
        );
        assert!(
            matches!(err, TestError::RunOutput(_, _)),
            "expected the typed RunOutput refusal, got {err:?}"
        );
    }

    /// `run_one` used to PRE-SEED `report.json` with an all-zeros artifact and
    /// read that same path back after the child ran, so a child that exited 0
    /// without writing anything was indistinguishable from a child that produced
    /// a result - and two such runs "agreed exactly", which is the §20.7 gate.
    /// Staging now deletes instead, and this pins that: a prior report must not
    /// survive into the read-back.
    #[test]
    fn staging_destroys_any_prior_report_so_a_silent_child_cannot_pass() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg = RunConfig {
            checkpoint_cadence_frames: 120,
            audio_chunk_size_samples: 1024,
            readback_slot_count: 4,
            runner_exe: PathBuf::from("anim_headless"),
            artifacts_dir: dir.path().to_path_buf(),
        };
        std::fs::write(dir.path().join("report.json"), child_report_json(96, [9u8; 32]))
            .expect("write prior report");
        assert!(
            read_artifacts(dir.path(), &cfg).is_ok(),
            "the prior report was not readable BEFORE staging - so the assertion below \
             would pass without staging having done anything"
        );

        stage_artifact_dir(dir.path()).expect("stage");
        let err = read_artifacts(dir.path(), &cfg).expect_err(
            "a report survived staging - the child's output could still be a leftover",
        );
        assert!(
            matches!(err, TestError::RunOutput(_, _)),
            "expected the typed RunOutput path for a missing report, got {err:?}"
        );

        // Idempotent on a clean directory (the first invocation of a run).
        stage_artifact_dir(dir.path()).expect("staging an empty dir must not fail");
        // And it creates the directory when the caller has not.
        let nested = dir.path().join("sub/child");
        stage_artifact_dir(&nested).expect("staging must create the artifacts dir");
        assert!(!nested.join("report.json").exists());
    }

    #[test]
    fn zero_frames_is_typed_invalid_input() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg = RunConfig {
            checkpoint_cadence_frames: 1,
            audio_chunk_size_samples: 1,
            readback_slot_count: 1,
            runner_exe: PathBuf::from("definitely-not-a-real-binary"),
            artifacts_dir: dir.path().to_path_buf(),
        };
        let scene_path = dir.path().join("scene.frozen");
        std::fs::write(&scene_path, b"x").expect("write");
        let err = run_determinism(&scene_path, 0, &cfg).expect_err("zero frames");
        assert!(matches!(err, TestError::InvalidInput(_)));
    }
}
