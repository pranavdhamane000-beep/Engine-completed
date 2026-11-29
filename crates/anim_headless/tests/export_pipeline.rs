//! Exercise the shipped CLI, including the final published artifact.
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

#[test]
fn export_checks_face_cels_at_each_rendered_frame() {
    use anim_core::FramePos;
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey,
        OverrideId,
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let destination = directory.path().join("face.mov");
    let mut doc = anim_project::load_document(&project).expect("fixture");
    author_test_rig(&mut doc);
    let scene = doc.scenes.values().next().expect("scene");
    doc.face.target_node = Some(*scene.nodes.keys().next().expect("node"));
    let mut record = FaceCelOverride {
        id: OverrideId::from_u64(42),
        range: (FramePos::from_f64(2.0), FramePos::from_f64(2.0)),
        key: FaceKey::simple(1, 0, 0),
        cel: CelRef("missing-closeup.png".into()),
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask::ALL,
        priority: 1,
    };
    let run = |doc: &anim_project::ProjectDocument, frames: &str| {
        std::fs::write(&project, anim_project::canonical_json(doc).expect("serialize"))
            .expect("write project");
        Command::new(env!("CARGO_BIN_EXE_anim_headless"))
            .current_dir(&root)
            .args(["export", "--project"])
            .arg(&project)
            .arg("--output")
            .arg(&destination)
            .args([
                "--frames",
                frames,
                "--fps",
                "24/1",
                "--width",
                "64",
                "--height",
                "48",
                "--codec",
                "prores-mov",
                "--quality",
                "high",
                "--alpha",
                "keep",
                "--audio",
                "none",
                "--overwrite",
            ])
            .output()
            .expect("run export")
    };
    doc.face.cels.insert(record.key, record.cel.clone());
    doc.face.insert_override(record.clone());
    let outside = run(&doc, "0..2");
    assert!(
        outside.status.success(),
        "outside range: {}",
        String::from_utf8_lossy(&outside.stderr)
    );
    let original = std::fs::read(&destination).expect("published output");
    let missing = run(&doc, "0..3");
    assert!(!missing.status.success(), "missing cel accepted");
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("missing-closeup.png"),
        "wrong refusal: {}",
        String::from_utf8_lossy(&missing.stderr)
    );
    assert_eq!(std::fs::read(&destination).expect("old output"), original);

    record.cel = CelRef("white.png".into());
    doc.face.cels.insert(record.key, record.cel.clone());
    doc.face.insert_override(record);
    let resolved = run(&doc, "0..3");
    assert!(!resolved.status.success(), "undrawn cel was published");
    assert!(
        String::from_utf8_lossy(&resolved.stderr)
            .contains("partial face drawing is not implemented"),
        "wrong refusal: {}",
        String::from_utf8_lossy(&resolved.stderr)
    );
    assert_eq!(std::fs::read(&destination).expect("old output"), original);
}

#[test]
fn eight_frame_export_publishes_video_and_exact_pcm() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("output directory");
    let destination = directory.path().join("eight_frames.mov");
    let project = animated_fixture(directory.path());
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(&root)
        .args(["export", "--project"])
        .arg(&project)
        .arg("--output")
        .arg(&destination)
        .args([
            "--frames",
            "0..8",
            "--fps",
            "24/1",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--quality",
            "high",
            "--alpha",
            "keep",
            "--audio",
            "pcm",
        ])
        .output()
        .expect("run production binary");
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        destination.is_file(),
        "produced no output file: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let probe = Command::new("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffprobe.exe")
        .args(["-v", "error", "-count_frames", "-show_streams", "-of", "json"])
        .arg(&destination)
        .output()
        .expect("probe output");
    assert!(probe.status.success(), "{}", String::from_utf8_lossy(&probe.stderr));
    let metadata: serde_json::Value =
        serde_json::from_slice(&probe.stdout).expect("probe JSON");
    let streams = metadata["streams"].as_array().expect("streams");
    assert_eq!(streams.len(), 2);
    assert_eq!(streams[0]["codec_type"], "video");
    assert_eq!(streams[0]["nb_read_frames"], "8");
    assert_eq!(streams[1]["codec_name"], "pcm_s16le");
    let audio = Command::new("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffmpeg.exe")
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-map", "0:a:0", "-f", "s16le", "pipe:1"])
        .output()
        .expect("decode PCM");
    assert!(audio.status.success(), "{}", String::from_utf8_lossy(&audio.stderr));
    assert_eq!(audio.stdout.len(), 8 * 48000 / 24 * 4, "exact stereo sample count");
    assert!(
        audio.stdout.iter().all(|&byte| byte == 0),
        "initial fixture has a silent plan"
    );
    let decoded = Command::new("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffmpeg.exe")
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-map", "0:v:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output()
        .expect("decode pixels");
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    let reference = render_reference(&project);
    assert_eq!(decoded.stdout.len(), reference.len());
    // ProRes 4444 is lossy. This bound is chosen before the comparison runs.
    // RGB is compared independently of codec alpha quantization.
    // `as_chunks` rather than `chunks_exact` because the lint prefers it - and the
    // tail is then ASSERTED empty instead of silently dropped, so the comparison
    // cannot quietly cover fewer pixels than the length assertion claims.
    let (decoded_pixels, decoded_tail) = decoded.stdout.as_chunks::<4>();
    let (reference_pixels, reference_tail) = reference.as_chunks::<4>();
    assert!(
        decoded_tail.is_empty() && reference_tail.is_empty(),
        "RGBA comparison lost {} + {} trailing bytes",
        decoded_tail.len(),
        reference_tail.len()
    );
    let errors: Vec<u8> = decoded_pixels
        .iter()
        .zip(reference_pixels)
        .flat_map(|(a, b)| [a[0].abs_diff(b[0]), a[1].abs_diff(b[1]), a[2].abs_diff(b[2])])
        .collect();
    let max = *errors.iter().max().expect("pixels");
    let mean =
        errors.iter().map(|&e| u64::from(e)).sum::<u64>() as f64 / errors.len() as f64;
    assert!(max <= 12 && mean <= 1.0, "ProRes error max={max}, mean={mean}");
    assert!(
        reference_pixels.iter().any(|p| p[0] > 100),
        "fixture must draw visible content"
    );
    assert!(reference[..64 * 48 * 4] != reference[7 * 64 * 48 * 4..], "fixture must move");
    // Four negative controls over the SAME published artifact. The version of
    // this block passed only a wrong frame count, and the verifier's audio branch
    // was switched off by `if samples > 0`, so a wrong expected count disabled the
    // check instead of failing it - measured with a plant: expected 0 against a
    // container holding 16,000 PCM frames exited 0. Every expectation that is
    // wrong must now refuse, including "there should be no audio".
    let ffprobe = anim_export::verify::FfprobeTools { ffprobe_path: ffprobe_path() };
    let fps24 = anim_core::time::FrameRate::new(24, 1).expect("24/1");
    let ntsc = anim_core::time::FrameRate::new(30000, 1001).expect("30000/1001");
    for (label, counts, expected_error) in [
        (
            "frame count",
            anim_export::ExpectedCounts {
                video_frames: 9,
                fps: fps24,
                audio: anim_export::AudioExpectation::Pcm { sample_frames: 16000 },
            },
            "FrameCountMismatch",
        ),
        (
            "pcm length",
            anim_export::ExpectedCounts {
                video_frames: 8,
                fps: fps24,
                audio: anim_export::AudioExpectation::Pcm { sample_frames: 16001 },
            },
            "AudioSampleCountMismatch",
        ),
        (
            "audio absence",
            anim_export::ExpectedCounts {
                video_frames: 8,
                fps: fps24,
                audio: anim_export::AudioExpectation::None,
            },
            "UnexpectedAudioStream",
        ),
        (
            "frame rate",
            anim_export::ExpectedCounts {
                video_frames: 8,
                fps: ntsc,
                audio: anim_export::AudioExpectation::Pcm { sample_frames: 16000 },
            },
            "FrameRateMismatch",
        ),
    ] {
        let result = anim_export::verify::verify_output(&destination, &counts, &ffprobe);
        let error = result.err().unwrap_or_else(|| {
            panic!("{label}: verify_output accepted a wrong expectation")
        });
        // Matched on the variant NAME, not the Display sentence: a refusal whose
        // text was later reworded must still count as the same refusal, and a
        // generic VerificationFailed must not be able to impersonate one.
        let described = format!("{error:?}");
        assert!(
            described.starts_with(expected_error),
            "{label}: expected a {expected_error} refusal, got {error} ({described})"
        );
    }

    // And the correct expectation must still pass, or the four refusals above
    // would only prove the verifier is broken in the other direction.
    anim_export::verify::verify_output(
        &destination,
        &anim_export::ExpectedCounts {
            video_frames: 8,
            fps: fps24,
            audio: anim_export::AudioExpectation::Pcm { sample_frames: 16000 },
        },
        &ffprobe,
    )
    .expect("the artifact this export produced must satisfy its own expectation");
}

#[test]
fn failed_cli_export_preserves_existing_destination() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let output_path = directory.path().join("existing.mp4");
    std::fs::write(&output_path, b"previous complete output").expect("old output");
    for (project, overwrite) in [
        (root.join("benchmarks/scenes/test_a/project.anim.json"), false),
        (directory.path().join("missing.anim.json"), true),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_anim_headless"));
        command
            .current_dir(&root)
            .args(["export", "--project"])
            .arg(project)
            .arg("--output")
            .arg(&output_path);
        if overwrite {
            command.arg("--overwrite");
        }
        let result = command.output().expect("run CLI");
        assert!(!result.status.success(), "invalid export accepted");
        assert_eq!(
            std::fs::read(&output_path).expect("old output"),
            b"previous complete output"
        );
    }
}

#[test]
#[ignore = "explicit fixture generator, writes committed long-export input"]
fn regenerate_long_export_fixture() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/scenes/long_export");
    let destination = root.join("long_export_project.anim.json");
    assert!(!destination.exists(), "review existing fixture before replacing it");
    let project = animated_fixture(&root);
    std::fs::rename(project, destination).expect("fixture name");
}

