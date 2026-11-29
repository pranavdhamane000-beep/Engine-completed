//! Production export orchestration. All intermediate files belong to this job.
use crate::settings::{AudioMode, CodecId, FFmpegTools};
use crate::{ExportError, ExportJob, ExportReport, ExportResult, PipelineStage};
use anim_core::Rational;
use anim_scene::SceneEvaluator;
use std::path::Path;
use tokio::io::AsyncWriteExt;

fn stage(job: &mut ExportJob, stage: PipelineStage) -> ExportResult<()> {
    job.cancellation_token.check()?;
    job.stage = stage;
    job.progress_sink.on_stage(stage, job.current_frame, job.total_frames);
    Ok(())
}

pub(crate) async fn run(job: &mut ExportJob) -> ExportResult<ExportReport> {
    stage(job, PipelineStage::Validating)?;
    let settings = job.resolved.settings.clone();
    anim_project::schema::validate_document(&job.project)
        .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
    if job.project.scenes.len() != 1 {
        return Err(ExportError::InvalidSettings(
            "export requires exactly one scene".into(),
        ));
    }
    let (&scene_id, scene) = job
        .project
        .scenes
        .first_key_value()
        .ok_or_else(|| ExportError::InvalidSettings("project has no scene".into()))?;
    if settings.frames.start < 0 || settings.chunk_samples == 0 {
        return Err(ExportError::InvalidSettings(
            "export needs nonnegative frames and nonzero audio chunks".into(),
        ));
    }
    if settings.codec == CodecId::PngSequence {
        return Err(ExportError::InvalidSettings(
            "PNG directory export is not implemented".into(),
        ));
    }
    let resolver = anim_assets::AssetResolver::new(&job.asset_store, &job.project.assets);
    resolver
        .verify_all(&job.project.assets.records.keys().copied().collect::<Vec<_>>())
        .map_err(|e| ExportError::MissingAsset(e.to_string()))?;
    // THE #22 REFUSAL WAS REMOVED HERE on 2026-11-19. This used to return
    // "audio clips require mixer repair #22 before export" whenever a cue carried
    // a resolvable asset, which was the honest thing to do while `mix_range`
    // panicked on any non-empty plan. Task #22 is fixed (see
    // anim_audio::mix::mix_range and the ten now-un-ignored properties in
    // crates/anim_audio/tests/offline.rs), and the refusal is replaced by a test
    // that exports a cue-bearing scene and asserts NON-ZERO, reproducible PCM in
    // the container: a_cue_with_a_real_asset_mixes_into_the_container.
    let post_requests: Vec<_> = scene.post_effects.values().cloned().collect();
    let tools = FFmpegTools {
        ffmpeg_path: job.resolved.ffmpeg_path.clone(),
        ffprobe_path: job.resolved.ffprobe_path.clone(),
        ffmpeg_version: job.resolved.ffmpeg_version.clone(),
        ffprobe_version: job.resolved.ffprobe_version.clone(),
        ffmpeg_hash: job.resolved.ffmpeg_hash.clone(),
    };
    let working = &job.manifest.working_dir;
    let video = working.join(format!("video.{}", job.resolved.profile.file_extension));
    let wav = working.join("audio.wav");
    let final_file =
        working.join(format!("verified.{}", job.resolved.profile.file_extension));
    job.manifest.write(&working.join("manifest.json"))?;

    stage(job, PipelineStage::PreparingSimulation)?;
    // Task 24: the SAME session type export and desktop consume. Constructing it
    // rebuilds simulation, camera movement and face state from tick zero, which
    // is what makes a range's first output frame equal a full play's frame.
    let aspect = Rational::new(i128::from(settings.width), i128::from(settings.height))
        .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
    let face_strict = job.face_strict;
    let sampler = match job.camera_sampler {
        Some(sample) => anim_playback::CameraSampler::Legacy(sample),
        None => anim_playback::CameraSampler::Shared,
    };
    let mut playback = anim_playback::PlaybackSession::new(
        job.project.clone(),
        scene_id,
        settings.fps,
        aspect,
        sampler,
        job.face_oracle.take(),
        anim_playback::PlaybackConfig {
            history: anim_playback::HistoryPolicy::Default,
            quality: anim_render::RenderQuality::Export,
            face_strict,
        },
    )?;
    let schedule = playback.schedule().clone();
    // Spec line 724, before anything is rendered or encoded: warm through
    // `prepare_export` (via the session) to the first frame that must be
    // RENDERED, not merely the first frame that must be ENCODED.
    let first_render = playback.first_render_frame(settings.frames.start)?;
    job.cancellation_token.check()?;
    playback.warm_to(first_render)?;
    stage(job, PipelineStage::RenderingAudio)?;
    let mut audio_spec =
        anim_audio::time::OfflineAudioSpec::new(settings.frames, settings.fps);
    audio_spec.chunk_samples = settings.chunk_samples;
    let audio_samples = if settings.audio == AudioMode::None {
        0
    } else {
        let mut snapshot = (*SceneEvaluator::evaluate_frame(
            &job.project,
            scene_id,
            settings.frames.start,
        )
        .map_err(|e| ExportError::SimulationFailed(e.to_string()))?)
        .clone();
        snapshot.audio_cues = schedule
            .audio_cues_before(&job.project, scene_id, settings.frames.end)
            .map_err(|e| ExportError::SimulationFailed(e.to_string()))?
            .into();
        let resolver =
            anim_assets::AssetResolver::new(&job.asset_store, &job.project.assets);
        let written = anim_audio::offline::OfflineRenderer::new(audio_spec.clone())
            .render(&snapshot, &resolver, std::fs::File::create(&wav)?)
            .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
        let expected = audio_spec
            .total_samples()
            .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
        if written != expected {
            return Err(ExportError::AudioSampleCountMismatch {
                expected,
                actual: written,
            });
        }
        written
    };

    // Adapter choice is RANKED, never defaulted. The version this replaces called
    // `request_adapter` with default options and printed "Ensure the discrete GPU
    // is active" to stderr - on this Optimus machine that can draw on the iGPU
    // while the goldens draw on the RTX 3050 A, and nothing in the artifact would
    // say which device made which pixels. See anim_render::device::prefer_adapter.
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapters = instance.enumerate_adapters(wgpu::Backends::all());
    let adapter = anim_render::device::prefer_adapter(&adapters).ok_or_else(|| {
        ExportError::GpuRenderFailed(
            "no GPU adapter enumerated; export refuses to render without a device".into(),
        )
    })?;
    let adapter_summary = {
        let info = adapter.get_info();
        format!("{:?}: {}", info.device_type, info.name)
    };
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
    let mut gpu_memory = job
        .gpu_telemetry
        .then(|| crate::gpu_telemetry::GpuMemorySampler::start(adapter))
        .transpose()?;
    let config = anim_render::RenderConfig {
        extent: wgpu::Extent3d {
            width: settings.width,
            height: settings.height,
            depth_or_array_layers: 1,
        },
        quality: anim_render::RenderQuality::Export,
        output_format: wgpu::TextureFormat::Rgba8UnormSrgb,
    };
    let mut renderer = anim_render::create_renderer(&device, &queue, &config)
        .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
    let has_face_fade = job.project.face.overrides.iter().any(|record| {
        matches!(
            record.blend,
            anim_project::schema::face_override::FaceCelBlend::CrossFade { .. }
        )
    });
    if has_face_fade
        || !job.project.scenes[&scene_id].shot_board.is_empty()
        || job.project.scenes[&scene_id]
            .characters
            .values()
            .any(|binding| !binding.skins.is_empty())
    {
        // Mesh growth and face composite targets need the selected adapter's
        // budget even for exports that don't request a telemetry report.
        use anim_render::memory::dxgi::{hints_from_adapter, DxgiTelemetry};
        if let Some(telemetry) = DxgiTelemetry::resolve(&hints_from_adapter(adapter))
            .map_err(|error| ExportError::GpuTelemetry(error.to_string()))?
        {
            renderer.memory_mut().set_identity(telemetry.identity_state());
            renderer.memory_mut().set_telemetry(Box::new(telemetry));
        }
    }

    let atlas =
        anim_render::texture::load_project_atlas_set(&job.asset_store, &job.project.assets)
            .map_err(|error| match error {
                anim_render::texture::ProjectAtlasError::Asset(message) => {
                    ExportError::MissingAsset(message)
                }
                anim_render::texture::ProjectAtlasError::Pack(error) => {
                    ExportError::InvalidSettings(format!("atlas: {error}"))
                }
            })?;
    if let Some(atlas) = atlas {
        renderer
            .set_atlas_set(&device, &queue, atlas)
            .map_err(|error| ExportError::GpuRenderFailed(error.to_string()))?;
    }
    renderer.set_post_requests(&post_requests);
    // The slot count is a LIVE input (task #20). It used to be the literal 3
    // below, while `--readback-slots` existed only on the `determinism`
    // subcommand, where nothing read it and the report said so honestly
    // (`readback_exercised: false`). Whether a ring holds 1 frame or 8 must not
    // change a published byte - that is the spec 20.7 equivalence property, and
    // `export_slot_count_cannot_change_the_artifact` is what proves it here.
    let readback = crate::ReadbackRing::new(
        &device,
        settings.width,
        settings.height,
        config.output_format,
        settings.readback_slots as usize,
    )?;
    if let Some(sampler) = &mut gpu_memory {
        sampler.sample()?;
    }
    // Task 24: a non-zero range start renders its post-history offscreen (no
    // encoding) so the first encoded frame's velocity, trail and camera history
    // match a full play. Frame 0 needs no previous render.
    for frame_index in first_render..settings.frames.start {
        job.cancellation_token.check()?;
        let recipe = playback.assemble(frame_index)?;
        let render_recipe = recipe.render_recipe()?;
        renderer
            .render_recipe(&device, &queue, &render_recipe)
            .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
        playback.commit(&recipe);
        if let Some(sampler) = &mut gpu_memory {
            sampler.sample()?;
        }
        playback.advance_to(frame_index + 1)?;
    }
    stage(job, PipelineStage::StartingEncoder)?;
    let mut video_settings = settings.clone();
    video_settings.destination = video.clone();
    let args = crate::ffmpeg::build_ffmpeg_args(
        &job.resolved.profile,
        &video_settings,
        settings.width,
        settings.height,
        &settings.fps,
        true,
        None,
    );
    let mut encoder = crate::ffmpeg::FfmpegProcess::spawn(&tools, args, true, true)?;
    let result = async {
        stage(job, PipelineStage::RenderingFrames)?;
        for frame_index in settings.frames.start..settings.frames.end {
            job.cancellation_token.check()?;
            // One session call produces the whole display recipe. It refuses a
            // frame the session was not advanced to, so the warm-up above is
            // load-bearing: skipping it cannot silently start mid-tick.
            let recipe = playback.assemble(frame_index)?;
            let render_recipe = recipe.render_recipe()?;
            let rendered = renderer
                .render_recipe(&device, &queue, &render_recipe)
                .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
            // History is committed only after a successful submission, so a
            // failed render cannot poison the next frame's velocity.
            playback.commit(&recipe);
            let mut bytes =
                readback.read_texture(&device, &queue, &rendered.texture, frame_index)?;
            if let Some(sampler) = &mut gpu_memory {
                sampler.sample()?;
            }
            prepare_alpha(&mut bytes, &settings)?;
            let stdin = encoder.stdin().ok_or_else(|| {
                ExportError::EncoderWriteFailed("encoder stdin closed".into())
            })?;
            tokio::time::timeout(
                std::time::Duration::from_secs(30),
                stdin.write_all(&bytes),
            )
            .await
            .map_err(|_| ExportError::Timeout("encoder write".into()))?
            .map_err(|e| ExportError::EncoderWriteFailed(e.to_string()))?;
            job.current_frame += 1;
            job.progress_sink.on_progress(job.current_frame, job.total_frames);
            // The next rendered frame is exactly one display frame later; the
            // session walks the canonical ticks between them.
            if frame_index + 1 < settings.frames.end {
                playback.advance_to(frame_index + 1)?;
            }
        }
        Ok::<_, ExportError>(())
    }
    .await;
    if let Err(error) = result {
        encoder.kill().await;
        return Err(error);
    }
    stage(job, PipelineStage::FinalizingEncoder)?;
    encoder.wait().await?;
    stage(job, PipelineStage::Muxing)?;
    if settings.audio == AudioMode::None {
        std::fs::rename(&video, &final_file)?;
    } else {
        let audio_codec = match settings.audio {
            AudioMode::PcmS16le => "pcm_s16le",
            AudioMode::Aac => "aac",
            AudioMode::None => unreachable!(),
        };
        let args = vec![
            "-y".into(),
            "-v".into(),
            "error".into(),
            "-i".into(),
            video.to_string_lossy().into_owned(),
            "-i".into(),
            wav.to_string_lossy().into_owned(),
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "1:a:0".into(),
            "-c:v".into(),
            "copy".into(),
            "-c:a".into(),
            audio_codec.into(),
            final_file.to_string_lossy().into_owned(),
        ];
        crate::ffmpeg::FfmpegProcess::spawn(&tools, args, false, true)?.wait().await?;
    }
    stage(job, PipelineStage::VerifyingOutput)?;
    crate::verify::verify_output(
        &final_file,
        &crate::ExpectedCounts {
            video_frames: job.total_frames,
            fps: settings.fps,
            audio: match settings.audio {
                AudioMode::None => crate::AudioExpectation::None,
                AudioMode::PcmS16le => {
                    crate::AudioExpectation::Pcm { sample_frames: audio_samples }
                }
                AudioMode::Aac => crate::AudioExpectation::Compressed,
            },
        },
        &crate::verify::FfprobeTools { ffprobe_path: tools.ffprobe_path.clone() },
    )?;
    stage(job, PipelineStage::Publishing)?;
    let output_hash = hash_file(&final_file)?;
    crate::publish::publish_file_atomic(
        &final_file,
        &settings.destination,
        settings.overwrite,
    )
    .await?;
    job.stage = PipelineStage::Completed;
    job.progress_sink.on_stage(
        PipelineStage::Completed,
        job.total_frames,
        job.total_frames,
    );
    Ok(ExportReport {
        video_frames: job.total_frames,
        audio_samples,
        project_hash: job.manifest.project_hash.clone(),
        asset_manifest_hash: job.manifest.asset_manifest_hash.clone(),
        settings_hash: job.manifest.settings_hash.clone(),
        output_hash,
        ffmpeg_version: tools.ffmpeg_version,
        readback_slots: settings.readback_slots,
        adapter: adapter_summary,
        gpu_memory: gpu_memory.map(|sampler| sampler.report),
    })
}

