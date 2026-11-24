//! Production export orchestration. All intermediate files belong to this job.
use crate::pipeline::CameraSampler;
use crate::settings::{AudioMode, CodecId, FFmpegTools};
use crate::FaceFraming;
use crate::{ExportError, ExportJob, ExportReport, ExportResult, PipelineStage};
use anim_core::{FramePos, FrameRate, Rational, SceneId};
use anim_project::{ProjectDocument, SceneData};
use anim_render::camera::CameraView;
use anim_scene::{SceneEvaluator, SceneSnapshot};
use anim_sim::state::{SimState, SimulationContext};
use std::path::Path;
use tokio::io::AsyncWriteExt;

/// The production warm-up entry point for a range: simulation through
/// `prepare_export`, then the face oracle across every skipped frame.
///
/// Kept as one function so the two facts spec line 724 binds are tested where
/// production calls them, not only in isolated helpers. `oracle` is `None` for
/// a face-less document, which is every certified fixture — in that case the
/// face half is a documented no-op and the simulation half must still run.
fn prepare_export_range(
    initial: &anim_sim::state::SimState,
    schedule: &anim_sim::events::TickSchedule,
    context: &mut anim_sim::state::SimulationContext,
    sampling: &FrameSampling<'_>,
    oracle: Option<&mut (dyn crate::face_gate::FaceOracle + '_)>,
    first_frame: i64,
) -> ExportResult<anim_sim::state::SimState> {
    let mut state = initial.clone();
    if let Some(oracle) = oracle {
        for frame_index in 0..first_frame {
            let position = sampling.position(frame_index)?;
            let framing = if sampling.scene.authored_cameras.is_empty() {
                None
            } else {
                advance_to_frame(
                    &mut state,
                    schedule,
                    context,
                    frame_index,
                    sampling.cancel,
                )?;
                let snapshot = sampling.snapshot(position)?;
                let camera = sampling.camera(&snapshot)?;
                face_framing(camera, &sampling.project.face, &snapshot, &state)?
            };
            state.face = Some(oracle.solve_at(position, framing)?.stream);
        }
    }
    prepare_export_state(&state, schedule, context, first_frame)
}

fn stage(job: &mut ExportJob, stage: PipelineStage) -> ExportResult<()> {
    job.cancellation_token.check()?;
    job.stage = stage;
    job.progress_sink.on_stage(stage, job.current_frame, job.total_frames);
    Ok(())
}

/// Warm the simulation to the first rendered frame through the spec's named
/// entry point.
///
/// Spec line 724 says "Export calls `prepare_export` before producing its
/// first frame." Before this function existed the export loop re-derived the
/// same warm-up by stepping `step_once` in a `while` at the top of the loop.
/// That happened to reach the same state (ADR-0033 measured it), but it made
/// the mandated function dead code and left no way to tell "warmed through
/// `prepare_export`" from "silently started at whatever tick the initial state
/// carried". The loop below now REQUIRES the state to already be at the
/// frame's tick; this is the only production place that moves it there.
fn prepare_export_state(
    initial: &anim_sim::state::SimState,
    schedule: &anim_sim::events::TickSchedule,
    context: &mut anim_sim::state::SimulationContext,
    first_frame: i64,
) -> ExportResult<anim_sim::state::SimState> {
    let target = initial
        .clock
        .frame_to_tick(first_frame)
        .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
    // `prepare_export` uses `SimulationMode::WarmUp`: every tick runs the same
    // `step_once`, but no checkpoint is captured. Export never reads the cache,
    // so capturing one here would be pure memory (spec §14.10).
    anim_sim::step::prepare_export(initial, schedule, context, Some(target))
        .map_err(|e| ExportError::SimulationFailed(e.to_string()))
}

/// The same time conversion and camera sampling are used during warm-up and
/// on rendered frames. Only the latter certify strict cels.
struct FrameSampling<'a> {
    project: &'a ProjectDocument,
    scene: &'a SceneData,
    scene_id: SceneId,
    fps: FrameRate,
    aspect: Rational,
    sampler: Option<CameraSampler>,
    cancel: &'a crate::CancellationToken,
}