/// Three regressions over the same fixture, each RED before the fix it names. They
/// exist because the shipped export path had defects no test could see: it resolved
/// `config/default.toml` relative to the CURRENT WORKING DIRECTORY (any process not
/// launched from the repo root failed with os error 3 - which is how the editor
/// end-to-end test broke), it accepted `--fps` values that disagreed with the
/// document's own frame rate, and it never derived the rate from the document when
/// the flag was omitted - which is exactly what the release gate's long-export line
/// does.
#[test]
fn export_resolves_tooling_from_a_foreign_working_directory() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let elsewhere = tempfile::tempdir().expect("unrelated cwd");
    let project = animated_fixture(directory.path());
    let config = root.join("config/default.toml");
    assert!(config.is_file(), "the repo must carry its own config");

    // (a) An explicit config path is honoured even when the process was launched
    //     from a directory that has nothing to do with this repository. This is
    //     the branch that was os error 3 before the fix.
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(elsewhere.path())
        .env("ANIM_ENGINE_CONFIG", &config)
        .args(["export", "--project"])
        .arg(&project)
        .args(["--output"])
        .arg(directory.path().join("foreign_cwd.mov"))
        .args([
            "--frames",
            "0..2",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--alpha",
            "keep",
            "--audio",
            "pcm",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    assert!(
        output.status.success(),
        "export must not depend on the working directory: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // (b) A setting that names no file is refused outright. Silently falling back
    //     here would mean a typo'd ANIM_ENGINE_CONFIG exports with unpinned
    //     tooling, which is the property the pinned path exists to guarantee.
    let bogus = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(elsewhere.path())
        .env("ANIM_ENGINE_CONFIG", elsewhere.path().join("absent.toml"))
        .args(["export", "--project"])
        .arg(&project)
        .args(["--output"])
        .arg(directory.path().join("bogus_config.mov"))
        .args([
            "--frames",
            "0..2",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--alpha",
            "keep",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    let stderr = String::from_utf8_lossy(&bogus.stderr).to_lowercase();
    assert!(
        !bogus.status.success(),
        "ANIM_ENGINE_CONFIG naming no file must refuse, not fall back"
    );
    assert!(
        stderr.contains("anim_engine_config"),
        "the refusal must name the setting it came from, got: {stderr}"
    );
}

#[test]
fn export_refuses_a_frame_rate_that_disagrees_with_the_document() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(&root)
        .args(["export", "--project"])
        .arg(&project)
        .args(["--output"])
        .arg(directory.path().join("mismatched.mov"))
        .args([
            "--frames",
            "0..8",
            "--fps",
            "30000/1001",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--alpha",
            "keep",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
    assert!(
        !output.status.success(),
        "a 24/1 document exported at 30000/1001 duplicated and skipped document frames \
         silently; measured before the fix: exit 0, r_frame_rate=30000/1001, and the \
         document frames actually emitted were floor(n x 0.8008) = 0,0,1,2,3,4,4,5"
    );
    assert!(
        stderr.contains("frame rate") && stderr.contains("document"),
        "the refusal must name both rates, got: {stderr}"
    );
}

#[test]
fn omitted_fps_comes_from_the_document_and_rational_aliases_are_equal() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    for (fps_args, expected_rate) in [
        (vec![], "24/1"),
        (vec!["--fps", "48/2"], "24/1"),
        (vec!["--fps", "24000/1000"], "24/1"),
    ] {
        let destination = directory
            .path()
            .join(format!("derived_{}.mov", fps_args.join("_").replace('/', "-")));
        let mut command = Command::new(env!("CARGO_BIN_EXE_anim_headless"));
        command
            .current_dir(&root)
            .args(["export", "--project"])
            .arg(&project)
            .arg("--output")
            .arg(&destination)
            .args([
                "--frames",
                "0..2",
                "--width",
                "64",
                "--height",
                "48",
                "--codec",
                "prores-mov",
                "--alpha",
                "keep",
                "--timeout",
                "120",
                "--overwrite",
            ])
            .args(&fps_args);
        let output = command.output().expect("run production binary");
        assert!(
            output.status.success(),
            "fps {fps_args:?} rejected: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let probe = Command::new(ffprobe_path())
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=r_frame_rate",
                "-of",
                "default=nw=1:nk=1",
            ])
            .arg(&destination)
            .output()
            .expect("probe");
        assert!(probe.status.success(), "{}", String::from_utf8_lossy(&probe.stderr));
        let rate = String::from_utf8_lossy(&probe.stdout).trim().to_string();
        assert_eq!(rate, expected_rate, "fps {fps_args:?} produced rate {rate}");
    }
}

/// `--audio none` is the mode the release gate's long-export line runs in, and
/// until now nothing proved what it produced: the verifier skipped its audio
/// branch whenever the expected count was zero, so "no audio" was a check that
/// switched itself off. This asserts the container holds exactly one stream and
/// that the typed absence expectation both passes on it and refuses the moment a
/// track appears.
#[test]
fn silent_export_publishes_one_stream_and_verifies_its_absence() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let destination = directory.path().join("silent.mov");
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(&root)
        .args(["export", "--project"])
        .arg(&project)
        .arg("--output")
        .arg(&destination)
        .args([
            "--frames",
            "0..2",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "h264-mp4",
            "--quality",
            "preview",
            "--alpha",
            "composite",
            "--background",
            "000000",
            "--audio",
            "none",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let probe = Command::new(ffprobe_path())
        .args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0"])
        .arg(&destination)
        .output()
        .expect("probe");
    let kinds = String::from_utf8_lossy(&probe.stdout)
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(kinds, vec!["video".to_string()], "one stream, video only");

    let fps24 = anim_core::time::FrameRate::new(24, 1).expect("24/1");
    let tools = anim_export::verify::FfprobeTools { ffprobe_path: ffprobe_path() };
    anim_export::verify::verify_output(
        &destination,
        &anim_export::ExpectedCounts {
            video_frames: 2,
            fps: fps24,
            audio: anim_export::AudioExpectation::None,
        },
        &tools,
    )
    .expect("the absence expectation must accept a container with no audio");

    // And it must refuse the SAME file if a track is claimed instead - the old
    // `samples > 0` guard passed both ways.
    let claimed = anim_export::verify::verify_output(
        &destination,
        &anim_export::ExpectedCounts {
            video_frames: 2,
            fps: fps24,
            audio: anim_export::AudioExpectation::Pcm { sample_frames: 0 },
        },
        &tools,
    );
    assert!(
        claimed.is_err(),
        "claiming PCM against an audio-less container must refuse, got {claimed:?}"
    );
    let compressed = anim_export::verify::verify_output(
        &destination,
        &anim_export::ExpectedCounts {
            video_frames: 2,
            fps: fps24,
            audio: anim_export::AudioExpectation::Compressed,
        },
        &tools,
    );
    assert!(
        compressed.is_err(),
        "claiming a compressed track against an audio-less container must refuse"
    );
}

/// §20.7's determinism claim has always stopped at the PCM and the hashes the
/// runner folds; nothing proved the EXPORT is reproducible. Measured before this
/// test was written: two runs of the same document, flags and machine produced
/// `.mov` files with the same sha256 (`449da85a469b6c92…`), so the claim is
/// assertable rather than aspirational. It also retires the excuse behind the
/// pixel tolerance: if the container is bit-stable, `max <= 12 / mean <= 1.0`
/// only has to cover the reference render, not encoder drift.
#[test]
fn export_is_reproducible_across_two_fresh_processes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let mut hashes = Vec::new();
    let mut file_bytes = Vec::new();
    for run in 0..2 {
        let destination = directory.path().join(format!("reproducible_{run}.mov"));
        let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
            .current_dir(&root)
            .args(["export", "--project"])
            .arg(&project)
            .arg("--output")
            .arg(&destination)
            .args([
                "--frames",
                "0..4",
                "--width",
                "64",
                "--height",
                "48",
                "--codec",
                "prores-mov",
                "--alpha",
                "keep",
                "--audio",
                "pcm",
                "--timeout",
                "120",
                "--overwrite",
            ])
            .output()
            .expect("run production binary");
        assert!(
            output.status.success(),
            "run {run}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let published = std::fs::read(&destination).expect("published artifact");
        assert!(
            published.len() > 1024,
            "run {run} published {} bytes - implausibly small",
            published.len()
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .expect("the CLI prints exactly one JSON ExportReport line on stdout");
        let report: serde_json::Value = serde_json::from_str(line).expect("report JSON");
        hashes.push(report["output_hash"].as_str().expect("output_hash").to_string());
        file_bytes.push(published);
    }
    assert_eq!(hashes[0], hashes[1], "the two runs reported different output hashes");
    assert_eq!(
        file_bytes[0], file_bytes[1],
        "byte-identical hashes but the containers differ - the hash is not covering \
         the published bytes"
    );
}

/// A non-zero export start is not a separate timeline: spec line 724 says the
/// export prepares its range's first frame, so frames `start..end` must equal
/// the same frames cut from `0..end`. This compares pixels, not timestamps: the
/// two clips have different lengths and containers, so the artifact hashes are
/// allowed to differ; the decoded frames those hashes cover are not.
///
/// Scope, stated because the fixture decides what is proven: `animated_fixture`
/// carries no face data, so the CLI builds no face oracle for it and this test
/// exercises the SIMULATION half of the range warm-up only. The face half is
/// covered by `execution::tests::prepare_export_range_warms_both_the_simulation_and_the_face`,
/// and deliberately NOT here: blink replays deterministically from a position
/// (ADR-0033), so a pixel assertion cannot tell a warmed oracle from a fresh one -
/// a face-bearing variant would pass with the warm-up deleted, which is exactly
/// the decorative-test trap ADR-0032 D4 records.
#[test]
fn range_export_matches_the_same_frames_of_a_full_export() {
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let full = directory.path().join("full_range.mov");
    let range = directory.path().join("suffix_range.mov");

    let (full_ok, full_err) = run_export_at_frames(&project, &full, "0..8", &[]);
    assert!(full_ok, "the 0..8 reference export failed: {full_err}");
    let (range_ok, range_err) = run_export_at_frames(&project, &range, "4..8", &[]);
    assert!(
        range_ok,
        "a 4..8 export failed - the non-zero start is the case under test: {range_err}"
    );

    let full_pixels = decode_frames_rgba(&full);
    let range_pixels = decode_frames_rgba(&range);
    let frame_bytes = 64 * 48 * 4;
    assert_eq!(
        full_pixels.len(),
        8 * frame_bytes,
        "the 0..8 export did not decode to 8 frames"
    );
    assert_eq!(
        range_pixels.len(),
        4 * frame_bytes,
        "the 4..8 export did not decode to 4 frames"
    );
    assert_eq!(
        &full_pixels[4 * frame_bytes..],
        &range_pixels[..],
        "frames 4..8 of a 0..8 export differ from a 4..8 export - a range export \
         must be the same frames cut from the full run (spec line 724); if the \
         simulation warm-up started fresh at frame 4 instead of landing there, \
         this is the line that goes red"
    );
}

/// Task #22 was "the mixer cannot mix a non-empty plan", and the export path
/// refused any scene whose cues carry a resolvable asset rather than pretend.
/// This is the scene that used to be refused: a Cue event bound to a real 48 kHz
/// stereo WAV. It asserts the export now (a) runs, (b) puts NON-ZERO samples in
/// the container, and (c) is still byte-reproducible - "it did not panic" was
/// never the claim.
#[test]
fn a_cue_with_a_real_asset_mixes_into_the_container() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = audio_bearing_fixture(directory.path());
    let destination = directory.path().join("with_audio.mov");
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(&root)
        .args(["export", "--project"])
        .arg(&project)
        .arg("--output")
        .arg(&destination)
        .args([
            "--frames",
            "0..4",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--alpha",
            "keep",
            "--audio",
            "pcm",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    assert!(
        output.status.success(),
        "export refused a real audio cue: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-map", "0:a:0", "-f", "s16le", "pipe:1"])
        .output()
        .expect("decode PCM");
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    assert_eq!(
        decoded.stdout.len(),
        4 * 2000 * 4,
        "four frames at 48 kHz stereo must be 32000 bytes of PCM"
    );
    // Read the track back as i16 pairs. Three claims, each of which the OLD mixer
    // failed and none of which "it did not panic" would have caught:
    //   * NOT SATURATED: spec 17.7 clamps the SUM to [-1,1], which is meaningless
    //     unless samples arrive normalised; feeding raw i16 magnitudes in pinned
    //     the very first non-zero frame to +-32767.
    //   * STEREO PRESERVED: the old loop wrote ONE sample to both channels, so a
    //     source with a distinct right channel came out up-mono.
    //   * LINEAR IN THE SOURCE: the value tracks the frame index — a clamp cannot
    //     show that, a ramp can.
    let (sample_bytes, pcm_tail) = decoded.stdout.as_chunks::<2>();
    assert!(
        pcm_tail.is_empty(),
        "a stereo i16 track cannot end in {} trailing byte",
        pcm_tail.len()
    );
    let samples: Vec<i16> =
        sample_bytes.iter().map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    assert_eq!(samples.len(), 4 * 2000 * 2, "one i16 per channel per sample frame");
    let frame = |k: usize| (samples[k * 2], samples[k * 2 + 1]);
    let (left_100, right_100) = frame(100);
    // The source carries left = 4k, right = -3k at frame k. Tolerance is +-2 and
    // that number is MEASURED, not chosen: the first cut of this assertion used
    // +-96 for safety, then was re-run at +-2 and passed, because the round trip
    // is near-exact - 48 kHz in, 48 kHz through the locked rubato configuration,
    // i16 -> f64/32768 -> i16 with the symmetric rule, and one clip at unity gain.
    // Two units covers it while saturation (which pins to +-32767) and up-mono
    // (which makes R == L) are still miles outside.
    assert!(
        (left_100 - 400).abs() <= 2,
        "frame 100 of channel L should track the source ramp 100*4=400, got {left_100} \
         - a full-scale value here means the mix is still un-normalised"
    );
    assert!(
        (right_100 + 300).abs() <= 2,
        "frame 100 of channel R should track -100*3=-300, got {right_100}; if this \
         equals L the mixer is still up-mono'ing a stereo source"
    );
    assert_ne!(left_100, right_100, "the two channels are identical");
    let (left_4000, _) = frame(4000);
    assert!(
        (left_4000 - 16_000).abs() <= 2 && left_4000 > left_100,
        "the ramp is not rising linearly through the middle of the track: {left_4000} \
         (expected near 4000*4=16000)"
    );
    assert!(
        samples[..8_000].iter().all(|s| *s != i16::MAX),
        "a full-scale sample is what an un-normalised i16 mix looks like after the \
         [-1,1] clamp"
    );

    // And reproducibility holds for the NON-SILENT case, which is the one no
    // digest has ever covered: the acceptance scenes plan zero clips, so their
    // pcm_hash was a digest of silence and said nothing about the mixer.
    let second = directory.path().join("with_audio_2.mov");
    let repeat = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(&root)
        .args(["export", "--project"])
        .arg(&project)
        .arg("--output")
        .arg(&second)
        .args([
            "--frames",
            "0..4",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--alpha",
            "keep",
            "--audio",
            "pcm",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("re-run production binary");
    assert!(repeat.status.success(), "{}", String::from_utf8_lossy(&repeat.stderr));
    assert_eq!(
        std::fs::read(&destination).expect("first"),
        std::fs::read(second).expect("second"),
        "two exports of the same cue-bearing scene differ - the real-audio path is \
         not deterministic, which is precisely what pcm_hash could not see before"
    );
}

/// The same 1x1 PNG trick as `animated_fixture`, but this object is a real
/// 48 kHz stereo PCM WAV whose samples ramp, and the scene gains a Cue-kind event
/// bound to it at frame 0.
/// spec 20.7's slot-equivalence property, enforced where a readback ring actually
/// exists. Byte-identical output is NOT sufficient on its own - an ignored tunable
/// produces identical bytes too - which is why this test also reads the number back
/// out of the report, and why `export_refuses_zero_readback_slots` exists.
#[test]
fn export_slot_count_cannot_change_the_artifact() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let mut published: Vec<Vec<u8>> = Vec::new();
    let mut echoed: Vec<u64> = Vec::new();
    for slots in ["1", "3", "8"] {
        let destination = directory.path().join(format!("slots_{slots}.mov"));
        let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
            .current_dir(&root)
            .args(["export", "--project"])
            .arg(&project)
            .arg("--output")
            .arg(&destination)
            .args([
                "--frames",
                "0..3",
                "--width",
                "64",
                "--height",
                "48",
                "--codec",
                "prores-mov",
                "--alpha",
                "keep",
                "--audio",
                "pcm",
                "--readback-slots",
                slots,
                "--timeout",
                "120",
                "--overwrite",
            ])
            .output()
            .expect("run production binary");
        assert!(
            output.status.success(),
            "--readback-slots {slots}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .expect("one JSON ExportReport line");
        let report: serde_json::Value = serde_json::from_str(line).expect("report JSON");
        echoed.push(report["readback_slots"].as_u64().expect("readback_slots echoed"));
        published.push(std::fs::read(&destination).expect("artifact"));
    }
    assert_eq!(echoed, vec![1, 3, 8], "the report must echo the slots it was given");
    assert_eq!(published[0], published[1], "1 slot and 3 slots published differently");
    assert_eq!(published[1], published[2], "3 slots and 8 slots published differently");
}

/// The other half of the proof that the tunable is live: a value that cannot build
/// a ring is refused by name instead of being accepted and quietly defaulted. This
/// is what distinguishes consumption from decoration.
#[test]
fn export_refuses_zero_readback_slots() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(&root)
        .args(["export", "--project"])
        .arg(&project)
        .args(["--output"])
        .arg(directory.path().join("zero_slots.mov"))
        .args([
            "--frames",
            "0..2",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--alpha",
            "keep",
            "--readback-slots",
            "0",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
    assert!(
        !output.status.success(),
        "a ring with zero capacity cannot be built, so the export must refuse: {stderr}"
    );
    assert!(
        stderr.contains("readback slots"),
        "the refusal must name the setting, got: {stderr}"
    );
    assert!(
        !directory.path().join("zero_slots.mov").exists(),
        "a refused export must publish nothing"
    );
}

/// THE point of WP23 Slice E0: artwork from a PNG reaches the exported pixels.
///
/// Before the atlas existed, an item with an asset drew a flat tint, and the
/// whole suite could not tell the two apart - which is how "asset-bearing" came
/// to mean "drawn" for two work packages. The fixture is a 4x4 four-quadrant
/// test card, so sampling it MUST produce several distinct colours.
///
/// The negative control is the older fixture in the same test: the 1x1 white PNG
/// `animated_fixture` imports. It draws through the same code path with no
/// artwork to sample, and must produce none of the card's colours. Without that
/// half, this test would only prove the decoder is not producing red.
#[test]
fn artwork_from_a_png_reaches_the_exported_pixels() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");

    let coloured = artwork_fixture(directory.path());
    // Its own directory, because `animated_fixture` writes `project.anim.json`
    // next to the asset store it builds and the two fixtures must not share one.
    let plain_dir = directory.path().join("plain");
    std::fs::create_dir_all(&plain_dir).expect("plain fixture directory");
    let plain = animated_fixture(&plain_dir);

    let card = count_card_colours(&root, &coloured, directory.path(), "card");
    assert!(
        card.distinct >= 3,
        "the test card produced {distinct} distinct colours ({card:?}) - artwork was \
         not sampled; expected the atlas path to yield several",
        distinct = card.distinct
    );
    assert!(
        card.red > 20 && card.green > 20 && card.blue > 20,
        "the exported frame is not showing the card's quadrants: {card:?}"
    );

    let control = count_card_colours(&root, &plain, directory.path(), "plain");
    assert!(
        control.red < 5 && control.green < 5 && control.blue < 5,
        "the flat-quad fixture produced card colours ({control:?}) - the negative \
         control is not controlling anything"
    );
}

#[test]
fn artwork_larger_than_one_atlas_exports_from_the_correct_page() {
    let directory = tempfile::tempdir().expect("directory");
    let project = paged_artwork_fixture(directory.path());
    let document =
        anim_project::load_document(&project).expect("load paged artwork fixture");
    let store = anim_assets::AssetStore::new(directory.path());
    let atlas = anim_render::texture::load_project_atlas_set(&store, &document.assets)
        .expect("load paged atlas")
        .expect("artwork atlas");
    assert!(atlas.pages.len() > 1);
    let scene = document.scenes.values().next().expect("scene");
    let root = scene.nodes.values().find(|node| node.parent.is_none()).expect("root node");
    let root_asset = root.asset.expect("root artwork");
    assert!(atlas.resolve(root_asset).expect("root atlas location").page > 0);

    let output = directory.path().join("paged.mov");
    let (ok, error) = run_export_at_frames(&project, &output, "0..2", &[]);
    assert!(ok, "{error}");
    let frames = decode_frames_rgba(&output);
    let frame_bytes = 64 * 48 * 4;
    assert_eq!(frames.len(), frame_bytes * 2);
    for frame in frames.chunks(frame_bytes) {
        let magenta = frame
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| {
                pixel[0] > 150 && pixel[1] < 60 && pixel[2] > 150 && pixel[3] > 200
            })
            .count();
        let mut colours: BTreeMap<[u8; 3], usize> = BTreeMap::new();
        for pixel in frame.as_chunks::<4>().0 {
            *colours.entry([pixel[0], pixel[1], pixel[2]]).or_default() += 1;
        }
        let mut common: Vec<_> = colours.into_iter().collect();
        common.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        common.truncate(5);
        assert!(
            magenta > 20,
            "page-1 artwork did not reach exported pixels: {magenta}; common={common:?}"
        );
    }
}

#[test]
fn full_face_override_reaches_exported_pixels() {
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey,
        OverrideId,
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = artwork_fixture(directory.path());
    let mut doc = anim_project::load_document(&project).expect("fixture");
    author_test_rig(&mut doc);
    let scene = doc.scenes.values_mut().next().expect("scene");
    let (id, node) =
        scene.nodes.iter_mut().find(|(_, n)| n.parent.is_none()).expect("root");
    node.asset = Some(anim_core::AssetId::from_u128(1));
    doc.face.target_node = Some(*id);
    let record = FaceCelOverride {
        id: OverrideId::from_u64(1),
        range: (anim_core::FramePos::from_f64(0.0), anim_core::FramePos::from_f64(1.0)),
        key: FaceKey::simple(1, 0, 0),
        cel: CelRef("testcard.png".into()),
        layer: FaceCelLayer::Full,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask::ALL,
        priority: 1,
    };
    doc.face.cels.insert(record.key, record.cel.clone());
    doc.face.insert_override(record.clone());
    std::fs::write(&project, anim_project::canonical_json(&doc).expect("serialize"))
        .expect("save");
    let card = count_card_colours(&root, &project, directory.path(), "face-card");
    assert!(
        card.red > 20 && card.green > 20 && card.blue > 20,
        "override artwork missing: {card:?}"
    );
    let mut partial = record;
    partial.layer = FaceCelLayer::Mouth;
    partial.cull_mask = DeformMask(1);
    doc.face.parts.push(anim_project::schema::face_data::FacePartBinding {
        node: doc.face.target_node.expect("face target"),
        mask_bit: 0,
        zone: anim_project::schema::face_rig::FaceZone::Jaw,
    });
    doc.face.insert_override(partial);
    std::fs::write(&project, anim_project::canonical_json(&doc).expect("serialize"))
        .expect("save partial override");
    let partial_card =
        count_card_colours(&root, &project, directory.path(), "face-partial");
    assert!(
        partial_card.red > 20 && partial_card.green > 20 && partial_card.blue > 20,
        "partial override artwork missing: {partial_card:?}"
    );
    doc.face.overrides.clear();
    std::fs::write(&project, anim_project::canonical_json(&doc).expect("serialize"))
        .expect("save");
    let control = count_card_colours(&root, &project, directory.path(), "face-control");
    assert!(
        control.red < 5 && control.green < 5 && control.blue < 5,
        "control unexpectedly shows override: {control:?}"
    );
}

/// The partial-cel route, proven on pixels with a NON-degenerate cull.
///
/// `full_face_override_reaches_exported_pixels` above exercises the partial
/// branch only in its degenerate form — its bound part IS the target node, so
/// the item it culls is the one the overlay was copied from and the assertion
/// cannot tell culling from substitution. This test gives the mask a part of
/// its own: a solid-cyan node (a colour NO other fixture element produces),
/// offset on X so it never overlaps the target's quad. Three phases, each its
/// own export:
///
/// 1. bindings present, no override → cyan drawn, no card colours;
/// 2. Mouth-layer override, cull_mask = 1 → cyan GONE, card colours present;
/// 3. same override, cull_mask = 0 → cyan AND card colours present.
///
/// Phase 3 is what makes phase 2 evidence about the MASK rather than about the
/// overlay happening to cover or the export happening to drop a node.
#[test]
fn partial_override_culls_its_bound_part_in_pixels() {
    use anim_core::{FramePos, Rational};
    use anim_project::schema::face_data::FacePartBinding;
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey,
        OverrideId,
    };
    use anim_project::{Easing, PropertyKey, PropertyTrack, PropertyValue};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().expect("directory");
    let project = artwork_fixture(directory.path());
    let mut doc = anim_project::load_document(&project).expect("fixture");

    let pixels = [0u8, 255, 255, 255].repeat(16);
    let png = anim_test_support::png::png_rgba8(4, 4, &pixels);
    let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
    let cyan_id = anim_core::AssetId::from_u128(43);
    let entry = anim_assets::AssetManifestEntry::new(
        cyan_id,
        hash,
        png.len() as u64,
        anim_assets::AssetKind::Image,
        1,
        vec![],
        "cyanpart.png".into(),
    )
    .expect("cyan asset");
    doc.assets.insert(entry).expect("cyan manifest");
    let store = anim_assets::AssetStore::new(directory.path());
    let object = store.object_path(&hash);
    std::fs::create_dir_all(object.parent().expect("object parent")).expect("store");
    std::fs::write(&object, &png).expect("cyan bytes");

    let save = |doc: &anim_project::ProjectDocument, what: &str| {
        std::fs::write(&project, anim_project::canonical_json(doc).expect("serialize"))
            .unwrap_or_else(|e| panic!("save {what}: {e}"));
    };

    let scene = doc.scenes.values_mut().next().expect("scene");
    let (root_id, root_node) =
        scene.nodes.iter_mut().find(|(_, n)| n.parent.is_none()).expect("root node");
    // Flat white base: card colours can then only arrive THROUGH the cel.
    root_node.asset = Some(anim_core::AssetId::from_u128(1));
    let mut part = root_node.clone();
    part.name = "cyan-part".into();
    part.parent = None;
    part.asset = Some(cyan_id);
    part.properties.insert(
        anim_scene::hierarchy::PROPERTY_TRANSLATION_X.into(),
        PropertyTrack {
            default: Some(PropertyValue::Float(3.0)),
            keys: vec![PropertyKey {
                time: Rational::zero(),
                value: PropertyValue::Float(3.0),
                easing: Easing::Linear,
            }],
        },
    );
    let root_id = *root_id;
    let part_id = anim_core::NodeId::from_u128(0xA0);
    scene.nodes.insert(part_id, part);

    author_test_rig(&mut doc);
    doc.face.target_node = Some(root_id);
    doc.face.parts =
        vec![FacePartBinding { node: part_id, mask_bit: 0, zone: Default::default() }];
    save(&doc, "parts without override");
    let plain = count_card_colours(&root, &project, directory.path(), "partial-plain");
    assert!(
        plain.cyan > 20,
        "the bound part is not drawn at all: {plain:?} - phase 2's disappearance \
         would then prove nothing about the cull"
    );
    assert!(
        plain.red < 5 && plain.green < 5 && plain.blue < 5,
        "card colours appear with no override: {plain:?}"
    );

    let record = FaceCelOverride {
        id: OverrideId::from_u64(2),
        range: (FramePos::from_f64(0.0), FramePos::from_f64(1.0)),
        key: FaceKey::simple(1, 0, 0),
        cel: CelRef("testcard.png".into()),
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask(1),
        priority: 1,
    };
    doc.face.cels.insert(record.key, record.cel.clone());
    doc.face.insert_override(record.clone());
    save(&doc, "partial override with cull");
    let culled = count_card_colours(&root, &project, directory.path(), "partial-culled");
    assert!(
        culled.cyan < 5,
        "the bound part SURVIVED the cull mask: {culled:?} (phase 1 saw {} cyan \
         pixels) - cull_mask is still decorative",
        plain.cyan
    );
    assert!(
        culled.red > 20 && culled.green > 20 && culled.blue > 20,
        "the cel artwork is missing while its part was culled: {culled:?}"
    );

    let mut unculled = record;
    unculled.id = OverrideId::from_u64(3);
    unculled.cull_mask = DeformMask(0);
    doc.face.overrides.clear();
    doc.face.insert_override(unculled);
    save(&doc, "partial override without cull bits");
    let kept = count_card_colours(&root, &project, directory.path(), "partial-unculled");
    assert!(
        kept.cyan > 20 && kept.red > 20 && kept.green > 20 && kept.blue > 20,
        "mask 0 must draw the cel OVER the still-present part, got {kept:?} - if \
         this fails, phase 2 was not evidence about the mask"
    );
}

/// #29-a: the solver in the production loop, behind `--strict`.
///
/// #29-R4: the production export now EVALUATES any document that carries face
/// data (the solver is production, and spec §41 aborts a face evaluation
/// without a rig), so every face-bearing fixture in this file authors one
/// jaw channel. Zero weights plan an identity packet - the deform path runs
/// and provably moves nothing, which is exactly the invariant the pre-R4
/// pixel expectations still resting on these docs require.
fn author_test_rig(doc: &mut anim_project::ProjectDocument) {
    use anim_project::schema::face_rig::{
        FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
    };
    doc.face.rig = Some(FaceRig {
        id: FaceRigId::from_u64(1),
        version: FACE_RIG_VERSION,
        channels: vec![FaceChannel {
            id: FaceChannelId::from_u8(0),
            name: "jaw_open".into(),
            zone: FaceZone::Jaw,
            mirror: None,
        }],
        zones: vec![FaceZone::Jaw],
        mirrors: Vec::new(),
    });
}

/// Decode an export and report the cyan pixels' mean row (top = 0) and count.
/// R4's deform is a translation, so the COUNT should persist while the
/// centroid moves - the pair is what distinguishes "the part moved" from
/// "the part shrank, dimmed, or was culled", none of which a total alone sees.
fn cyan_centroid(project: &Path, workdir: &Path, label: &str) -> (f64, usize) {
    let destination = workdir.join(format!("{label}.mov"));
    let (ok, err) = run_export_raw(project, &destination, &[]);
    assert!(ok, "{label}: export failed: {err}");
    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-map", "0:v:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output()
        .expect("decode pixels");
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    let (rgba_rows, tail) = decoded.stdout.as_chunks::<4>();
    assert!(tail.is_empty(), "{label}: ragged RGBA stream");
    let (mut row_sum, mut count) = (0u64, 0usize);
    for (i, px) in rgba_rows.iter().enumerate() {
        let row = (i / 64) % 48; // frames repeat the 64x48 grid; centroid per-frame row
        if px[1] > 120 && px[2] > 120 && px[0] < 80 {
            row_sum += row as u64;
            count += 1;
        }
    }
    assert!(count > 0, "{label}: no cyan pixels at all - the part is not drawn");
    (row_sum as f64 / count as f64, count)
}

#[test]
fn solved_jaw_weight_moves_the_bound_part_in_pixels() {
    use anim_project::schema::face_data::FacePartBinding;
    use anim_project::schema::face_rig::FaceZone;
    use anim_project::schema::face_timeline::FaceKeyframe;
    let directory = tempfile::tempdir().expect("directory");
    let project = artwork_fixture(directory.path());
    let mut doc = anim_project::load_document(&project).expect("fixture");
    // Solid cyan asset, stored before any scene borrow so the doc stays
    // singly borrowed while building the part node below.
    let cyan_id = {
        let pixels = [0u8, 255, 255, 255].repeat(16);
        let png = anim_test_support::png::png_rgba8(4, 4, &pixels);
        let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
        let id = anim_core::AssetId::from_u128(43);
        doc.assets
            .insert(
                anim_assets::AssetManifestEntry::new(
                    id,
                    hash,
                    png.len() as u64,
                    anim_assets::AssetKind::Image,
                    1,
                    vec![],
                    "cyanpart.png".into(),
                )
                .expect("cyan asset"),
            )
            .expect("cyan manifest");
        let store = anim_assets::AssetStore::new(directory.path());
        let object = store.object_path(&hash);
        std::fs::create_dir_all(object.parent().expect("object parent")).expect("store");
        std::fs::write(&object, &png).expect("cyan bytes");
        id
    };
    author_test_rig(&mut doc);
    let scene = doc.scenes.values_mut().next().expect("scene");
    let (root_id, root_node) =
        scene.nodes.iter_mut().find(|(_, n)| n.parent.is_none()).expect("root node");
    root_node.asset = Some(anim_core::AssetId::from_u128(1));
    let mut part = root_node.clone();
    part.name = "cyan-jaw-part".into();
    part.parent = None;
    part.asset = Some(cyan_id);
    part.properties.insert(
        anim_scene::hierarchy::PROPERTY_TRANSLATION_X.into(),
        anim_project::PropertyTrack {
            default: Some(anim_project::PropertyValue::Float(0.0)),
            keys: vec![anim_project::PropertyKey {
                time: anim_core::Rational::zero(),
                value: anim_project::PropertyValue::Float(0.0),
                easing: anim_project::Easing::Linear,
            }],
        },
    );
    let root_id = *root_id;
    let part_id = anim_core::NodeId::from_u128(0xB1);
    scene.nodes.insert(part_id, part);
    doc.face.target_node = Some(root_id);
    doc.face.parts.push(FacePartBinding {
        node: part_id,
        mask_bit: 0,
        zone: FaceZone::Jaw,
    });
    std::fs::write(&project, anim_project::canonical_json(&doc).expect("serialize"))
        .expect("save still-face doc");

    // Phase A: solved jaw weight 0 -> identity packet -> part at rest.
    let (rest_row, rest_count) = cyan_centroid(&project, directory.path(), "deform-rest");

    // Phase B: the ONLY change is an authored key driving jaw_open to 1.0.
    doc.face.timeline.keys.push(FaceKeyframe {
        tick: anim_core::FramePos::from_f64(0.0),
        channel: anim_project::schema::face_rig::FaceChannelId::from_u8(0),
        value: 1.0,
        ease: anim_project::Easing::Linear,
    });
    std::fs::write(&project, anim_project::canonical_json(&doc).expect("serialize"))
        .expect("save solved-face doc");
    let (moved_row, moved_count) = cyan_centroid(&project, directory.path(), "deform-jaw");

    // Measured geometry, not assumed: VIEW_HEIGHT_WORLD = 10.0 over a 48-pixel
    // grid is 4.8 px per world unit, and the readback's row 0 sits at world
    // +y, so a -0.5 table drop moves the centroid about -2.4 rows (row index
    // DECREASES). The pre-R4 v1 table used -0.25 and measured exactly -1.0 -
    // the sign was guessed wrong here and the magnitude was one pixel, which
    // is too thin to certify; both were fixed against measurement.
    let delta_rows = moved_row - rest_row;
    assert!(
        delta_rows < -1.5 && delta_rows > -4.0,
        "jaw weight 1.0 (table: -0.5 world units, 4.8 px/unit) moved the part's \
         cyan centroid by {delta_rows:+.2} rows (rest {rest_row:.2}, moved \
         {moved_row:.2}); expected about -2.4 - if the solver ran but draw_bones \
         did not, this is the line that goes red"
    );
    let delta = moved_count.abs_diff(rest_count);
    let budget = rest_count / 8 + 8; // perimeter bleed, not area change
    assert!(
        delta < budget,
        "the cyan pixel count changed by {delta} between rest ({rest_count}) and \
         moved ({moved_count}) - a translation bleeds only its perimeter through \
         the lossy codec (budget here {budget}); a real shrink would blow past \
         it, and shrinking is NOT in the v1 jaw table"
    );
}

/// One raw CLI run, returning (success, stderr). Frame range, size and codec
/// match `count_card_colours` so the SAME fixture bytes are under test.
fn run_export_raw(project: &Path, out: &Path, extra: &[&str]) -> (bool, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(root)
        .args(["export", "--project"])
        .arg(project)
        .args(["--output"])
        .arg(out)
        .args([
            "--frames",
            "0..2",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--quality",
            "high",
            "--alpha",
            "keep",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .args(extra)
        .output()
        .expect("run production binary");
    (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// The same pixel pinning as `run_export_raw`, with the frame range as an
/// argument. Kept separate so the many tests that depend on the exact
/// `0..2` invocation cannot be moved by this one.
fn run_export_at_frames(
    project: &Path,
    out: &Path,
    frames: &str,
    extra: &[&str],
) -> (bool, String) {
    run_export_with_extent(project, out, frames, ["64", "48"], extra)
}

fn run_export_with_extent(
    project: &Path,
    out: &Path,
    frames: &str,
    extent: [&str; 2],
    extra: &[&str],
) -> (bool, String) {
    let output = export_process(project, out, frames, extent, extra);
    (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned())
}

fn export_process(
    project: &Path,
    out: &Path,
    frames: &str,
    [width, height]: [&str; 2],
    extra: &[&str],
) -> std::process::Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(env!("CARGO_BIN_EXE_anim_headless"));
    command
        .current_dir(root)
        .args(["export", "--project"])
        .arg(project)
        .args(["--output"])
        .arg(out)
        .args([
            "--frames",
            frames,
            "--width",
            width,
            "--height",
            height,
            "--codec",
            "prores-mov",
            "--quality",
            "high",
            "--alpha",
            "keep",
            "--timeout",
            "120",
            "--overwrite",
        ]);
    if !extra.contains(&"--audio") {
        command.args(["--audio", "none"]);
    }
    command.args(extra).output().expect("run production binary")
}

/// Decode every video frame to concatenated RGBA8 bytes.
fn decode_frames_rgba(path: &Path) -> Vec<u8> {
    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output()
        .expect("decode pixels");
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    decoded.stdout
}

fn assert_export_adapter(output: &std::process::Output) {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report: serde_json::Value =
        serde_json::from_str(stdout.lines().last().expect("export output"))
            .expect("export adapter report");
    let adapter = report["adapter"].as_str().expect("adapter name");
    if let Ok(expected) = std::env::var("ANIM_TEST_EXPECT_ADAPTER") {
        assert!(adapter.contains(&expected), "expected {expected}, used {adapter}");
    }
    eprintln!("export adapter: {adapter}");
}

#[test]
fn weighted_mesh_keeps_atlas_uvs_and_painter_order_in_export() {
    use anim_core::{AssetId, FrameRate, NodeId, Rational, SceneId};
    use anim_project::schema::{character::*, skin::*};
    use anim_project::{
        Easing, NodeData, ProjectDocument, PropertyKey, PropertyTrack, PropertyValue,
        SceneData,
    };

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let project = root.join("weighted.anim.json");
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    let mut scene = SceneData::new("weighted checker");
    let store = anim_assets::AssetStore::new(root);
    let mut image = |id, size, pixels: &[u8]| {
        let id = AssetId::from_u128(id);
        let png = anim_test_support::png::png_rgba8(size, size, pixels);
        let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
        let object = store.object_path(&hash);
        std::fs::create_dir_all(object.parent().unwrap()).unwrap();
        std::fs::write(object, &png).unwrap();
        doc.assets
            .insert(
                anim_assets::AssetManifestEntry::new(
                    id,
                    hash,
                    png.len() as u64,
                    anim_assets::AssetKind::Image,
                    1,
                    vec![],
                    format!("{id}.png"),
                )
                .unwrap(),
            )
            .unwrap();
        id
    };
    let checker_pixels: Vec<_> = (0..16)
        .flat_map(|y| {
            (0..16).flat_map(move |x| {
                let mut color = match (x < 8, y < 8) {
                    (true, true) => [255, 0, 0, 255],
                    (false, true) => [0, 255, 0, 255],
                    (true, false) => [0, 0, 255, 255],
                    (false, false) => [255, 255, 0, 255],
                };
                if x == 0 || y == 0 || x == 15 || y == 15 {
                    color[3] = 96;
                }
                color
            })
        })
        .collect();
    let checker = image(1, 16, &checker_pixels);
    let magenta = image(2, 1, &[255, 0, 255, 255]);
    let cyan = image(3, 1, &[0, 255, 255, 255]);

    let [owner, a, b, back, middle, front] =
        [10, 11, 12, 13, 14, 15].map(NodeId::from_u128);
    let pivot = |name: &str, parent| NodeData {
        name: name.into(),
        parent,
        asset: None,
        properties: BTreeMap::new(),
    };
    let card = |name, parent, asset, [x, y, sx, sy, z]: [f64; 5]| {
        let mut node = pivot(name, parent);
        node.asset = Some(asset);
        for (key, value) in ["translation_x", "translation_y", "scale_x", "scale_y", "z"]
            .into_iter()
            .zip([x, y, sx, sy, z])
        {
            node.properties
                .insert(key.into(), PropertyTrack::new(Some(PropertyValue::Float(value))));
        }
        node
    };
    scene.nodes.insert(owner, pivot("owner", None));
    scene.nodes.insert(a, pivot("stationary bone", Some(owner)));
    let mut moving = pivot("moving bone", Some(a));
    moving.properties.insert(
        "translation_x".into(),
        PropertyTrack {
            default: None,
            keys: [0.0, 2.0]
                .into_iter()
                .enumerate()
                .map(|(frame, x)| PropertyKey {
                    time: Rational::new(frame as i128, 24).unwrap(),
                    value: PropertyValue::Float(x),
                    easing: Easing::Linear,
                })
                .collect(),
        },
    );
    scene.nodes.insert(b, moving);
    scene
        .nodes
        .insert(back, card("checker mesh", Some(a), checker, [-2.0, 0.0, 2.0, 2.0, 0.0]));
    scene.nodes.insert(
        middle,
        card("rigid occluder", Some(a), magenta, [0.5, 0.0, 0.9, 0.4, 1.0]),
    );
    scene
        .nodes
        .insert(front, card("second mesh", Some(a), cyan, [2.0, 0.0, 1.5, 1.0, 2.0]));

    let identity = WireMatrix3 { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };
    let bone = |parent| CharacterBone {
        parent,
        rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
        length: 1.0,
        limit: WireJointLimit::Free,
        deform: true,
    };
    let influence = |bone, weight| SkinInfluence { bone, weight };
    let skin = |x, sx, sy, weighted: bool| {
        let rest_art = WireMatrix3 { m: [[sx, 0.0, x], [0.0, sy, 0.0], [0.0, 0.0, 1.0]] };
        let mut vertices = Vec::new();
        for y in [-1.0, 1.0] {
            for x in [-1.0, 0.0, 1.0] {
                let influences = if !weighted || x < 0.0 {
                    vec![influence(a, 1.0)]
                } else if x == 0.0 {
                    vec![influence(a, 0.5), influence(b, 0.5)]
                } else {
                    vec![influence(b, 1.0)]
                };
                vertices.push(SkinVertex {
                    bind: [x, y],
                    uv: [(x + 1.0) / 2.0, (y + 1.0) / 2.0],
                    influences,
                });
            }
        }
        let bones = if weighted { vec![a, b] } else { vec![a] };
        SkinBindingV1 {
            version: SKIN_BINDING_VERSION,
            rest_owner: identity,
            rest_art,
            bones: bones
                .into_iter()
                .map(|bone| SkinBone { bone, inverse_bind: rest_art })
                .collect(),
            vertices,
            triangles: vec![[0, 1, 3], [3, 1, 4], [1, 2, 4], [4, 2, 5]],
        }
    };
    scene.characters.insert(
        owner,
        CharacterBinding {
            version: CHARACTER_SCHEMA_VERSION,
            rig_id: uuid::Uuid::from_u128(17),
            root: a,
            bones: [(a, bone(None)), (b, bone(Some(a)))].into(),
            bindings: [back, middle, front].map(|art| (art, ArtBinding { bone: a })).into(),
            sockets: BTreeMap::new(),
            chains: BTreeMap::new(),
            targets: BTreeMap::new(),
            contacts: BTreeMap::new(),
            pelvis_correction_limit_world: 0.0,
            skins: [
                (back, skin(-2.0, 2.0, 2.0, true)),
                (front, skin(2.0, 1.5, 1.0, false)),
            ]
            .into(),
            mechanic: None,
            face: None,
        },
    );
    let scene_id = SceneId::from_u128(16);
    doc.scenes.insert(scene_id, scene);
    let export = |doc: &ProjectDocument, name| {
        std::fs::write(&project, anim_project::canonical_json(doc).unwrap()).unwrap();
        let destination = root.join(format!("{name}.mov"));
        assert_export_adapter(&export_process(
            &project,
            &destination,
            "0..2",
            ["160", "160"],
            &[],
        ));
        let pixels = decode_frames_rgba(&destination);
        assert_eq!(pixels.len(), 2 * 160 * 160 * 4);
        pixels
    };
    let weighted = export(&doc, "weighted");
    let mut rigid = doc.clone();
    rigid
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .characters
        .get_mut(&owner)
        .unwrap()
        .skins
        .clear();
    let rigid = export(&rigid, "rigid");
    let frame_bytes = 160 * 160 * 4;
    let differing = weighted[..frame_bytes]
        .iter()
        .zip(&rigid)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert_eq!(differing, 0, "rest mesh disagrees with rigid texture or alpha edges");
    let vertices = &mut doc
        .scenes
        .get_mut(&scene_id)
        .unwrap()
        .characters
        .get_mut(&owner)
        .unwrap()
        .skins
        .get_mut(&back)
        .unwrap()
        .vertices;
    for index in [1, 4] {
        vertices[index].influences = vec![influence(a, 1.0)];
    }
    let edited = export(&doc, "edited");
    let sample = |pixels: &[u8], x: usize, y: usize| {
        let offset = frame_bytes + (y * 160 + x) * 4;
        <[u8; 4]>::try_from(&pixels[offset..offset + 4]).unwrap()
    };
    let color_at = |pixels: &[u8], x, y, expected: [u8; 4]| {
        let actual = sample(pixels, x, y);
        assert!(
            actual.into_iter().zip(expected).all(|(a, b)| a.abs_diff(b) < 25),
            "pixel ({x}, {y}): expected {expected:?}, got {actual:?}"
        );
    };
    // 16 px per world unit. At x=-1.5, the weighted checker remains on
    // its left half (seam x=-1); the edited checker is on the right (seam x=-2).
    // Sample both sides of the triangle diagonal away from texture boundaries.
    // Unit-intensity primaries encode to about 188 after the pinned tone map.
    color_at(&weighted, 56, 54, [188, 0, 0, 255]);
    color_at(&weighted, 56, 104, [0, 0, 188, 255]);
    color_at(&edited, 56, 54, [0, 188, 0, 255]);
    color_at(&edited, 56, 104, [188, 188, 0, 255]);
    for pixels in [&weighted, &edited] {
        color_at(pixels, 80, 80, [188, 0, 188, 255]); // rigid above back mesh
        color_at(pixels, 96, 80, [0, 188, 188, 255]); // front mesh above rigid
        color_at(pixels, 91, 60, [0, 188, 0, 255]); // bent mesh past rigid right edge
    }
    assert_eq!(
        sample(&rigid, 91, 60)[3],
        0,
        "the rigid control must leave this pixel clear"
    );
}

#[test]
fn weighted_mesh_cloak_round_trips_through_commands_and_renders_trimmed_art() {
    use anim_commands::{registry, CommandEnvelope, CommandProcessor};
    use anim_test_support::scenes::clip;

    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (document, objects) = clip::build(&repository).expect("contact clip");
    let (owner, art, weighted) = clip::weighted_cloak_binding(&repository, &document)
        .expect("mesh on trimmed cloak");
    let mut torso_only = weighted.clone();
    let torso = weighted.bindings[&art].bone;
    let control = torso_only.skins.get_mut(&art).unwrap();
    control.bones.retain(|entry| entry.bone == torso);
    for vertex in &mut control.vertices {
        vertex.influences.retain(|influence| influence.bone == torso);
        vertex.influences[0].weight = 1.0;
    }

    let directory = tempfile::tempdir().unwrap();
    let store = anim_assets::AssetStore::new(directory.path());
    for (hash, bytes) in objects {
        let object = store.object_path(&hash);
        std::fs::create_dir_all(object.parent().unwrap()).unwrap();
        std::fs::write(object, bytes).unwrap();
    }
    let sid = clip::scene_id();
    let mut processor = CommandProcessor::new(document);
    let mut run =
        |label: &str, binding: anim_project::schema::character::CharacterBinding| {
            let command = registry::command_from_value(&serde_json::json!({
                "type": "set_character_binding",
                "scene_id": sid,
                "owner": owner,
                "binding": binding,
            }))
            .expect("character command JSON");
            let envelope = CommandEnvelope::new(processor.document(), label, vec![command]);
            processor.apply(envelope).expect("apply weighted cloak command");
            let project = directory.path().join(format!("{label}.anim.json"));
            std::fs::write(
                &project,
                anim_project::canonical_json(processor.document()).unwrap(),
            )
            .unwrap();
            let reopened =
                anim_project::load_document(&project).expect("reopen weighted cloak");
            let saved = &reopened.scenes[&sid].characters[&owner].skins[&art];
            let authored = &binding.skins[&art];
            assert_eq!(saved.vertices, authored.vertices);
            assert_eq!(saved.triangles, authored.triangles);
            assert_eq!(saved.bones.len(), authored.bones.len());
            for (saved, authored) in saved.bones.iter().zip(&authored.bones) {
                assert_eq!(saved.bone, authored.bone);
                for (actual, expected) in saved
                    .inverse_bind
                    .m
                    .iter()
                    .flatten()
                    .zip(authored.inverse_bind.m.iter().flatten())
                {
                    assert!((actual - expected).abs() < 1e-12);
                }
            }
            let output = directory.path().join(format!("{label}.mov"));
            assert_export_adapter(&export_process(
                &project,
                &output,
                "86..87",
                ["640", "360"],
                &[],
            ));
            let pixels = decode_frames_rgba(&output);
            assert_eq!(pixels.len(), 640 * 360 * 4);
            processor.undo().expect("undo weighted cloak edit");
            assert!(processor.document().scenes[&sid].characters[&owner].skins.is_empty());
            pixels
        };
    let weighted = run("weighted-cloak", weighted);
    let torso_only = run("torso-only-cloak", torso_only);
    let changed = weighted
        .chunks_exact(4)
        .zip(torso_only.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 25))
        .count();
    assert!(changed > 32, "changing the hem weights only moved {changed} pixels");
    eprintln!("changing the cloak weights moved {changed} decoded pixels");
}

/// The artwork fixture with a full-face cel authored: `record` replaces the
/// root's flat artwork over frames 0..1 and the library maps `key` to the
/// test card. A rig is authored because strict mode refuses a faceless-rig
/// document rather than skipping the gate, and this document must reach the
/// gate, not the rig refusal.
fn strict_face_fixture(
    directory: &Path,
    key: anim_project::schema::face_override::FaceKey,
) -> std::path::PathBuf {
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, OverrideId,
    };
    use anim_project::schema::face_rig::{
        FaceChannel, FaceChannelId, FaceRig, FaceRigId, FaceZone, FACE_RIG_VERSION,
    };
    let project = artwork_fixture(directory);
    let mut doc = anim_project::load_document(&project).expect("fixture");
    let scene = doc.scenes.values_mut().next().expect("scene");
    let (root_id, root_node) =
        scene.nodes.iter_mut().find(|(_, n)| n.parent.is_none()).expect("root node");
    root_node.asset = Some(anim_core::AssetId::from_u128(1));
    doc.face.target_node = Some(*root_id);
    doc.face.rig = Some(FaceRig {
        id: FaceRigId::from_u64(1),
        version: FACE_RIG_VERSION,
        channels: vec![FaceChannel {
            id: FaceChannelId::from_u8(0),
            name: "jaw_open".into(),
            zone: FaceZone::Jaw,
            mirror: None,
        }],
        zones: vec![FaceZone::Jaw],
        mirrors: Vec::new(),
    });
    let cel = CelRef("testcard.png".into());
    doc.face.cels.insert(key, cel.clone());
    doc.face.insert_override(FaceCelOverride {
        id: OverrideId::from_u64(9),
        range: (anim_core::FramePos::from_f64(0.0), anim_core::FramePos::from_f64(1.0)),
        key,
        cel,
        layer: FaceCelLayer::Full,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask::ALL,
        priority: 1,
    });
    std::fs::write(&project, anim_project::canonical_json(&doc).expect("serialize"))
        .expect("save strict face doc");
    project
}

fn keyed_face_fade_fixture(
    directory: &Path,
) -> (std::path::PathBuf, anim_project::ProjectDocument) {
    use anim_character::face::stage::FaceSolveStage;
    use anim_core::{FramePos, Rational};
    use anim_project::schema::face_override::{FaceCelBlend, FaceKey};

    let project = strict_face_fixture(directory, FaceKey::simple(1, 0, 0));
    let mut doc = anim_project::load_document(&project).unwrap();
    authored_camera(
        &mut doc,
        189,
        "fade close-up",
        Rational::new(5, 1).unwrap(),
        &[(0, [0.0, 0.0, -5.0])],
    );
    let mut stage = FaceSolveStage::from_face_data(&doc.face).unwrap();
    let solution = stage.solve_with_framing(FramePos::zero(), 0.4, false, 0).unwrap();
    assert_eq!(solution.lod, anim_character::face::FaceLod::L0);
    let record = &mut doc.face.overrides[0];
    record.key = solution.solved_key;
    record.range.1 = FramePos::new(4, Rational::zero()).unwrap();
    record.blend = FaceCelBlend::CrossFade { frames: Rational::new(1, 1).unwrap() };
    doc.face.cels.entries.clear();
    doc.face.cels.insert(record.key, record.cel.clone());
    (project, doc)
}

#[test]
fn face_fade_endpoints_render_base_and_replacement_with_export_range_parity() {
    let directory = tempfile::tempdir().unwrap();
    let (project, mut doc) = keyed_face_fade_fixture(directory.path());
    let export = |doc: &anim_project::ProjectDocument, label, range| {
        std::fs::write(&project, anim_project::canonical_json(doc).unwrap()).unwrap();
        let out = directory.path().join(format!("{label}.mov"));
        assert_export_adapter(&export_process(
            &project,
            &out,
            range,
            ["64", "48"],
            &["--strict"],
        ));
        decode_frames_rgba(&out)
    };
    let full = export(&doc, "fade-full", "0..5");
    let partial = export(&doc, "fade-part", "1..5");
    doc.face.overrides.clear();
    let base = export(&doc, "fade-base", "0..1");
    let frame_bytes = 64 * 48 * 4;
    assert_eq!(full.len(), 5 * frame_bytes);
    assert_eq!(base.len(), frame_bytes);
    assert_eq!(&full[frame_bytes..], partial);
    assert_eq!(&full[..frame_bytes], base);
    assert_eq!(&full[4 * frame_bytes..], base);
    assert_ne!(
        &full[frame_bytes..2 * frame_bytes],
        base,
        "the full-weight cel should replace the base"
    );
}

#[test]
fn face_fade_zero_weight_still_refuses_strict_selection_and_missing_art() {
    use anim_project::schema::face_override::{CelRef, FaceKey, OverrideId};

    let directory = tempfile::tempdir().unwrap();
    let (project, doc) = keyed_face_fade_fixture(directory.path());
    let out = directory.path().join("existing.mov");
    let sentinel = b"previous export";
    std::fs::write(&out, sentinel).unwrap();
    let refuse = |doc: &anim_project::ProjectDocument, diagnostic| {
        std::fs::write(&project, anim_project::canonical_json(doc).unwrap()).unwrap();
        let (ok, error) = run_export_at_frames(&project, &out, "0..1", &["--strict"]);
        assert!(!ok && error.contains(diagnostic), "{error}");
        assert_eq!(std::fs::read(&out).unwrap(), sentinel);
    };

    let mut wrong_key = doc.clone();
    let record = &mut wrong_key.face.overrides[0];
    let invalid_key = FaceKey::simple(200, 0, 0);
    assert_ne!(invalid_key, record.key);
    wrong_key.face.cels.entries.clear();
    record.key = invalid_key;
    wrong_key.face.cels.insert(record.key, record.cel.clone());
    refuse(&wrong_key, "missing L0 cel key blocks strict export");

    let mut no_art = doc.clone();
    let record = &mut no_art.face.overrides[0];
    record.cel = CelRef("missing-fade-art.png".into());
    no_art.face.cels.insert(record.key, record.cel.clone());
    refuse(&no_art, "which no asset in the manifest carries");

    let mut ambiguous = doc;
    let mut tied = ambiguous.face.overrides[0].clone();
    tied.id = OverrideId::from_u64(10);
    ambiguous.face.insert_override(tied);
    refuse(&ambiguous, "at priority-top");
}

#[test]
fn face_fade_intermediate_pixels_match_linear_reference_and_range_export() {
    use anim_assets::{AssetKind, AssetManifestEntry, AssetStore, ContentHash};
    use anim_core::{AssetId, Rational};
    use anim_project::schema::face_override::{CelRef, FaceCelBlend};

    let directory = tempfile::tempdir().unwrap();
    let (project, mut doc) = keyed_face_fade_fixture(directory.path());
    let store = AssetStore::new(directory.path());
    for (id, name, rgba) in
        [(51, "fade-red.png", [255, 0, 0, 255]), (52, "fade-blue.png", [0, 0, 255, 255])]
    {
        let png = anim_test_support::png::png_rgba8(2, 2, &rgba.repeat(4));
        let hash = ContentHash(*blake3::hash(&png).as_bytes());
        let object = store.object_path(&hash);
        std::fs::create_dir_all(object.parent().unwrap()).unwrap();
        std::fs::write(object, &png).unwrap();
        doc.assets
            .insert(
                AssetManifestEntry::new(
                    AssetId::from_u128(id),
                    hash,
                    png.len() as u64,
                    AssetKind::Image,
                    1,
                    vec![],
                    name.into(),
                )
                .unwrap(),
            )
            .unwrap();
    }
    doc.scenes
        .values_mut()
        .next()
        .unwrap()
        .nodes
        .get_mut(&doc.face.target_node.unwrap())
        .unwrap()
        .asset = Some(AssetId::from_u128(51));
    doc.face.overrides[0].cel = CelRef("fade-blue.png".into());
    doc.face.cels.insert(doc.face.overrides[0].key, doc.face.overrides[0].cel.clone());
    doc.face.overrides[0].blend =
        FaceCelBlend::CrossFade { frames: Rational::new(2, 1).unwrap() };
    std::fs::write(&project, anim_project::canonical_json(&doc).unwrap()).unwrap();
    let export = |label, range| {
        let out = directory.path().join(format!("{label}.mov"));
        assert_export_adapter(&export_process(
            &project,
            &out,
            range,
            ["64", "48"],
            &["--strict"],
        ));
        decode_frames_rgba(&out)
    };
    let full = export("fade-mixed-full", "0..5");
    let partial = export("fade-mixed-partial", "1..3");
    const FRAME: usize = 64 * 48 * 4;
    assert_eq!(full.len(), 5 * FRAME);
    assert_eq!(&full[FRAME..3 * FRAME], partial);

    // Independent lossless RGB reference: blend linear primaries, apply
    // Reinhard once, then encode sRGB. Compare interior texels to allow for
    // ProRes quantization and avoid sharp silhouette edges.
    let encode = |linear: f64| {
        let toned = linear / (1.0 + linear);
        let srgb = if toned <= 0.0031308 {
            12.92 * toned
        } else {
            1.055 * toned.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u8
    };
    let mut max_error = 0;
    for (frame, weight) in [0.0, 0.5, 1.0, 0.5, 0.0].into_iter().enumerate() {
        let reference = [encode(1.0 - weight), 0, encode(weight), 255];
        for (y, x) in (22..26).flat_map(|y| (30..34).map(move |x| (y, x))) {
            let pixel = &full[frame * FRAME + (y * 64 + x) * 4..][..4];
            let error =
                pixel.iter().zip(reference).map(|(a, b)| a.abs_diff(b)).max().unwrap();
            max_error = max_error.max(error);
            assert!(
                error <= 5,
                "frame {frame} ({x}, {y}): {pixel:?} differs from {reference:?}"
            );
        }
    }
    eprintln!("face fade ProRes interior differs by at most {max_error} RGBA8 levels from the lossless reference");
}

#[test]
fn strict_export_refuses_an_unresolved_l0_key_where_default_mode_draws() {
    use anim_character::face::stage::FaceSolveStage;
    use anim_core::FramePos;
    let directory = tempfile::tempdir().expect("directory");
    let authored = anim_project::schema::face_override::FaceKey::simple(1, 0, 0);
    let project = strict_face_fixture(directory.path(), authored);

    // The coincidence guard: the SOLVED key must differ from the authored one,
    // or this fixture proves nothing. Computed from the same stage the CLI
    // runs, not hand-derived.
    let doc = anim_project::load_document(&project).expect("load");
    let mut stage = FaceSolveStage::from_face_data(&doc.face).expect("stage exists");
    let solved = stage.solve_at(FramePos::from_f64(0.0)).expect("solve").solved_key;
    assert_ne!(
        solved, authored,
        "the solved key coincidentally equals the authored one - the refusal \
         fixture no longer exercises the gate"
    );

    let out = directory.path().join("strict-refuse.mov");
    let (ok, err) = run_export_raw(&project, &out, &["--strict"]);
    assert!(
        !ok,
        "--strict exported a close-up whose solved L0 key ({solved:?}) is not \
         in the library - spec §41 says it must be refused"
    );
    assert!(
        err.contains("missing L0 cel key blocks strict export"),
        "the refusal did not quote the spec sentence: {err}"
    );

    // The pairing: the ONLY difference is the flag. Default mode keeps drawing
    // exactly as every certified run before #29 did.
    let (plain_ok, plain_err) = run_export_raw(&project, &out, &[]);
    assert!(plain_ok, "default mode regressed: {plain_err}");
}

#[test]
fn strict_export_passes_when_the_library_holds_the_solved_key() {
    use anim_character::face::stage::FaceSolveStage;
    use anim_core::FramePos;
    let directory = tempfile::tempdir().expect("directory");
    // Ask the stage first, author what it will solve, then run strict.
    let probe = strict_face_fixture(
        directory.path(),
        anim_project::schema::face_override::FaceKey::simple(1, 0, 0),
    );
    let solved = {
        let doc = anim_project::load_document(&probe).expect("load");
        FaceSolveStage::from_face_data(&doc.face)
            .expect("stage")
            .solve_at(FramePos::from_f64(0.0))
            .expect("solve")
            .solved_key
    };
    let pass_dir = directory.path().join("pass");
    std::fs::create_dir_all(&pass_dir).expect("pass dir");
    let project = strict_face_fixture(&pass_dir, solved);
    let out = directory.path().join("strict-pass.mov");
    let (ok, err) = run_export_raw(&project, &out, &["--strict"]);
    assert!(
        ok,
        "the solved key {solved:?} was authored into the library and \
                 the cel library entry, yet --strict refused: {err}"
    );
    let _ = std::fs::remove_file(&out);
}

#[test]
fn strict_over_an_empty_face_is_byte_identical_to_default() {
    // The flag must not be able to move the default path at all: same binary,
    // same fixture with NO face data, same output name, two runs - the only
    // difference is --strict, and an empty face makes it a documented no-op
    // (face_strict = strict && !face.is_empty()).
    let directory = tempfile::tempdir().expect("directory");
    let project = animated_fixture(directory.path());
    let out = directory.path().join("emptyface.mov");
    let (a_ok, a_err) = run_export_raw(&project, &out, &[]);
    assert!(a_ok, "default export of the plain fixture failed: {a_err}");
    let without =
        blake3::hash(&std::fs::read(&out).expect("artifact")).to_hex().to_string();
    let (b_ok, b_err) = run_export_raw(&project, &out, &["--strict"]);
    assert!(b_ok, "--strict over an empty face failed: {b_err}");
    let with = blake3::hash(&std::fs::read(&out).expect("artifact")).to_hex().to_string();
    assert_eq!(
        without, with,
        "--strict moved bytes on a face-less document - the flag is not a no-op \
         where the spec gives it nothing to check"
    );
}

/// One export, decoded to RGBA, counted for the test card's three saturated
/// quadrants plus solid cyan — the colour the partial-cull test gives its
/// bound part node, chosen because it matches NONE of the card buckets.
#[derive(Debug)]
struct CardCount {
    distinct: usize,
    red: usize,
    green: usize,
    blue: usize,
    cyan: usize,
}

fn count_card_colours(
    root: &Path,
    project: &Path,
    workdir: &Path,
    label: &str,
) -> CardCount {
    let destination = workdir.join(format!("{label}.mov"));
    let output = Command::new(env!("CARGO_BIN_EXE_anim_headless"))
        .current_dir(root)
        .args(["export", "--project"])
        .arg(project)
        .arg("--output")
        .arg(&destination)
        .args([
            "--frames",
            "0..2",
            "--width",
            "64",
            "--height",
            "48",
            "--codec",
            "prores-mov",
            "--quality",
            "high",
            "--alpha",
            "keep",
            "--timeout",
            "120",
            "--overwrite",
        ])
        .output()
        .expect("run production binary");
    assert!(
        output.status.success(),
        "{label}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-map", "0:v:0", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output()
        .expect("decode pixels");
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));

    let mut distinct: Vec<[u8; 3]> = Vec::new();
    let (mut red, mut green, mut blue, mut cyan) = (0usize, 0usize, 0usize, 0usize);
    let mut pixels = 0usize;
    let (rgba_rows, tail) = decoded.stdout.as_chunks::<4>();
    assert!(
        tail.is_empty(),
        "{label}: the decoded stream is not a whole number of RGBA pixels - {tail:?} \
         bytes left over, so every count below is short by an unknown amount"
    );
    for px in rgba_rows {
        let rgb = [px[0], px[1], px[2]];
        pixels += 1;
        if !distinct.contains(&rgb) && distinct.len() < 4096 {
            distinct.push(rgb);
        }
        // Saturated-quadrant tests, deliberately tolerant: ProRes 4444 is lossy
        // and the pipeline encodes to sRGB, so the assertion is about WHICH
        // colours appear, not their exact byte values.
        if rgb[0] > 120 && rgb[1] < 80 && rgb[2] < 80 {
            red += 1;
        } else if rgb[1] > 120 && rgb[0] < 80 && rgb[2] < 80 {
            green += 1;
        } else if rgb[2] > 120 && rgb[0] < 80 && rgb[1] < 80 {
            blue += 1;
        } else if rgb[1] > 120 && rgb[2] > 120 && rgb[0] < 80 {
            cyan += 1;
        }
    }
    assert_eq!(
        pixels,
        64 * 48 * 2,
        "the decode covers {pixels} pixels; --frames 0..2 at 64x48 is {} - a shorter \
         decode would make every colour count below pass on fewer pixels than the \
         fixture publishes",
        64 * 48 * 2
    );
    CardCount { distinct: distinct.len(), red, green, blue, cyan }
}

/// The `animated_fixture` scene, but with its node's image asset replaced by a
/// 4x4 four-quadrant test card PNG written by `anim_test_support::png`.
fn authored_camera(
    document: &mut anim_project::ProjectDocument,
    id: u128,
    name: &str,
    height: anim_core::Rational,
    positions: &[(i64, [f32; 3])],
) {
    use anim_project::schema::camera::{AuthoredCamera, CameraKey, ProjectionMode};
    let scene = document.scenes.values_mut().next().unwrap();
    let node = scene.nodes.values_mut().find(|n| n.asset.is_some()).unwrap();
    node.properties.remove(anim_scene::hierarchy::PROPERTY_TRANSLATION_X);
    scene.springs.clear();
    scene.emitters.clear();
    let id = anim_core::NodeId::from_u128(id);
    scene.nodes.insert(
        id,
        anim_project::NodeData {
            name: name.into(),
            parent: None,
            asset: None,
            properties: [(
                anim_project::property::PROPERTY_CAMERA.into(),
                anim_project::PropertyTrack {
                    default: Some(anim_project::PropertyValue::Bool(true)),
                    keys: vec![],
                },
            )]
            .into(),
        },
    );
    scene.authored_cameras.insert(
        id,
        AuthoredCamera {
            plan: None,
            projection: ProjectionMode::Orthographic,
            ortho_height: height,
            near: 0.1,
            far: 100.0,
            close_up: false,
            movement: None,
            keys: positions
                .iter()
                .map(|&(at, position)| CameraKey {
                    at: anim_core::FramePos::new(at, anim_core::Rational::zero()).unwrap(),
                    position,
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    roll: 0.0,
                    fov_vertical: anim_core::Rational::new(90, 1).unwrap(),
                    easing: anim_project::Easing::Linear,
                })
                .collect(),
        },
    );
}

fn authored_camera_cut(document: &mut anim_project::ProjectDocument, at: f64, name: &str) {
    document.scenes.values_mut().next().unwrap().markers.push(anim_project::SceneMarker {
        name: name.into(),
        kind: anim_project::MarkerKind::Cut,
        at: anim_core::FramePos::from_f64(at),
        rig_override: None,
    });
}

#[test]
fn authored_pan_and_cut_reach_pixels_in_landscape_and_portrait() {
    let directory = tempfile::tempdir().unwrap();
    let project = artwork_fixture(directory.path());
    let mut document = anim_project::load_document(&project).unwrap();
    let height = anim_core::Rational::new(8, 1).unwrap();
    authored_camera(
        &mut document,
        1,
        "pan",
        height,
        &[(0, [0.0, 0.0, -5.0]), (2, [2.0, 0.0, -5.0])],
    );
    authored_camera(&mut document, 2, "hold", height, &[(0, [-1.0, 0.0, -5.0])]);
    authored_camera_cut(&mut document, 2.0, "hold");
    std::fs::write(&project, anim_project::canonical_json(&document).unwrap()).unwrap();
    for (extent, width, output_height) in [(["96", "54"], 96, 54), (["54", "96"], 54, 96)] {
        let output = directory.path().join(format!("pan-{width}.mov"));
        let (ok, error) = run_export_with_extent(&project, &output, "0..4", extent, &[]);
        assert!(ok, "{error}");
        let rgba = decode_frames_rgba(&output);
        let mut centers = Vec::new();
        for frame in rgba.chunks_exact(width * output_height * 4) {
            let (pixels, remainder) = frame.as_chunks::<4>();
            assert!(remainder.is_empty());
            let xs = pixels
                .iter()
                .enumerate()
                .filter_map(|(at, p)| (p[3] > 220).then_some(at % width))
                .collect::<Vec<_>>();
            assert!(!xs.is_empty(), "camera clipped the whole card");
            centers
                .push((xs.iter().min().unwrap() + xs.iter().max().unwrap()) as f64 * 0.5);
        }
        let expected = output_height as f64 / 8.0;
        assert_eq!(centers.len(), 4);
        assert!((centers[0] - (width as f64 - 1.0) * 0.5).abs() <= 1.0, "{centers:?}");
        assert!((centers[0] - centers[1] - expected).abs() <= 1.0, "{centers:?}");
        assert!((centers[2] - centers[0] - expected).abs() <= 1.0, "{centers:?}");
        assert_eq!(centers[2], centers[3], "held shot moved");
    }
}

#[test]
fn two_shot_range_matches_decoded_full_export() {
    use anim_core::{FramePos, NodeId, Rational};
    use anim_project::schema::camera::{ShotTransitionV1, ShotV1};
    let directory = tempfile::tempdir().unwrap();
    let project = artwork_fixture(directory.path());
    let mut document = anim_project::load_document(&project).unwrap();
    let height = Rational::new(4, 1).unwrap();
    authored_camera(&mut document, 1, "outgoing", height, &[(0, [-0.7, 0.0, -5.0])]);
    authored_camera(&mut document, 2, "incoming", height, &[(0, [0.7, 0.0, -5.0])]);
    let shot = |id, start, end, transition_out| ShotV1 {
        id: NodeId::from_u128(id).0,
        camera: NodeId::from_u128(id),
        start: FramePos::from_f64(start),
        end: FramePos::from_f64(end),
        priority: 0,
        transition_out,
        simulate_when_inactive: false,
        rig_override: None,
    };
    document.scenes.values_mut().next().unwrap().shot_board.shots = vec![
        shot(
            1,
            0.0,
            4.0,
            Some(ShotTransitionV1::CrossFade { duration: Rational::new(2, 1).unwrap() }),
        ),
        shot(2, 2.0, 6.0, None),
    ];
    std::fs::write(&project, anim_project::canonical_json(&document).unwrap()).unwrap();
    let full = directory.path().join("full.mov");
    let partial = directory.path().join("partial.mov");
    for (destination, range) in [(&full, "0..6"), (&partial, "3..5")] {
        let (ok, error) =
            run_export_with_extent(&project, destination, range, ["96", "54"], &[]);
        assert!(ok, "{error}");
    }
    let bytes_per_frame = 96 * 54 * 4;
    let complete = decode_frames_rgba(&full);
    let frames: Vec<_> = complete.chunks_exact(bytes_per_frame).collect();
    assert_eq!(frames.len(), 6);
    assert_ne!(frames[3], frames[2], "midpoint equals outgoing endpoint");
    assert_ne!(frames[3], frames[4], "midpoint equals incoming endpoint");
    assert_eq!(
        decode_frames_rgba(&partial),
        complete[3 * bytes_per_frame..5 * bytes_per_frame]
    );
}

#[test]
fn camera_lod_drives_strict_export_and_preserves_range_hysteresis() {
    use anim_core::Rational;
    use anim_project::schema::face_override::FaceKey;
    let directory = tempfile::tempdir().unwrap();
    let project = strict_face_fixture(directory.path(), FaceKey::simple(1, 0, 0));
    let mut document = anim_project::load_document(&project).unwrap();
    let pose = [(0, [0.0, 0.0, -5.0])];
    authored_camera(&mut document, 1, "wide", Rational::new(14, 1).unwrap(), &pose);
    // 2/10.25 is below the L0 promotion threshold and inside the L0
    // retention band. A fresh L0 solver would refuse at frame 1.
    authored_camera(&mut document, 2, "band", Rational::new(41, 4).unwrap(), &pose);
    authored_camera(&mut document, 3, "close", Rational::new(5, 1).unwrap(), &pose);
    authored_camera_cut(&mut document, 1.0, "band");
    authored_camera_cut(&mut document, 2.0, "close");
    document.face.overrides[0].range.1 = anim_core::FramePos::from_f64(2.0);
    std::fs::write(&project, anim_project::canonical_json(&document).unwrap()).unwrap();
    let full = directory.path().join("wide.mov");
    let subrange = directory.path().join("band.mov");
    for (output, frames) in [(&full, "0..2"), (&subrange, "1..2")] {
        let (ok, error) = run_export_at_frames(&project, output, frames, &["--strict"]);
        assert!(ok, "{frames}: {error}");
    }
    assert_eq!(&decode_frames_rgba(&full)[64 * 48 * 4..], decode_frames_rgba(&subrange));
    let close = directory.path().join("close.mov");
    let (ok, error) = run_export_at_frames(&project, &close, "2..3", &["--strict"]);
    assert!(!ok && error.contains("missing L0 cel key blocks strict export"), "{error}");
    assert!(!close.exists());

    // With the exact solved key present, the close-up draws the colorful
    // cel. The wide shot uses the target's white base artwork.
    let mut stage =
        anim_character::face::stage::FaceSolveStage::from_face_data(&document.face)
            .unwrap();
    let solution = stage
        .solve_with_framing(anim_core::FramePos::from_f64(2.0), 0.4, false, 0)
        .unwrap();
    assert_eq!(solution.lod, anim_character::face::FaceLod::L0);
    document.face.overrides[0].key = solution.solved_key;
    document.face.cels.insert(solution.solved_key, document.face.overrides[0].cel.clone());
    std::fs::write(&project, anim_project::canonical_json(&document).unwrap()).unwrap();
    let (ok, error) = run_export_at_frames(&project, &close, "0..3", &["--strict"]);
    assert!(ok, "{error}");
    let pixels = decode_frames_rgba(&close);
    let red_pixels = |rgba: &[u8]| {
        let (pixels, remainder) = rgba.as_chunks::<4>();
        assert!(remainder.is_empty());
        pixels.iter().filter(|p| p[3] > 220 && p[0] > 160 && p[1] < 90 && p[2] < 90).count()
    };
    assert_eq!(red_pixels(&pixels[..64 * 48 * 4]), 0);
    assert!(red_pixels(&pixels[2 * 64 * 48 * 4..]) > 5);
}

#[test]
fn authored_perspective_camera_side_selects_the_matching_cel_in_pixels() {
    use anim_core::{AssetId, FramePos, Rational};
    use anim_project::schema::camera::ProjectionMode;
    use anim_project::schema::face_override::{CelRef, FaceKey, OverrideId};

    let directory = tempfile::tempdir().unwrap();
    let project = strict_face_fixture(directory.path(), FaceKey::simple(0, 0, 0));
    let mut document = anim_project::load_document(&project).unwrap();
    authored_camera(
        &mut document,
        1,
        "side change",
        Rational::new(5, 1).unwrap(),
        &[(0, [-0.6, 0.0, -4.0]), (1, [0.6, 0.0, -4.0])],
    );
    document
        .scenes
        .values_mut()
        .next()
        .unwrap()
        .authored_cameras
        .get_mut(&anim_core::NodeId::from_u128(1))
        .unwrap()
        .projection = ProjectionMode::Perspective;

    let png = anim_test_support::png::png_rgba8(1, 1, &[255, 0, 255, 255]);
    let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
    let store = anim_assets::AssetStore::new(directory.path());
    let object = store.object_path(&hash);
    std::fs::create_dir_all(object.parent().unwrap()).unwrap();
    std::fs::write(&object, &png).unwrap();
    document
        .assets
        .insert(
            anim_assets::AssetManifestEntry::new(
                AssetId::from_u128(43),
                hash,
                png.len() as u64,
                anim_assets::AssetKind::Image,
                1,
                vec![],
                "right-side.png".into(),
            )
            .unwrap(),
        )
        .unwrap();

    let mut stage =
        anim_character::face::stage::FaceSolveStage::from_face_data(&document.face)
            .unwrap();
    let left =
        stage.solve_with_framing(FramePos::zero(), 0.25, true, 0).unwrap().solved_key;
    let right = stage
        .solve_with_framing(FramePos::from_f64(1.0), 0.25, true, 1)
        .unwrap()
        .solved_key;
    document.face.cels.insert(left, CelRef("testcard.png".into()));
    document.face.cels.insert(right, CelRef("right-side.png".into()));
    document.face.overrides[0].key = left;
    let mut right_record = document.face.overrides[0].clone();
    right_record.id = OverrideId::from_u64(10);
    right_record.key = right;
    right_record.cel = CelRef("right-side.png".into());
    document.face.insert_override(right_record);
    std::fs::write(&project, anim_project::canonical_json(&document).unwrap()).unwrap();

    let out = directory.path().join("sides.mov");
    let (ok, error) = run_export_at_frames(&project, &out, "0..2", &["--strict"]);
    assert!(ok, "{error}");
    let pixels = decode_frames_rgba(&out);
    let magenta_count = |rgba: &[u8]| {
        let (pixels, remainder) = rgba.as_chunks::<4>();
        assert!(remainder.is_empty());
        pixels
            .iter()
            .filter(|p| p[3] > 220 && p[0] > 160 && p[1] < 90 && p[2] > 160)
            .count()
    };
    let (left, right) = pixels.split_at(64 * 48 * 4);
    assert_eq!(magenta_count(left), 0);
    assert!(magenta_count(right) > 20);
}

fn artwork_fixture(root: &Path) -> std::path::PathBuf {
    let path = animated_fixture(root);
    let mut document = anim_project::load_document(&path).expect("load fixture");
    let (width, height, pixels) = anim_test_support::png::test_card();
    let png = anim_test_support::png::png_rgba8(width, height, &pixels);
    let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
    let card_id = anim_core::AssetId::from_u128(42);
    let entry = anim_assets::AssetManifestEntry::new(
        card_id,
        hash,
        png.len() as u64,
        anim_assets::AssetKind::Image,
        1,
        vec![],
        "testcard.png".into(),
    )
    .expect("card asset");
    document.assets.insert(entry).expect("card manifest");
    let store = anim_assets::AssetStore::new(root);
    let object = store.object_path(&hash);
    std::fs::create_dir_all(object.parent().expect("object parent")).expect("store");
    std::fs::write(&object, &png).expect("card bytes");

    let scene = document.scenes.values_mut().next().expect("scene");
    let node = scene.nodes.values_mut().find(|n| n.parent.is_none()).expect("root node");
    node.asset = Some(card_id);
    let bytes = anim_project::canonical_json(&document).expect("canonical bytes");
    std::fs::write(&path, bytes).expect("write fixture");
    path
}

fn paged_artwork_fixture(root: &Path) -> std::path::PathBuf {
    let path = artwork_fixture(root);
    let mut document = anim_project::load_document(&path).expect("load fixture");
    let store = anim_assets::AssetStore::new(root);
    let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 0, 255, 255]];
    for (offset, color) in colors.into_iter().enumerate() {
        let pixels = color.repeat(1024 * 3000);
        let png = anim_test_support::png::png_rgba8_srgb(1024, 3000, &pixels);
        let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
        let id = anim_core::AssetId::from_u128(100 + offset as u128);
        let entry = anim_assets::AssetManifestEntry::new(
            id,
            hash,
            png.len() as u64,
            anim_assets::AssetKind::Image,
            1,
            vec![],
            format!("page-{offset}.png"),
        )
        .expect("paged artwork asset");
        document.assets.insert(entry).expect("paged artwork manifest");
        let object = store.object_path(&hash);
        std::fs::create_dir_all(object.parent().expect("object parent")).expect("store");
        std::fs::write(&object, &png).expect("paged artwork bytes");
    }
    let scene = document.scenes.values_mut().next().expect("scene");
    let root_node =
        scene.nodes.values_mut().find(|node| node.parent.is_none()).expect("root node");
    root_node.asset = Some(anim_core::AssetId::from_u128(103));
    std::fs::write(
        &path,
        anim_project::canonical_json(&document).expect("canonical paged artwork"),
    )
    .expect("write paged artwork fixture");
    path
}

fn audio_bearing_fixture(root: &Path) -> std::path::PathBuf {
    let path = animated_fixture(root);
    let mut document = anim_project::load_document(&path).expect("load fixture");

    // 48 kHz stereo, 8000 sample frames = exactly the four frames this test
    // exports (4 x 2000). The first version carried 240 frames and the original
    // assertion "most bytes are non-zero" failed for the RIGHT reason: spec 17.7
    // says an exhausted non-looping source contributes silence, so 7760 of the
    // 8000 frames were correctly empty. Covering the range removes that confound,
    // and the ramp below is what makes saturation and up-mono detectable.
    let mut wav: Vec<u8> = Vec::new();
    let frames = 8_000usize;
    let data_len = frames * 4;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&192_000u32.to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data_len as u32).to_le_bytes());
    for i in 0..frames {
        // Chosen so the ramp stays inside i16 across the WHOLE 8000 frames: the
        // first draft multiplied by 120, which overflows at frame 273 and panicked
        // in the fixture builder, not in the code under test. Left rises to 32000,
        // right falls to -24000, and the two channels are independent, so an
        // up-mono mix cannot pass the assertions downstream.
        let left = (i as i32 * 4) as i16;
        let right = (i as i32 * -3) as i16;
        wav.extend_from_slice(&left.to_le_bytes());
        wav.extend_from_slice(&right.to_le_bytes());
    }

    let hash = anim_assets::ContentHash(*blake3::hash(&wav).as_bytes());
    let audio_id = anim_core::AssetId::from_u128(7);
    let entry = anim_assets::AssetManifestEntry::new(
        audio_id,
        hash,
        wav.len() as u64,
        anim_assets::AssetKind::Audio,
        1,
        vec![],
        "footstep.wav".into(),
    )
    .expect("audio asset");
    document.assets.insert(entry).expect("audio manifest");
    let store = anim_assets::AssetStore::new(root);
    let object = store.object_path(&hash);
    std::fs::create_dir_all(object.parent().expect("object parent")).expect("store");
    std::fs::write(&object, &wav).expect("wav bytes");

    let scene = document.scenes.values_mut().next().expect("scene");
    let source_node = *scene.nodes.keys().next().expect("a node");
    scene.events.insert(
        anim_core::EventDefinitionId::from_u128(900),
        anim_project::EventDefinition {
            name: "footstep".into(),
            kind: anim_project::EventKind::Cue,
            priority: 0,
            source: source_node,
            asset: Some(audio_id),
            times: vec![anim_core::Rational::zero()],
            params: Default::default(),
        },
    );

    let bytes = anim_project::canonical_json(&document).expect("canonical bytes");
    std::fs::write(&path, bytes).expect("write fixture");
    path
}

fn ffmpeg_path() -> std::path::PathBuf {
    std::path::PathBuf::from("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffmpeg.exe")
}

fn combat_cue_fixture(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    use anim_core::{
        AssetId, EmitterSettings, EventDefinitionId, FramePos, FrameRate, NodeId, Rational,
        SceneId,
    };
    use anim_project::schema::{character::*, combat::*};
    use anim_project::{
        EventDefinition, EventKind, NodeData, ProjectDocument, PropertyTrack,
        PropertyValue, SceneData,
    };
    use uuid::Uuid;

    let mut document = ProjectDocument::new(FrameRate::new(24, 1).unwrap());
    document.simulation.ticks_per_frame = 3; // frame 3.5 falls strictly between ticks
    document.simulation.gravity = [0.0; 3];
    let mut scene = SceneData::new("contact audio and spark");
    let rat = |n, d| Rational::new(n, d).unwrap();
    let mark = FramePos::new(3, rat(1, 2)).unwrap();
    let time = document.frame_rate.time_of(mark).unwrap();
    let node = |name: &str, parent| NodeData {
        name: name.into(),
        parent,
        asset: None,
        properties: Default::default(),
    };
    for i in 0..2 {
        let owner = NodeId::from_u128(100 + i);
        let bone = NodeId::from_u128(110 + i);
        let rig = Uuid::from_u128(120 + i);
        let participant = Uuid::from_u128(130 + i);
        scene.nodes.insert(owner, node("participant", None));
        scene.nodes.insert(bone, node("pivot", Some(owner)));
        scene.characters.insert(
            owner,
            CharacterBinding {
                version: CHARACTER_SCHEMA_VERSION,
                rig_id: rig,
                root: bone,
                bones: [(
                    bone,
                    CharacterBone {
                        parent: None,
                        rest: BoneRest { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 },
                        length: 1.0,
                        limit: WireJointLimit::Free,
                        deform: true,
                    },
                )]
                .into(),
                sockets: Default::default(),
                bindings: Default::default(),
                chains: Default::default(),
                targets: Default::default(),
                contacts: Default::default(),
                pelvis_correction_limit_world: 0.0,
                skins: BTreeMap::new(),
                mechanic: None,
                face: None,
            },
        );
        scene.combat.participants.insert(
            participant,
            WireParticipant { id: participant, entity: owner, rig, root_override: None },
        );
    }

    let prop = NodeId::from_u128(140);
    let emitter = NodeId::from_u128(141);
    let weapon = Uuid::from_u128(142);
    let trajectory = Uuid::from_u128(143);
    let audio = EventDefinitionId::from_u128(144);
    let effect = EventDefinitionId::from_u128(145);
    let sequence = Uuid::from_u128(146);
    let action = Uuid::from_u128(147);
    let contact = Uuid::from_u128(148);
    let asset = AssetId::from_u128(149);
    let mut prop_node = node("authored prop", None);
    prop_node.properties.insert(
        "translation_x".into(),
        PropertyTrack::new(Some(PropertyValue::Float(-4.0))),
    );
    scene.nodes.insert(prop, prop_node);
    let mut effect_node = node("spark", Some(prop));
    effect_node.properties.insert(
        anim_project::property::PROPERTY_EVENT_EMITTER.into(),
        PropertyTrack::new(Some(PropertyValue::Bool(true))),
    );
    scene.nodes.insert(emitter, effect_node);
    scene.emitters.insert(
        emitter,
        EmitterSettings {
            spawn_rate: 0.0,
            initial_speed: 0.0,
            lifetime_ticks: 40,
            size: 1.0,
        },
    );
    scene.combat.weapons.insert(
        weapon,
        WireWeapon {
            id: weapon,
            entity: prop,
            owner: Uuid::from_u128(130),
            anchors: Vec::new(),
            collision: Vec::new(),
            trail: WireTrailSpec { enabled: false, ..WireTrailSpec::default() },
            tip: [1.0, 0.0],
        },
    );
    scene.combat.trajectories.insert(
        trajectory,
        vec![WireTrajectoryKey {
            at: FramePos::zero(),
            pose: WireLocalTransform { x: 1.5, y: 0.0, rotation: 0.0, depth: 0.0 },
            scale: [1.0; 2],
        }],
    );
    scene.combat.weapon_tracks.insert(
        weapon,
        WireWeaponTrack {
            weapon,
            state: WireAttachState::Detached { trajectory: Some(trajectory) },
            action: WireWeaponAction::Idle,
            override_pose: None,
            blend_start: None,
            blend_trajectory: None,
        },
    );
    scene.events.insert(
        audio,
        EventDefinition {
            name: "contact waveform".into(),
            kind: EventKind::Cue,
            priority: 0,
            source: prop,
            asset: Some(asset),
            times: vec![time], // same explicit time must not schedule a second cue
            params: [("gain".into(), PropertyValue::Float(0.5))].into(),
        },
    );
    scene.events.insert(
        effect,
        EventDefinition {
            name: "contact spark".into(),
            kind: EventKind::Spawn,
            priority: 0,
            source: emitter,
            asset: None,
            times: vec![time],
            params: Default::default(),
        },
    );
    scene.combat.sequences.insert(
        sequence,
        WireCombatSequence {
            id: sequence,
            participants: vec![Uuid::from_u128(130), Uuid::from_u128(131)],
            actions: [(
                action,
                WireActionRecord {
                    id: action,
                    participant: Uuid::from_u128(130),
                    weapon,
                    start: FramePos::zero(),
                    // Authored durations are frame units: 6 frames is the
                    // same real time as the old 1/4 second at 24 fps and
                    // covers the marker at frame 3.5.
                    duration: rat(6, 1),
                    kind: WireWeaponAction::Ready,
                },
            )]
            .into(),
            contacts: [(
                contact,
                WireContactMarker {
                    id: contact,
                    at: mark,
                    // 2 frames == the old 1/12 second at 24 fps.
                    duration: rat(2, 1),
                    attacker: WireAttackerPoint {
                        weapon,
                        bone: Uuid::from_u128(110),
                        position: [1.0, 0.0],
                    },
                    target: WireTargetPoint {
                        participant: Uuid::from_u128(131),
                        bone: Uuid::from_u128(111),
                        position: [0.0; 2],
                    },
                    reaction: None,
                    effect_cue: Some(effect.0),
                    audio_cue: Some(audio.0),
                },
            )]
            .into(),
            timing_links: Vec::new(),
            auto_resolve: false,
            correction_limits: None,
        },
    );
    document.scenes.insert(SceneId::from_u128(99), scene);

    // 3000 nonzero stereo frames. Both channels have an onset and keep their
    // independent ramps across the export boundary at sample 8000.
    let data_len = 3000 * 4u32;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&192_000u32.to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..3000i16 {
        wav.extend_from_slice(&(2000 + 2 * i).to_le_bytes());
        wav.extend_from_slice(&(-4000 - 2 * i).to_le_bytes());
    }
    let hash = anim_assets::ContentHash(*blake3::hash(&wav).as_bytes());
    let entry = anim_assets::AssetManifestEntry::new(
        asset,
        hash,
        wav.len() as u64,
        anim_assets::AssetKind::Audio,
        1,
        vec![],
        "contact.wav".into(),
    )
    .unwrap();
    document.assets.insert(entry).unwrap();
    let object = anim_assets::AssetStore::new(root).object_path(&hash);
    std::fs::create_dir_all(object.parent().unwrap()).unwrap();
    std::fs::write(&object, wav).unwrap();
    let project = root.join("combat.anim.json");
    anim_project::save_atomic(&document, &project).unwrap();
    (project, object)
}

fn contact_pcm(path: &Path) -> Vec<u8> {
    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-f", "s16le", "pipe:1"])
        .output()
        .unwrap();
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    decoded.stdout
}

#[test]
fn combat_cue_overlaps_subrange() {
    let root = tempfile::tempdir().unwrap();
    let (project, _) = combat_cue_fixture(root.path());
    let full = root.path().join("full.mov");
    let repeated = root.path().join("repeat.mov");
    let range = root.path().join("range.mov");
    let doc = anim_project::load_document(&project).unwrap();
    let scene = *doc.scenes.keys().next().unwrap();
    let mut context = anim_sim::SimulationContext::build(doc, scene, 0, 1).unwrap();
    let impact = anim_sim::seek(&mut context, anim_sim::SimTick(12), None).unwrap();
    assert_eq!(impact.particles.len(), 1, "one scheduled sprite at frame 4");
    let export = |out: &Path, frames: &str| {
        let (ok, error) = run_export_with_extent(
            &project,
            out,
            frames,
            ["96", "96"],
            &["--audio", "pcm"],
        );
        assert!(ok, "{error}");
        decode_frames_rgba(out)
    };
    let frame_bytes = 96 * 96 * 4;
    let frames = export(&full, "0..6");
    assert_eq!(frames, export(&repeated, "0..6"));
    assert_eq!(&frames[4 * frame_bytes..], export(&range, "4..6"));
    assert_eq!(frames.len(), 6 * frame_bytes);
    let bright = |pixel: &[u8; 4]| {
        pixel[0] > 150 && pixel[1] > 150 && pixel[2] > 150 && pixel[3] > 192
    };
    assert!(frames[..4 * frame_bytes]
        .chunks_exact(frame_bytes)
        .all(|f| swatch_count(f, bright) == 0));
    let spark = &frames[4 * frame_bytes..5 * frame_bytes];
    let pixels: Vec<_> = spark
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, pixel)| bright(pixel))
        .map(|(index, _)| index % 96)
        .collect();
    let brightest = spark.as_chunks::<4>().0.iter().max_by_key(|p| p[0]);
    assert!(pixels.len() > 9, "contact spark missing (brightest pixel: {brightest:?})");
    let center = pixels.iter().sum::<usize>() as f64 / pixels.len() as f64;
    assert!((center - 71.5).abs() < 2.0, "spark used the wrong pose: {center}");

    let samples = contact_pcm(&full);
    let expected: Vec<_> = (0..12_000)
        .flat_map(|sample| {
            let [left, right] = if (7000..10_000).contains(&sample) {
                let i = (sample - 7000) as i16;
                [1000 + i, -2000 - i]
            } else {
                [0i16; 2]
            };
            left.to_le_bytes().into_iter().chain(right.to_le_bytes())
        })
        .collect();
    assert_eq!(samples.len(), expected.len());
    let mismatch = samples
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.as_chunks::<4>().0)
        .position(|(actual, expected)| actual != expected);
    assert_eq!(mismatch, None, "PCM differs from the exact stereo onset/gain/source range");
    assert_eq!(samples, contact_pcm(&repeated));
    assert_eq!(&samples[8000 * 4..], contact_pcm(&range));
}