fn hash_file(path: &Path) -> ExportResult<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = blake3::Hasher::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(hash.finalize().to_string())
}

fn prepare_alpha(bytes: &mut [u8], settings: &crate::ExportSettings) -> ExportResult<()> {
    use crate::ExportAlphaMode;
    // A trailing partial pixel means the readback did not deliver whole RGBA
    // rows. `chunks_exact_mut` would have panicked on it; ignoring the tail
    // would silently ship the last pixels un-composited, so refuse instead.
    let (pixels, tail) = bytes.as_chunks_mut::<4>();
    if !tail.is_empty() {
        return Err(ExportError::MalformedOutput(format!(
            "alpha pass needs whole RGBA pixels, got {} trailing bytes",
            tail.len()
        )));
    }
    for pixel in pixels {
        if pixel[3] == 255 {
            continue;
        }
        let alpha = f64::from(pixel[3]) / 255.0;
        match settings.alpha {
            ExportAlphaMode::Reject if pixel[3] != 255 => {
                return Err(ExportError::AlphaNotSupported {
                    codec:
                        "transparent frame requires --alpha composite --background RRGGBB"
                            .into(),
                })
            }
            ExportAlphaMode::CompositeOver => {
                let background = settings.background_color.ok_or_else(|| {
                    ExportError::InvalidSettings("missing background".into())
                })?;
                for channel in 0..3 {
                    pixel[channel] = encode(
                        decode(pixel[channel])
                            + decode(background[channel]) * (1.0 - alpha),
                    );
                }
                pixel[3] = 255;
            }
            // Render output contains sRGB-encoded premultiplied linear RGB.
            // ProRes/PNG input requires straight RGB, so divide in linear light.
            ExportAlphaMode::Keep => {
                for value in &mut pixel[..3] {
                    *value = if alpha == 0.0 { 0 } else { encode(decode(*value) / alpha) };
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn decode(value: u8) -> f64 {
    let value = f64::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
fn encode(value: f64) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let srgb = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    //! The shared-warm-up seams, tested without a GPU or an encoder. Task 24
    //! moved the range warm-up into `anim_playback::PlaybackSession`; these
    //! tests call that production entry point, not a private helper, so a
    //! regression in the session turns them red.

    use anim_core::{
        EmitterSettings, FramePos, FrameRate, NodeId, Rational, SpringEdge, SpringEdgeId,
    };
    use anim_playback::{
        CameraSampler, FaceSolveOutput, HistoryPolicy, PlaybackConfig, PlaybackSession,
    };
    use anim_project::{NodeData, ProjectDocument, SceneData};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    fn sim_fixture() -> (ProjectDocument, anim_core::SceneId) {
        let mut doc = ProjectDocument::new(FrameRate::new(24, 1).expect("rate"));
        doc.simulation = anim_core::SimulationSettings {
            ticks_per_frame: 2,
            project_seed: [42u8; 32],
            gravity: [0.0, -9.0, 0.0],
            solver_iterations: 8,
        };
        let scene_id = anim_core::SceneId::new_v4();
        let mut scene = SceneData::new("prepare_export_fixture");
        let a = NodeId::new_v4();
        let b = NodeId::new_v4();
        for (id, name) in [(a, "emitter_a"), (b, "emitter_b")] {
            scene.nodes.insert(
                id,
                NodeData {
                    name: name.into(),
                    parent: None,
                    asset: None,
                    properties: BTreeMap::new(),
                },
            );
        }
        let emitter = EmitterSettings {
            spawn_rate: 40.0,
            initial_speed: 5.0,
            lifetime_ticks: 30,
            size: 0.4,
        };
        scene.emitters.insert(a, emitter);
        scene.emitters.insert(b, EmitterSettings { spawn_rate: 15.0, ..emitter });
        scene.springs.insert(
            SpringEdgeId::new_v4(),
            SpringEdge { a, b, rest_length: 2.0, stiffness: 30.0 },
        );
        doc.scenes.insert(scene_id, scene);
        (doc, scene_id)
    }

    fn session(
        doc: &ProjectDocument,
        scene_id: anim_core::SceneId,
        oracle: Option<Box<dyn anim_playback::FaceOracle>>,
        history: HistoryPolicy,
    ) -> PlaybackSession {
        PlaybackSession::new(
            doc.clone(),
            scene_id,
            doc.frame_rate,
            Rational::new(1, 1).expect("aspect"),
            CameraSampler::Shared,
            oracle,
            PlaybackConfig {
                history,
                quality: anim_render::RenderQuality::Export,
                face_strict: false,
            },
        )
        .expect("playback session")
    }

    #[test]
    fn warm_up_lands_on_the_first_frame_and_matches_manual_stepping() {
        let (doc, scene_id) = sim_fixture();
        let mut manual =
            anim_sim::state::SimulationContext::build(doc.clone(), scene_id, 0, 1)
                .expect("context");
        let initial = manual.initial().expect("initial state");
        let schedule = manual.schedule.clone();
        let first_frame = 5;
        let target = initial.clock.frame_to_tick(first_frame).expect("tick").0;

        let mut playback = session(&doc, scene_id, None, HistoryPolicy::Default);
        playback.warm_to(first_frame).expect("warm");

        assert_eq!(
            playback.state().tick.0,
            target,
            "the shared warm-up landed at tick {} instead of the first frame's \
             tick {target} - a non-zero range would render the wrong simulation",
            playback.state().tick.0
        );
        assert!(
            !playback.state().particles.is_empty(),
            "the fixture emitted no particles by tick {target}, so 'prepared' \
             and 'initial' are indistinguishable here and the hash assertion \
             below would prove nothing"
        );

        // The warm-up is only correct if it is exactly what a forward run does;
        // compare the canonical state hash, not just the tick counter.
        let mut manual_state = initial.clone();
        while manual_state.tick.0 < target {
            anim_sim::step::step_once(&mut manual_state, &schedule, &mut manual)
                .expect("manual step");
        }
        assert_eq!(
            playback.state().canonical_hash().expect("prepared hash"),
            manual_state.canonical_hash().expect("manual hash"),
            "the session's warm-up at tick {target} diverged from stepping the \
             same ticks one at a time - the range's first frame would differ from \
             the full export's frame"
        );
    }

    /// The production seam, exercised in one call: a range start warms the
    /// simulation AND walks the face oracle over the skipped frames, solving
    /// each frame position exactly once (the rendered frame reuses the stored
    /// output instead of solving again).
    #[test]
    fn warm_up_solves_every_skipped_frame_once_in_order() {
        let (doc, scene_id) = sim_fixture();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let oracle = RecordingOracle { seen: seen.clone() };
        let mut playback =
            session(&doc, scene_id, Some(Box::new(oracle)), HistoryPolicy::Default);
        playback.warm_to(3).expect("warm");
        let seen = seen.lock().expect("oracle log").clone();
        let expected: Vec<FramePos> =
            (0..=3).map(|f| FramePos::from_f64(f as f64)).collect();
        assert_eq!(
            seen, expected,
            "a 3-frame range start must solve frames 0..=3 (ascending, exactly \
             once each) before the first rendered frame - a range export that \
             skips them is not the same frames cut from a full export"
        );
        assert_eq!(
            playback.state().tick.0,
            playback.state().clock.frame_to_tick(3).expect("tick").0,
            "the face solve advanced but the simulation did not land on frame 3"
        );
    }

    #[test]
    fn history_is_declared_before_a_nonzero_range_and_unknown_is_refused() {
        let (doc, scene_id) = sim_fixture();
        let playback = session(&doc, scene_id, None, HistoryPolicy::Default);
        assert_eq!(
            playback.history_frames(5).expect("history"),
            1,
            "velocity is current-minus-previous, so one prior render is the default"
        );
        assert_eq!(playback.first_render_frame(5).expect("first"), 4);
        assert_eq!(
            playback.first_render_frame(0).expect("first"),
            0,
            "frame 0 needs no previous render"
        );

        let unknown = session(&doc, scene_id, None, HistoryPolicy::Unknown);
        let error = unknown
            .first_render_frame(5)
            .expect_err("unknown history must refuse a nonzero range");
        assert!(
            error.to_string().contains("unknown"),
            "the refusal must say why, got: {error}"
        );
        assert_eq!(
            unknown.first_render_frame(0).expect("frame 0"),
            0,
            "frame 0 asks for no history, so it stays allowed"
        );
    }

    /// The plant's target: `assemble` is only valid after the warm-up. Removing
    /// the `warm_to` call cannot silently produce a frame from an un-advanced
    /// session.
    #[test]
    fn frame_assembly_without_warm_up_is_refused() {
        let (doc, scene_id) = sim_fixture();
        let mut playback = session(&doc, scene_id, None, HistoryPolicy::Default);
        let error =
            playback.assemble(0).expect_err("assembly before the warm-up must refuse");
        assert!(
            error.to_string().contains("warm-up"),
            "the refusal must name the missing warm-up, got: {error}"
        );
    }

    #[derive(Default)]
    struct RecordingOracle {
        seen: Arc<Mutex<Vec<FramePos>>>,
    }

    impl anim_playback::FaceOracle for RecordingOracle {
        fn solve_at(
            &mut self,
            at: FramePos,
            _: Option<anim_playback::FaceFraming>,
        ) -> anim_playback::PlaybackResult<FaceSolveOutput> {
            self.seen.lock().expect("oracle log").push(at);
            Ok(FaceSolveOutput {
                cel_key: None,
                verdict: anim_playback::FaceVerdict { lod: 0, cel_key_resolved: true },
                deform: anim_scene::face_deform::FaceDeformPacket::default(),
                stream: anim_sim::state::FaceStreamState {
                    version: anim_sim::state::FaceStreamState::VERSION,
                    character_id: 0,
                    epoch: 0,
                    draws: 0,
                    active: None,
                    rate_multiplier: 1.0,
                    next_start: FramePos::from_f64(0.0),
                    lod: 0,
                    stream_signature:
                        anim_project::schema::face_blink::blink_stream_signature(0, 0),
                },
            })
        }
    }
}