impl FrameSampling<'_> {
    fn snapshot(&self, position: FramePos) -> ExportResult<std::sync::Arc<SceneSnapshot>> {
        SceneEvaluator::evaluate(self.project, self.scene_id, position)
            .map_err(|e| ExportError::SimulationFailed(e.to_string()))
    }

    fn position(&self, frame: i64) -> ExportResult<FramePos> {
        self.cancel.check()?;
        let output = FramePos::new(frame, Rational::zero())
            .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
        let time = self
            .fps
            .time_of(output)
            .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
        self.project
            .frame_rate
            .frame_containing(time)
            .map_err(|e| ExportError::SimulationFailed(e.to_string()))
    }

    fn camera(&self, snapshot: &SceneSnapshot) -> ExportResult<Option<CameraView>> {
        let Some(camera) = snapshot
            .cameras
            .iter()
            .find(|camera| camera.active)
            .and_then(|camera| self.scene.authored_cameras.get(&camera.id))
        else {
            return Ok(None);
        };
        let sample = self.sampler.ok_or_else(|| {
            ExportError::Camera(
                "an authored camera requires a driver camera sampler".into(),
            )
        })?;
        sample(camera, snapshot.position, self.aspect).map(Some)
    }
}

fn face_framing(
    camera: Option<CameraView>,
    face: &anim_project::schema::FaceData,
    snapshot: &SceneSnapshot,
    state: &SimState,
) -> ExportResult<Option<FaceFraming>> {
    let Some(camera) = camera else { return Ok(None) };
    let node = face
        .target_node
        .and_then(|id| snapshot.nodes.iter().find(|node| node.id == id))
        .ok_or_else(|| {
            ExportError::Camera(
                "camera-driven face LOD requires a face target in the scene".into(),
            )
        })?;
    let world = match state.bodies.binary_search_by_key(&node.id, |body| body.id) {
        Ok(index) => glam::Mat4::from_translation(glam::Vec3::from_array(
            state.bodies[index].position,
        )),
        Err(_) => anim_render::draw_list::scene_node_transform(node, Some(&camera)),
    };
    if !world.is_finite() {
        return Err(ExportError::Camera("nonfinite face target transform".into()));
    }
    Ok(Some(FaceFraming {
        screen_height: if node.visible { camera.screen_height(world) } else { 0.0 },
        close_up: camera.close_up,
        side: camera.face_side(world),
    }))
}