#[test]
fn combat_cue_missing_asset_fails_before_publish() {
    let root = tempfile::tempdir().unwrap();
    let (project, object) = combat_cue_fixture(root.path());
    std::fs::remove_file(object).unwrap();
    let output = root.path().join("missing.mov");
    let (ok, error) = run_export_at_frames(&project, &output, "4..6", &["--audio", "pcm"]);
    assert!(!ok, "export accepted a missing contact asset");
    assert!(
        error.contains("missing source asset")
            || (error.contains("missing or changed asset")
                && error.contains("missing from store")),
        "{error}"
    );
    assert!(!output.exists());
}

#[test]
fn combat_trail_renders_curve_in_painter_order_and_replays() {
    use anim_core::{AssetId, NodeId, Rational};
    use anim_project::schema::{
        character::{SocketLocal, SocketSpec, WireSocketKind},
        combat::*,
    };
    use anim_project::{Easing, NodeData, PropertyKey, PropertyTrack, PropertyValue};
    use uuid::Uuid;

    let root = tempfile::tempdir().unwrap();
    let (project, _) = combat_cue_fixture(root.path());
    let mut doc = anim_project::load_document(&project).unwrap();
    let red = AssetId::from_u128(550);
    let png = anim_test_support::png::png_rgba8(1, 1, &[255, 0, 0, 255]);
    let hash = anim_assets::ContentHash(*blake3::hash(&png).as_bytes());
    let object = anim_assets::AssetStore::new(root.path()).object_path(&hash);
    std::fs::create_dir_all(object.parent().unwrap()).unwrap();
    std::fs::write(object, &png).unwrap();
    doc.assets
        .insert(
            anim_assets::AssetManifestEntry::new(
                red,
                hash,
                png.len() as u64,
                anim_assets::AssetKind::Image,
                1,
                vec![],
                "occluder.png".into(),
            )
            .unwrap(),
        )
        .unwrap();

    let sid = *doc.scenes.keys().next().unwrap();
    let scene = doc.scenes.get_mut(&sid).unwrap();
    scene.events.clear();
    scene.emitters.clear();
    scene.combat.sequences.values_mut().next().unwrap().contacts.clear();
    let weapon = *scene.combat.weapons.keys().next().unwrap();
    let grip = Uuid::from_u128(551);
    let socket = Uuid::from_u128(552);
    let anchor = Uuid::from_u128(553);
    let owner = NodeId::from_u128(100);
    scene.characters.get_mut(&owner).unwrap().sockets.insert(
        socket,
        SocketSpec {
            bone: NodeId::from_u128(110),
            local: SocketLocal {
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                depth: 0.0,
            },
            kind: WireSocketKind::Hand { is_left: false },
        },
    );
    let zero = WireLocalTransform { x: 0.0, y: 0.0, rotation: 0.0, depth: 0.0 };
    scene.combat.grips.insert(
        grip,
        WireGripDefinition {
            id: grip,
            weapon,
            anchor,
            hand: socket,
            offset: zero,
            hand_pose: None,
            second_hand: None,
            second_anchor: None,
            blend: Rational::zero(),
        },
    );
    scene.combat.weapon_tracks.get_mut(&weapon).unwrap().state =
        WireAttachState::Attached { grip };
    let blade = scene.combat.weapons.get_mut(&weapon).unwrap();
    blade.tip = [0.0, 0.0];
    blade.anchors.push(WireWeaponAnchor { socket: anchor, offset: zero });
    blade.trail = WireTrailSpec {
        width: 0.20,
        fade: 1.0,
        max_points: 32,
        ..WireTrailSpec::default()
    };

    let curve = [
        [-3.0, -1.0],
        [-2.0, -1.0],
        [-1.25, -0.4],
        [-0.25, 1.2],
        [0.85, 1.55],
        [2.1, 1.0],
        [3.0, 0.0],
    ];
    for (axis, property) in ["translation_x", "translation_y"].into_iter().enumerate() {
        let keys = curve
            .iter()
            .enumerate()
            .map(|(frame, point)| PropertyKey {
                time: Rational::new(frame as i128, 24).unwrap(),
                value: PropertyValue::Float(point[axis]),
                easing: Easing::Linear,
            })
            .collect();
        scene
            .nodes
            .get_mut(&owner)
            .unwrap()
            .properties
            .insert(property.into(), PropertyTrack { default: None, keys });
    }
    let card = NodeId::from_u128(554);
    scene.nodes.insert(
        card,
        NodeData {
            name: "foreground card".into(),
            parent: None,
            asset: Some(red),
            properties: [
                ("translation_x", -0.25),
                ("translation_y", 1.2),
                ("scale_x", 0.55),
                ("scale_y", 0.60),
                ("z", 2.0),
            ]
            .map(|(name, value)| {
                (name.to_owned(), PropertyTrack::new(Some(PropertyValue::Float(value))))
            })
            .into(),
        },
    );

    let export = |document: &anim_project::ProjectDocument, name: &str, range: &str| {
        anim_project::save_atomic(document, &project).unwrap();
        let out = root.path().join(format!("{name}.mov"));
        let (ok, error) =
            run_export_with_extent(&project, &out, range, ["128", "128"], &[]);
        assert!(ok, "{error}");
        decode_frames_rgba(&out)
    };
    let frame_bytes = 128 * 128 * 4;
    let full = export(&doc, "trail-full", "0..7");
    let partial = export(&doc, "trail-partial", "4..7");
    assert_eq!(full.len(), frame_bytes * 7);
    assert_eq!(&full[frame_bytes * 4..], partial);
    let pixel = |movie: &[u8], x: f64, y: f64| {
        let col = ((0.5 + x / 10.0) * 128.0).floor() as usize;
        // The default export post chain maps positive scene Y to later rows.
        let row = ((0.5 + y / 10.0) * 128.0).floor() as usize;
        let offset = frame_bytes * 6 + (row * 128 + col) * 4;
        <[u8; 4]>::try_from(&movie[offset..offset + 4]).unwrap()
    };
    let white = |p: [u8; 4]| p[0] > 130 && p[1] > 130 && p[2] > 130 && p[3] > 80;
    let p = pixel(&full, -0.25, 1.2);
    assert!(
        p[0] > 145 && p[1] < 65 && p[2] < 65,
        "the trail hid the foreground card: {p:?}"
    );
    assert!(white(pixel(&full, -2.0, -1.0)), "trail missing on its lower-left curve");
    assert!(white(pixel(&full, 2.1, 1.0)), "trail missing on its upper-right curve");
    assert!(!white(pixel(&full, 0.0, -0.5)), "trail drew outside the curve");

    doc.scenes.get_mut(&sid).unwrap().nodes.remove(&card);
    let revealed = export(&doc, "trail-revealed", "0..7");
    assert!(
        white(pixel(&revealed, -0.25, 1.2)),
        "card location did not have a trail to cover"
    );
    let mut disabled = doc.clone();
    disabled
        .scenes
        .get_mut(&sid)
        .unwrap()
        .combat
        .weapons
        .get_mut(&weapon)
        .unwrap()
        .trail
        .enabled = false;
    let off = export(&disabled, "trail-disabled", "0..7");
    assert_eq!(swatch_count(&off[6 * frame_bytes..], |p| white(*p)), 0);
    doc.scenes.get_mut(&sid).unwrap().combat.grips.get_mut(&grip).unwrap().offset.y = 1.0;
    let shifted = export(&doc, "trail-shifted", "0..7");
    assert!(white(pixel(&shifted, -2.0, 0.0)), "trail did not move with the grip offset");
    assert!(!white(pixel(&shifted, -2.0, -1.0)), "trail remained at its old grip offset");
}

