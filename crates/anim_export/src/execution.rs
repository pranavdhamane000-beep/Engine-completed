//! Production export orchestration. All intermediate files belong to this job.
use crate::settings::{AudioMode, CodecId, FFmpegTools};
use crate::{ExportError, ExportJob, ExportReport, ExportResult, PipelineStage};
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
    let cel_index =
        anim_scene::face_state::CelAssetIndex::from_manifest(&job.project.assets);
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
    let mut context =
        anim_sim::state::SimulationContext::build(job.project.clone(), scene_id, 120, 8)
            .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
    let schedule = context.schedule.clone();
    let mut state =
        context.initial().map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
    stage(job, PipelineStage::RenderingAudio)?;
    let mut audio_spec =
        anim_audio::time::OfflineAudioSpec::new(settings.frames, settings.fps);
    audio_spec.chunk_samples = settings.chunk_samples;
    let audio_samples = if settings.audio == AudioMode::None {
        0
    } else {
        let snapshot =
            SceneEvaluator::evaluate_frame(&job.project, scene_id, settings.frames.start)
                .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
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

    // WP23 Slice E0: artwork reaches pixels.
    //
    // Before this block, an exported frame was a flat tint whatever the project
    // contained: `decode_png_rgba8` had no caller outside `anim_assets`, the
    // scene shaders had no sampler, and `node.asset` only decided whether a quad
    // was drawn. Now every Image asset the document declares is decoded through
    // the pinned PNG decoder, packed into one padded atlas (a function of asset
    // identities, not of map iteration order - see anim_render::texture), and
    // uploaded; draw items carry their asset id, and the renderer resolves it to
    // a rectangle per instance.
    //
    // A project with no images keeps the 1x1 fallback atlas and draws EXACTLY
    // the pixels it drew before this block existed, which is what kept the G5
    // goldens byte-identical through this change.
    {
        let mut images: Vec<(anim_core::id::AssetId, anim_render::RgbaImage)> = Vec::new();
        // Built here rather than reused from the validation above: the outer
        // `resolver` borrows `job` immutably, and holding it across the stage
        // transitions below would make the whole function single-borrow.
        let resolver =
            anim_assets::AssetResolver::new(&job.asset_store, &job.project.assets);
        for (id, entry) in job.project.assets.records.iter() {
            if entry.kind != anim_assets::AssetKind::Image {
                continue;
            }
            let resolved = resolver
                .resolve_verified(*id)
                .map_err(|e| ExportError::MissingAsset(e.to_string()))?;
            let bytes = std::fs::read(&resolved.canonical_path).map_err(|e| {
                ExportError::MissingAsset(format!(
                    "{}: {e}",
                    resolved.canonical_path.display()
                ))
            })?;
            let decoded =
                anim_assets::decode::dispatch(entry.kind, entry.importer_version, &bytes)
                    .map_err(|e| ExportError::MissingAsset(format!("decode {id}: {e}")))?;
            match decoded {
                anim_assets::decode::DecodedAsset::Image(image) => {
                    images.push((
                        *id,
                        anim_render::RgbaImage {
                            width: image.width,
                            height: image.height,
                            pixels: image.rgba,
                        },
                    ));
                }
                // A manifest entry declared Image but the pinned decoder handed
                // back PCM: the kind and the bytes disagree, and drawing either
                // interpretation silently would be a guess.
                anim_assets::decode::DecodedAsset::Audio(_) => {
                    return Err(ExportError::MissingAsset(format!(
                        "asset {id} is declared Image but decoded as audio"
                    )));
                }
            }
        }
        if !images.is_empty() {
            let atlas = anim_render::pack_atlas(&images)
                .map_err(|e| ExportError::InvalidSettings(format!("atlas: {e}")))?;
            renderer
                .set_atlas(&device, &queue, atlas)
                .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
        }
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
            let time = settings
                .fps
                .time_of(
                    anim_core::FramePos::new(frame_index, anim_core::Rational::zero())
                        .map_err(|e| ExportError::InvalidSettings(e.to_string()))?,
                )
                .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
            // Frames to ticks has ONE home: `SimulationClock::frame_to_tick`
            // (spec §14.6). The route this replaced re-derived the same number by
            // asking the tick-rate FrameRate `frame_containing(time)` - correct
            // when the sample point lands exactly on a frame boundary, and a
            // second implementation of a rule that already had one. The export
            // test's reference render used to do it a THIRD way (`tick < i`),
            // which agreed with production only because this fixture happens to
            // carry `ticks_per_frame: 1`; at 2 it would have quietly compared
            // against half the simulation.
            let target_tick = state
                .clock
                .frame_to_tick(frame_index)
                .map_err(|e| ExportError::SimulationFailed(e.to_string()))?
                .0;
            while state.tick.0 < target_tick {
                job.cancellation_token.check()?;
                anim_sim::step::step_once(&mut state, &schedule, &mut context)
                    .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
            }
            let position = job
                .project
                .frame_rate
                .frame_containing(time)
                .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
            let cel = anim_scene::face_state::publish_face_cel(
                &job.project.face,
                &cel_index,
                position,
            )?;
            // #29-a strict gate + #29-R4 deform feed (spec §41 lines 2461/2468).
            // The oracle is consulted for EVERY frame of the range, covered or
            // not, strict or not: the blink stream is position-stateful and
            // must advance exactly once per rendered frame, and the deform
            // packet it carries is a default-mode product feature. The
            // REFUSAL remains strict-only and binds only frames an authored
            // record covers, which is the only situation where a close-up cel
            // was expected to draw.
            let face_out = match job.face_oracle.as_deref_mut() {
                Some(oracle) => Some(oracle.solve_at(position)?),
                None if job.face_strict => {
                    return Err(ExportError::InvalidSettings(
                        "strict export requires a face solve oracle; the driver \
                         supplied strict mode without one"
                            .into(),
                    ))
                }
                None => None,
            };
            // #29-R2: the solved stream position rides the sim state, so any
            // checkpoint taken from this state (and, for face-bearing scenes,
            // any canonical-hash fold of it) covers the blink stream. The
            // stamp costs one small clone per frame and changes NOTHING for
            // face-less drives - they never enter this branch.
            if let Some(out) = &face_out {
                state.face = Some(out.stream.clone());
            }
            if job.face_strict {
                if let (Some(cel), Some(out)) = (&cel, &face_out) {
                    crate::face_gate::check_strict(
                        &out.verdict,
                        cel.record.0,
                        frame_index,
                    )?;
                }
            }
            let snapshot = SceneEvaluator::evaluate(&job.project, scene_id, position)
                .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
            let sim_frame = anim_sim::state::extract_frame(&state)
                .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
            let mut frame = anim_render::draw_list::extract_frame(
                &snapshot,
                &sim_frame,
                renderer.previous_frame_state(),
                anim_render::RenderQuality::Export,
            )
            .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
            // R4: deform the bound parts BEFORE the cel path runs, so a
            // cull_mask omits DEFORMED parts - spec 2461's chain in order.
            if let Some(out) = &face_out {
                anim_render::draw_bones::apply_face_deform(&mut frame, &out.deform)
                    .map_err(ExportError::face_deform)?;
            }
            if let Some(cel) = &cel {
                anim_render::face_draw::apply_face_cel(
                    &mut frame,
                    cel,
                    &job.project.face.parts,
                )
                .map_err(ExportError::face_draw)?;
            }
            let rendered = renderer
                .render_scene(&device, &queue, &frame)
                .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
            let mut bytes =
                readback.read_texture(&device, &queue, &rendered.texture, frame_index)?;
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
