//! Exercise the shipped CLI, including the final published artifact.
use std::path::Path;
use std::process::Command;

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

fn ffprobe_path() -> std::path::PathBuf {
    // The same binary anim_export resolves through config/default.toml; the test
    // names it directly rather than re-implementing that lookup.
    std::path::PathBuf::from("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffprobe.exe")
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