fn ffprobe_path() -> std::path::PathBuf {
    // The same binary anim_export resolves through config/default.toml; the test
    // names it directly rather than re-implementing that lookup.
    std::path::PathBuf::from("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffprobe.exe")
}

fn copy_dir_all(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The committed long-export fixture must be exactly what this file's generator
/// emits. `test_a`..`test_e` are byte-pinned against their builder by
/// `anim_test_support/tests/scene_content_truth.rs`; this is the same discipline
/// on the input the release gate exports 600 frames of, so the fixture cannot
/// drift into a blob nobody can re-produce or explain.
#[test]
fn the_committed_long_export_fixture_is_reproducible() {
    let fixture_root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/scenes/long_export");
    let committed =
        std::fs::read(fixture_root.join("long_export_project.anim.json")).expect("fixture");
    let directory = tempfile::tempdir().expect("directory");
    let regenerated =
        std::fs::read(animated_fixture(directory.path())).expect("regenerated");
    assert_eq!(
        committed, regenerated,
        "the committed fixture is not what this generator produces; regenerate it with \
         `cargo test -p anim_headless --test export_pipeline -- --ignored` and review \
         the diff rather than editing this assertion"
    );
    let image = directory
        .path()
        .join("assets/objects/70/bb/70bbd5b8d3aca368a72c20b9cb997fb0fa1a4418a66bd8e3b7e577dc23849340");
    assert!(
        fixture_root
            .join(
                image
                    .strip_prefix(directory.path())
                    .expect("object under the fixture root")
            )
            .is_file(),
        "the fixture's content-addressed image object must be committed too"
    );
}

fn animated_fixture(root: &Path) -> std::path::PathBuf {
    use anim_core::{AssetId, Rational};
    use anim_project::{Easing, PropertyKey, PropertyTrack, PropertyValue};
    let mut document =
        anim_test_support::scenes::build(anim_test_support::scenes::TestSceneId::TestA)
            .document;
    // Complete 1x1 PNG, stored through the normal content-addressed layout.
    let image: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0,
        1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248,
        15, 4, 0, 9, 251, 3, 253, 251, 94, 107, 43, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
        96, 130,
    ];
    let hash = anim_assets::ContentHash(*blake3::hash(image).as_bytes());
    let id = AssetId::from_u128(1);
    let entry = anim_assets::AssetManifestEntry::new(
        id,
        hash,
        image.len() as u64,
        anim_assets::AssetKind::Image,
        1,
        vec![],
        "white.png".into(),
    )
    .expect("asset");
    document.assets.insert(entry).expect("manifest");
    let store = anim_assets::AssetStore::new(root);
    let object = store.object_path(&hash);
    std::fs::create_dir_all(object.parent().expect("object parent")).expect("store");
    std::fs::write(object, image).expect("image");
    let scene = document.scenes.values_mut().next().expect("scene");
    let node = scene.nodes.values_mut().find(|n| n.parent.is_none()).expect("root");
    node.asset = Some(id);
    node.properties.insert(
        anim_scene::hierarchy::PROPERTY_TRANSLATION_X.into(),
        PropertyTrack {
            default: Some(PropertyValue::Float(-3.0)),
            keys: vec![
                PropertyKey {
                    time: Rational::zero(),
                    value: PropertyValue::Float(-3.0),
                    easing: Easing::Linear,
                },
                PropertyKey {
                    time: Rational::new(7, 24).expect("time"),
                    value: PropertyValue::Float(3.0),
                    easing: Easing::Linear,
                },
            ],
        },
    );
    let path = root.join("project.anim.json");
    std::fs::write(&path, serde_json::to_vec(&document).expect("document JSON"))
        .expect("document");
    path
}