fn advance_to_frame(
    state: &mut SimState,
    schedule: &anim_sim::events::TickSchedule,
    context: &mut SimulationContext,
    frame: i64,
    cancel: &crate::CancellationToken,
) -> ExportResult<()> {
    let tick = state
        .clock
        .frame_to_tick(frame)
        .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
    while state.tick < tick {
        cancel.check()?;
        anim_sim::step::step_once(state, schedule, context)
            .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
    }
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
    let initial =
        context.initial().map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
    // Spec line 724, before anything is rendered or encoded. The loop's guard
    // makes this call load-bearing: without it the first frame is refused,
    // because the loop no longer catches the state up from tick zero.
    //
    // The face solver is stateful per frame position (§41:2429), and the export
    // loop consults it for every RENDERED frame. A range export must enter its
    // first frame with the stream a full export would have, so the same call
    // solves the frames it skips too. (Blink replays deterministically from a
    // position, so this is exactness/refusal parity, not a pixel fix —
    // ADR-0033 records the measurement.)
    let aspect = Rational::new(i128::from(settings.width), i128::from(settings.height))
        .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;
    let mut state = prepare_export_range(
        &initial,
        &schedule,
        &mut context,
        &FrameSampling {
            project: &job.project,
            scene: &job.project.scenes[&scene_id],
            scene_id,
            fps: settings.fps,
            aspect,
            sampler: job.camera_sampler,
            cancel: &job.cancellation_token,
        },
        job.face_oracle.as_deref_mut(),
        settings.frames.start,
    )?;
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
    if let Some(sampler) = &mut gpu_memory {
        sampler.sample()?;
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
        let mut last_position = None;
        stage(job, PipelineStage::RenderingFrames)?;
        for frame_index in settings.frames.start..settings.frames.end {
            job.cancellation_token.check()?;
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
            // The range's first frame was reached by `prepare_export` before
            // the loop started; every later frame is reached by the tail
            // advance at the bottom of the previous iteration. A mismatch means
            // the warm-up did not run (or ran to the wrong tick), and silently
            // stepping the state up here would re-create the very deviation
            // spec line 724 exists to forbid - so refuse instead.
            if state.tick.0 != target_tick {
                return Err(ExportError::SimulationFailed(format!(
                    "export frame {frame_index} needs tick {target_tick} but the \
                     simulation is at tick {}: `prepare_export` must land the \
                     range's first frame before rendering starts (spec line 724)",
                    state.tick.0
                )));
            }
            let scene = &job.project.scenes[&scene_id];
            let sampling = FrameSampling {
                project: &job.project,
                scene,
                scene_id,
                fps: settings.fps,
                aspect,
                sampler: job.camera_sampler,
                cancel: &job.cancellation_token,
            };
            let position = sampling.position(frame_index)?;
            let snapshot = sampling.snapshot(position)?;
            let camera = sampling.camera(&snapshot)?;
            let framing = if job.face_oracle.is_some() {
                face_framing(camera, &job.project.face, &snapshot, &state)?
            } else {
                None
            };
            // #29-a strict gate + #29-R4 deform feed (spec §41 lines 2461/2468).
            // The oracle is consulted for EVERY frame of the range, covered or
            // not, strict or not: the blink stream is position-stateful and
            // must advance exactly once per rendered frame, and the deform
            // packet it carries is a default-mode product feature. The
            // REFUSAL remains strict-only and binds only frames an authored
            // record covers, which is the only situation where a close-up cel
            // was expected to draw.
            let face_out = match job.face_oracle.as_deref_mut() {
                Some(oracle) => Some(oracle.solve_at(position, framing)?),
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
            let face = &job.project.face;
            let cel = if let (Some(_), Some(out)) = (framing, &face_out) {
                let picked = match (out.verdict.lod, out.cel_key) {
                    (crate::FaceVerdict::L0, Some(key)) => {
                        anim_scene::face_state::publish_keyed_face_cel(
                            face, &cel_index, position, key,
                        )?
                    }
                    _ => None,
                };
                if job.face_strict
                    && out.verdict.lod == crate::FaceVerdict::L0
                    && picked.is_none()
                {
                    if let Some(record) =
                        face.overrides.iter().find(|record| record.covers(position))
                    {
                        return Err(ExportError::MissingL0CelKey {
                            record: record.id.0,
                            frame: frame_index,
                        });
                    }
                }
                picked
            } else {
                let picked =
                    anim_scene::face_state::publish_face_cel(face, &cel_index, position)?;
                if job.face_strict {
                    if let (Some(cel), Some(out)) = (&picked, &face_out) {
                        crate::face_gate::check_strict(
                            &out.verdict,
                            cel.record.0,
                            frame_index,
                        )?;
                    }
                }
                picked
            };
            let sim_frame = anim_sim::state::extract_frame(&state)
                .map_err(|e| ExportError::SimulationFailed(e.to_string()))?;
            let timeline_cut = !scene.authored_cameras.is_empty()
                && last_position.is_some_and(|last| {
                    scene.markers.iter().any(|marker| {
                        marker.kind == anim_project::MarkerKind::Cut
                            && last < marker.at
                            && marker.at <= position
                    })
                });
            let mut frame = anim_render::draw_list::extract_frame_with_camera(
                &snapshot,
                &sim_frame,
                renderer.previous_frame_state(),
                anim_render::RenderQuality::Export,
                camera.as_ref(),
                timeline_cut,
            )
            .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
            // Task 08: publish solved rig transforms onto bound artwork.
            // Build bone -> solved-world from the sim character packets, and
            // art -> bone from the saved bindings, then substitute full
            // affine transforms before depth/sort (depth/z retained by the
            // draw list). A hidden/absent art node has no draw item and is
            // skipped; dual ownership is refused.
            if !sim_frame.characters.is_empty() && !scene.characters.is_empty() {
                let mut solved_mat4: std::collections::BTreeMap<
                    anim_core::NodeId,
                    glam::Mat4,
                > = std::collections::BTreeMap::new();
                let mut solved_affines: std::collections::BTreeMap<
                    anim_core::NodeId,
                    [f64; 6],
                > = std::collections::BTreeMap::new();
                let mut bindings: std::collections::BTreeMap<
                    anim_core::NodeId,
                    anim_core::NodeId,
                > = std::collections::BTreeMap::new();
                let mut skins = std::collections::BTreeMap::new();
                for binding in scene.characters.values() {
                    for (art, ab) in &binding.bindings {
                        if !binding.skins.contains_key(art) {
                            bindings.insert(*art, ab.bone);
                        }
                    }
                    for (art, skin) in &binding.skins {
                        skins.insert(*art, skin);
                    }
                }
                for cf in &sim_frame.characters {
                    for (id, affine) in &cf.world_affines {
                        solved_affines.insert(anim_core::NodeId::from_u128(*id), *affine);
                        solved_mat4.insert(
                            anim_core::NodeId::from_u128(*id),
                            anim_render::draw_bones::character_affine_to_mat4(*affine),
                        );
                    }
                }
                let authored: std::collections::BTreeMap<
                    anim_core::NodeId,
                    anim_scene::snapshot::EvaluatedNode,
                > = snapshot.nodes.iter().map(|n| (n.id, n.clone())).collect();
                anim_render::draw_bones::apply_character_attachments(
                    &mut frame,
                    &solved_mat4,
                    &authored,
                    &bindings,
                )
                .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
                for (art, skin) in skins {
                    let Some(item) = frame.items.iter().find(|item| item.entity == art)
                    else {
                        continue;
                    };
                    let key = anim_render::skinning::MeshKey {
                        entity: art,
                        draw_index: item.draw_index,
                    };
                    let topology = anim_render::skinning::topology_version(skin);
                    let previous = renderer.previous_frame_state().previous_mesh(
                        key,
                        topology,
                        skin.vertices.len(),
                    );
                    let z = if camera.as_ref().is_some_and(|camera| camera.perspective) {
                        -(authored[&art].z as f32)
                    } else {
                        0.0
                    };
                    let geometry = anim_render::skinning::mesh_geometry(
                        skin,
                        &solved_affines,
                        previous,
                        z,
                    )
                    .map_err(|e| ExportError::GpuRenderFailed(e.to_string()))?;
                    frame.meshes.insert(key, geometry);
                }
            }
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
            last_position = Some(position);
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
            // Leave the state at the NEXT rendered frame's tick. The range's
            // first frame is `prepare_export`'s job (above); this tail advance
            // only covers frames the loop actually renders, so it cannot
            // substitute for the mandated warm-up at a non-zero start.
            if frame_index + 1 < settings.frames.end {
                advance_to_frame(
                    &mut state,
                    &schedule,
                    &mut context,
                    frame_index + 1,
                    &job.cancellation_token,
                )?;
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
    //! The two warm-up seams, tested without a GPU or an encoder: the
    //! simulation must be WARMED through `prepare_export` (not merely stepped
    //! somewhere near the target), and the face oracle must have seen every
    //! skipped frame before the first rendered one.

    use super::{prepare_export_range, prepare_export_state, FrameSampling};
    use anim_core::{
        EmitterSettings, FramePos, FrameRate, NodeId, SpringEdge, SpringEdgeId,
    };
    use anim_project::{NodeData, ProjectDocument, SceneData};
    use std::collections::BTreeMap;

    /// A scene with two emitters and a spring, so the state at any non-zero
    /// tick carries particles and moved bodies. Without that, "warmed to tick
    /// N" and "still at tick 0" would be the same value and every assertion
    /// below would be vacuous.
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

    #[test]
    fn prepare_export_state_lands_on_the_first_frame_and_matches_manual_stepping() {
        let (doc, scene_id) = sim_fixture();
        let mut context = anim_sim::state::SimulationContext::build(doc, scene_id, 0, 1)
            .expect("context");
        let initial = context.initial().expect("initial state");
        let schedule = context.schedule.clone();
        let first_frame = 5;
        let prepared = prepare_export_state(&initial, &schedule, &mut context, first_frame)
            .expect("prepare export");
        let target = initial.clock.frame_to_tick(first_frame).expect("tick").0;

        assert_eq!(
            prepared.tick.0, target,
            "prepare_export landed at tick {} instead of the first frame's tick \
             {target} - a non-zero range would render the wrong simulation state",
            prepared.tick.0
        );
        assert!(
            !prepared.particles.is_empty(),
            "the fixture emitted no particles by tick {target}, so 'prepared' \
             and 'initial' are indistinguishable here and the assertions below \
             would prove nothing"
        );

        // The warm-up is only correct if it is exactly what a forward run does;
        // compare the canonical state hash, not just the tick counter.
        let mut manual = initial.clone();
        while manual.tick.0 < target {
            anim_sim::step::step_once(&mut manual, &schedule, &mut context)
                .expect("manual step");
        }
        assert_eq!(
            prepared.canonical_hash().expect("prepared hash"),
            manual.canonical_hash().expect("manual hash"),
            "prepare_export's state at tick {target} diverged from stepping the \
             same ticks one at a time - the range's first frame would differ from \
             the full export's frame"
        );
    }

    /// The production seam, exercised in one call: a range start warms the
    /// simulation AND walks the face oracle over the skipped frames. Removing
    /// either half inside `prepare_export_range` turns one of these assertions
    /// red, which is why the plant for this slice targets this function rather
    /// than only its two helpers.
    #[test]
    fn prepare_export_range_warms_both_the_simulation_and_the_face() {
        let (doc, scene_id) = sim_fixture();
        let mut context =
            anim_sim::state::SimulationContext::build(doc.clone(), scene_id, 0, 1)
                .expect("context");
        let initial = context.initial().expect("initial state");
        let schedule = context.schedule.clone();
        let mut oracle = RecordingOracle { seen: Vec::new() };
        let prepared = prepare_export_range(
            &initial,
            &schedule,
            &mut context,
            &FrameSampling {
                project: &doc,
                scene: &doc.scenes[&scene_id],
                scene_id,
                fps: doc.frame_rate,
                aspect: anim_core::Rational::new(1, 1).unwrap(),
                sampler: None,
                cancel: &crate::CancellationToken::default(),
            },
            Some(&mut oracle),
            3,
        )
        .expect("prepare range");

        assert_eq!(
            prepared.tick.0,
            initial.clock.frame_to_tick(3).expect("tick").0,
            "the simulation half of the range warm-up did not land on frame 3"
        );
        let expected: Vec<FramePos> =
            (0..3).map(|f| FramePos::from_f64(f as f64)).collect();
        assert_eq!(
            oracle.seen, expected,
            "the production call did not warm the face oracle over frames 0..3"
        );
    }

    struct RecordingOracle {
        seen: Vec<FramePos>,
    }

    impl crate::face_gate::FaceOracle for RecordingOracle {
        fn solve_at(
            &mut self,
            at: FramePos,
            _: Option<crate::FaceFraming>,
        ) -> crate::ExportResult<crate::FaceSolveOutput> {
            self.seen.push(at);
            Ok(crate::FaceSolveOutput {
                cel_key: None,
                verdict: crate::FaceVerdict { lod: 0, cel_key_resolved: true },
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

    #[test]
    fn warm_face_oracle_solves_every_skipped_frame_in_order() {
        let (doc, scene_id) = sim_fixture();
        let mut context =
            anim_sim::state::SimulationContext::build(doc.clone(), scene_id, 0, 1)
                .expect("context");
        let initial = context.initial().expect("initial state");
        let schedule = context.schedule.clone();
        let mut oracle = RecordingOracle { seen: Vec::new() };
        prepare_export_range(
            &initial,
            &schedule,
            &mut context,
            &FrameSampling {
                project: &doc,
                scene: &doc.scenes[&scene_id],
                scene_id,
                fps: doc.frame_rate,
                aspect: anim_core::Rational::new(1, 1).unwrap(),
                sampler: None,
                cancel: &crate::CancellationToken::default(),
            },
            Some(&mut oracle),
            4,
        )
        .expect("warm");
        let expected: Vec<FramePos> =
            (0..4).map(|f| FramePos::from_f64(f as f64)).collect();
        assert_eq!(
            oracle.seen, expected,
            "a 4-frame range start must solve frames 0..4 (ascending, exactly \
             once each) before the first rendered frame - a range export that \
             skips them is not the same frames cut from a full export"
        );
    }
}