fn render_reference(path: &Path) -> Vec<u8> {
    pollster::block_on(async {
        let doc = anim_project::load_document(path).expect("load");
        let scene = *doc.scenes.keys().next().expect("scene");
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("GPU");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .expect("device");
        let config = anim_render::RenderConfig {
            extent: wgpu::Extent3d { width: 64, height: 48, depth_or_array_layers: 1 },
            quality: anim_render::RenderQuality::Export,
            output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
        };
        let mut renderer =
            anim_render::create_renderer(&device, &queue, &config).expect("renderer");
        let mut context =
            anim_sim::state::SimulationContext::build(doc.clone(), scene, 120, 8)
                .expect("sim");
        let schedule = context.schedule.clone();
        let mut state = context.initial().expect("initial");
        let mut bytes = Vec::new();
        for i in 0..8 {
            // Production's own frames->ticks rule (anim_sim::clock), not a
            // restatement of it. The version this replaced advanced exactly one
            // tick per frame, which coincided with production only because this
            // fixture carries ticks_per_frame = 1.
            let target_tick = state.clock.frame_to_tick(i).expect("tick").0;
            while state.tick.0 < target_tick {
                anim_sim::step::step_once(&mut state, &schedule, &mut context)
                    .expect("step");
            }
            let snapshot = anim_scene::SceneEvaluator::evaluate_frame(&doc, scene, i)
                .expect("snapshot");
            let sim = anim_sim::state::extract_frame(&state).expect("simulation frame");
            let frame = anim_render::draw_list::extract_frame(
                &snapshot,
                &sim,
                renderer.previous_frame_state(),
                anim_render::RenderQuality::Export,
            )
            .expect("draw list");
            bytes.extend(
                renderer
                    .render_scene(&device, &queue, &frame)
                    .expect("render")
                    .readback_output_unpadded(&device, &queue)
                    .expect("readback"),
            );
        }
        bytes
    })
}

fn benchmark_project(id: anim_test_support::TestSceneId) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("benchmarks/scenes")
        .join(id.dir_name())
        .join(anim_test_support::scenes::PROJECT_FILE_NAME)
}

fn benchmark_export(project: &Path, output: &Path, frames: &str, audio: &str) -> Vec<u8> {
    let (ok, error) =
        run_export_with_extent(project, output, frames, ["160", "90"], &["--audio", audio]);
    assert!(ok, "{project:?} {frames}: {error}");
    decode_frames_rgba(output)
}

const BENCHMARK_FRAME_BYTES: usize = 160 * 90 * 4;

fn benchmark_frame(frames: &[u8], index: usize) -> &[u8] {
    &frames[index * BENCHMARK_FRAME_BYTES..(index + 1) * BENCHMARK_FRAME_BYTES]
}

fn swatch_count(frame: &[u8], inside: impl Fn(&[u8; 4]) -> bool) -> usize {
    frame.as_chunks::<4>().0.iter().filter(|pixel| inside(pixel)).count()
}

#[test]
fn test_b_finger_pose_and_close_up_cel_survive_range_export() {
    use anim_test_support::TestSceneId::TestB;
    let root = tempfile::tempdir().unwrap();
    let project = benchmark_project(TestB);
    let full = benchmark_export(&project, &root.path().join("full.mov"), "0..72", "none");
    let range_path = root.path().join("range.mov");
    let (ok, error) = run_export_with_extent(
        &project,
        &range_path,
        "23..42",
        ["160", "90"],
        &["--strict"],
    );
    assert!(ok, "{error}");
    let range = decode_frames_rgba(&range_path);

    assert_eq!(full.len(), 72 * BENCHMARK_FRAME_BYTES);
    assert_eq!(&full[23 * BENCHMARK_FRAME_BYTES..42 * BENCHMARK_FRAME_BYTES], range);
    let cel_patch = |p: &[u8; 4]| p[0] < 105 && p[1] > 155 && p[2] > 155 && p[3] > 192;
    let cel_at = |at| swatch_count(benchmark_frame(&full, at), cel_patch);
    assert!(cel_at(40) > cel_at(39) + 8, "replacement drawing is absent");
    assert!(cel_at(40) > cel_at(41) + 8, "replacement held past its exposure");

    let gold_y = |at| {
        let rows: Vec<_> = benchmark_frame(&full, at)
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p[0] > 145 && p[1] > 135 && p[2] < 105 && p[1] > p[2] + 45 && p[3] > 192
            })
            .map(|(index, _)| index / 160)
            .collect();
        assert!(!rows.is_empty(), "finger is missing at frame {at}");
        rows.iter().sum::<usize>() as f64 / rows.len() as f64
    };
    assert!(gold_y(23) > gold_y(24) + 4.0, "finger did not curl on frame 24");
}

#[test]
fn task09_review_frames_reach_decoded_pixels() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = tempfile::tempdir().unwrap();
    let project = root.join("benchmarks/scenes/level3_walk_jump_landing/project.anim.json");
    let output = directory.path().join("task09.mov");
    let export = |project: &Path, output: &Path, frames: &str| {
        Command::new(env!("CARGO_BIN_EXE_anim_headless"))
            .current_dir(&root)
            .args(["export", "--project"])
            .arg(project)
            .arg("--output")
            .arg(output)
            .arg("--frames")
            .arg(frames)
            .args([
                "--width",
                "1920",
                "--height",
                "1080",
                "--codec",
                "prores-mov",
                "--quality",
                "high",
                "--alpha",
                "keep",
                "--audio",
                "none",
                "--timeout",
                "600",
                "--overwrite",
            ])
            .output()
            .unwrap()
    };
    let exported = export(&project, &output, "0..120");
    assert!(
        exported.status.success(),
        "Task 09 export failed: {}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let probe = Command::new(ffprobe_path())
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=nb_read_frames,avg_frame_rate",
            "-of",
            "json",
        ])
        .arg(&output)
        .output()
        .unwrap();
    assert!(probe.status.success(), "{}", String::from_utf8_lossy(&probe.stderr));
    let probe: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    assert_eq!(probe["streams"][0]["nb_read_frames"].as_str(), Some("120"));
    assert_eq!(probe["streams"][0]["avg_frame_rate"].as_str(), Some("24/1"));

    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-i"])
        .arg(&output)
        .args([
            "-vf",
            "select=eq(n\\,2)+eq(n\\,15)+eq(n\\,30)+eq(n\\,86)+eq(n\\,96)+eq(n\\,118)",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;
    const FRAME_BYTES: usize = WIDTH * HEIGHT * 4;
    let (frames, tail) = decoded.stdout.as_chunks::<FRAME_BYTES>();
    assert!(tail.is_empty(), "decoded Task 09 frames have {} trailing bytes", tail.len());
    assert_eq!(
        frames.len(),
        6,
        "exact planted/passing/running/airborne/touchdown/recovered frames"
    );

    let vertical_bounds = |frame: &[u8]| {
        let mut top = HEIGHT;
        let mut bottom = 0usize;
        let mut opaque = 0usize;
        for (index, pixel) in frame.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] > 32 {
                let y = index / WIDTH;
                top = top.min(y);
                bottom = bottom.max(y);
                opaque += 1;
            }
        }
        assert!(
            opaque > 10_000,
            "review frame is blank or nearly blank: {opaque} opaque pixels"
        );
        (top, bottom)
    };
    let bounds: Vec<_> = frames.iter().map(|frame| vertical_bounds(frame)).collect();
    for (label, (top, _)) in
        ["planted", "passing", "running", "airborne", "touchdown", "recovered"]
            .into_iter()
            .zip(bounds.iter())
    {
        assert!(*top > 0, "{label}: artwork touches the top edge");
    }
    for (label, index) in [("planted", 0), ("passing", 1), ("running", 2), ("touchdown", 4)]
    {
        assert!(
            bounds[index].1 >= 792,
            "{label}: no sole reaches the 1080p ground line: {:?}",
            bounds[index]
        );
    }
    assert!(
        bounds[3].1 <= 768,
        "airborne: sole fails to clear the ground line: {:?}",
        bounds[3]
    );
    for left in 0..frames.len() {
        for right in left + 1..frames.len() {
            assert_ne!(
                frames[left], frames[right],
                "review frames {left} and {right} are identical"
            );
        }
    }

    let decode_one = |path: &Path| {
        let decoded = Command::new(ffmpeg_path())
            .args(["-v", "error", "-i"])
            .arg(path)
            .args([
                "-fps_mode",
                "passthrough",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
        assert_eq!(decoded.stdout.len(), FRAME_BYTES);
        decoded.stdout
    };
    let range_output = directory.path().join("task09_frame86.mov");
    let range_export = export(&project, &range_output, "86..87");
    assert!(
        range_export.status.success(),
        "Task 09 range export failed: {}",
        String::from_utf8_lossy(&range_export.stderr)
    );
    let range_frame = decode_one(&range_output);
    assert_eq!(
        range_frame.as_slice(),
        frames[3],
        "range export must preserve source frame 86 exactly"
    );

    let copied_scene = directory.path().join("task09_scene");
    copy_dir_all(&root.join("benchmarks/scenes/level3_walk_jump_landing"), &copied_scene)
        .unwrap();
    let mutated_project = copied_scene.join("project.anim.json");
    let mut mutated =
        anim_project::load_document(&mutated_project).expect("mutated fixture");
    let mut removed = false;
    for scene in mutated.scenes.values_mut() {
        let art = scene
            .nodes
            .iter()
            .find(|(_, node)| node.name == "foot_near")
            .map(|(id, _)| *id);
        if let Some(art) = art {
            for binding in scene.characters.values_mut() {
                if binding.bindings.remove(&art).is_some() {
                    removed = true;
                    break;
                }
            }
        }
        if removed {
            break;
        }
    }
    assert!(removed, "near-foot artwork binding must exist in the fixture");
    std::fs::write(
        &mutated_project,
        anim_project::canonical_json(&mutated).expect("serialize mutated fixture"),
    )
    .unwrap();
    let mutated_output = directory.path().join("task09_unbound.mov");
    let mutated_export = export(&mutated_project, &mutated_output, "86..87");
    assert!(
        mutated_export.status.success(),
        "Task 09 unbound export failed: {}",
        String::from_utf8_lossy(&mutated_export.stderr)
    );
    let mutated_frame = decode_one(&mutated_output);
    assert_ne!(
        mutated_frame.as_slice(),
        range_frame.as_slice(),
        "removing the near-foot binding must change production pixels"
    );
}

#[test]
fn test_c_prop_and_trail_survive_mid_swing_export() {
    use anim_test_support::TestSceneId::TestC;
    let root = tempfile::tempdir().unwrap();
    let project = benchmark_project(TestC);
    let full = benchmark_export(&project, &root.path().join("full.mov"), "0..64", "none");
    let range =
        benchmark_export(&project, &root.path().join("swing.mov"), "26..45", "none");
    assert_eq!(full.len(), 64 * BENCHMARK_FRAME_BYTES);
    assert_eq!(&full[26 * BENCHMARK_FRAME_BYTES..45 * BENCHMARK_FRAME_BYTES], range);
    let cyan = |p: &[u8; 4]| p[0] < 105 && p[1] > 155 && p[2] > 155 && p[3] > 192;
    assert!(swatch_count(benchmark_frame(&full, 30), cyan) > 5, "prop missing in swing");

    // The production particle material is white. Count it independently of
    // the colored glove, grip and prop.
    let trail = |p: &[u8; 4]| p[0] > 180 && p[1] > 180 && p[2] > 180 && p[3] > 192;
    let count = |at| swatch_count(benchmark_frame(&full, at), trail);
    assert_eq!(count(23), 0);
    assert!(count(32) > 4, "trail is missing during the swing");
    assert_eq!(count(48), 0, "expired trail particles are still visible");
}

#[test]
fn test_e_cinematic_export_has_exact_streams_and_repeats() {
    use anim_test_support::TestSceneId::TestE;
    let root = tempfile::tempdir().unwrap();
    let project = benchmark_project(TestE);
    let first = root.path().join("first.mov");
    let second = root.path().join("second.mov");
    let video = benchmark_export(&project, &first, "0..240", "pcm");
    let repeated = benchmark_export(&project, &second, "0..240", "pcm");
    assert_eq!(video.len(), 240 * BENCHMARK_FRAME_BYTES);
    assert!(video == repeated, "decoded cinematic pixels differ between exports");
    let pcm = |path: &Path| {
        let output = Command::new(ffmpeg_path())
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-map", "0:a:0", "-f", "s16le", "pipe:1"])
            .output()
            .unwrap();
        assert!(output.status.success(), "could not decode {path:?}");
        output.stdout
    };
    let samples = pcm(&first);
    let bytes_per_frame = 2000 * 4;
    assert_eq!(samples.len(), 240 * bytes_per_frame);
    assert!(samples == pcm(&second), "cinematic PCM differs between exports");
    let onset = 104 * bytes_per_frame;
    let end = 116 * bytes_per_frame;
    assert!(samples[..onset].iter().all(|&b| b == 0));
    assert!(
        samples[onset..onset + bytes_per_frame].iter().any(|&b| b != 0),
        "no dialogue at its authored start time"
    );
    assert!(samples[end..].iter().all(|&b| b == 0));

    let probe = Command::new(ffprobe_path())
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,sample_rate,channels",
            "-of",
            "json",
        ])
        .arg(&first)
        .output()
        .unwrap();
    assert!(probe.status.success());
    let probe: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    let streams = probe["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);
    assert_eq!(streams[0]["codec_type"], "video");
    assert_eq!(streams[1]["codec_type"], "audio");
    assert_eq!(streams[1]["sample_rate"], "48000");
    assert_eq!(streams[1]["channels"], 2);

    let range_path = root.path().join("range.mov");
    let range = benchmark_export(&project, &range_path, "106..118", "pcm");
    assert_eq!(&video[106 * BENCHMARK_FRAME_BYTES..118 * BENCHMARK_FRAME_BYTES], range);
    assert_eq!(&samples[106 * bytes_per_frame..118 * bytes_per_frame], pcm(&range_path));

    let spark = |p: &[u8; 4]| p[0] > 180 && p[1] > 180 && p[2] > 180 && p[3] > 192;
    assert_eq!(swatch_count(benchmark_frame(&video, 83), spark), 0);
    assert!(swatch_count(benchmark_frame(&video, 92), spark) > 8, "spark burst missing");
}
