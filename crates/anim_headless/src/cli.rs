//! Validated CLI schema and stable exit mapping (spec §18.3, §18.9).
//!
//! The CLI parses export settings, validates them, and runs the export
//! pipeline with proper exit codes.

use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(name = "anim_export", version, about = "Headless animation export")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Export a project to video
    Export {
        /// Project file path
        #[arg(short, long)]
        project: PathBuf,

        /// Output file path
        #[arg(short, long)]
        output: PathBuf,

        /// Frame range (e.g., "0..100")
        #[arg(short, long, default_value = "0..100")]
        frames: String,

        /// Frame rate (e.g. "24000/1001"). Must equal the document's own frame
        /// rate; omit it to take the rate from the document.
        #[arg(long)]
        fps: Option<String>,

        /// Output width
        #[arg(long, default_value = "1920")]
        width: u32,

        /// Output height
        #[arg(long, default_value = "1080")]
        height: u32,

        /// Video codec
        #[arg(long, default_value = "h264-mp4")]
        codec: String,

        /// Quality profile
        #[arg(long, default_value = "high")]
        quality: String,

        /// Alpha mode
        #[arg(long, default_value = "reject")]
        alpha: String,

        /// Opaque RGB background, six hexadecimal digits (requires --alpha composite)
        #[arg(long)]
        background: Option<String>,

        /// Audio mode
        #[arg(long, default_value = "none")]
        audio: String,

        /// Concurrent GPU readback slots (default 3). A tunable, not a knob that
        /// changes the answer: two exports of the same scene at different slot
        /// counts must publish identical bytes.
        #[arg(long, default_value_t = 3)]
        readback_slots: u32,

        /// Overwrite existing file
        #[arg(long)]
        overwrite: bool,

        /// Timeout in seconds
        #[arg(long, default_value = "300")]
        timeout: u64,

        /// Block the export when the face solves at LOD L0 with a cel key that
        /// the authored cel library does not contain (spec §41: "Missing L0 cel
        /// key blocks strict export."). Off by default: non-strict export is
        /// byte-identical to every run certified before #29.
        #[arg(long)]
        strict: bool,
        /// Report the export process's DXGI GPU usage, budget, and peak RAM.
        #[arg(long)]
        gpu_telemetry: bool,
    },
    /// Run determinism gate on a frozen scene (spec §20.7)
    Determinism {
        /// Frozen scene file path (project+scene+manifest text)
        #[arg(short, long)]
        scene: PathBuf,

        /// Number of frames to evaluate
        #[arg(short, long)]
        frames: u64,

        /// Checkpoint cadence in frames
        #[arg(long, default_value = "120")]
        cadence: u64,

        /// Audio chunk size in samples
        #[arg(long, default_value = "1024")]
        audio_chunk: u64,

        /// Readback ring slot count
        #[arg(long, default_value = "4")]
        readback_slots: u32,

        /// Output directory for report.json
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Validate a character pack or legacy trim table without writing files
    ValidateCharacterPack {
        /// Pack directory containing pack.json
        #[arg(long, conflicts_with = "trim_table")]
        pack: Option<PathBuf>,

        /// Existing trim_table.json for migration validation
        #[arg(long, conflicts_with = "pack")]
        trim_table: Option<PathBuf>,

        /// Repository root used to resolve legacy source paths
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// Import a character pack into a project and content-addressed asset store
    ImportCharacterPack {
        /// Pack directory containing pack.json
        #[arg(long)]
        pack: PathBuf,

        /// Destination project document
        #[arg(long)]
        output: PathBuf,

        /// Asset store root; must be the output document's parent
        #[arg(long)]
        asset_root: PathBuf,

        /// Project frame rate in num/den form
        #[arg(long, default_value = "24/1")]
        fps: String,

        /// Import only this rig; omit to import every rig on one shared actor
        #[arg(long)]
        rig: Option<String>,

        /// Whole-character scale override
        #[arg(long)]
        clip_scale: Option<f64>,

        /// Imported scene name override
        #[arg(long)]
        scene_name: Option<String>,

        /// Replace an existing destination after assets are committed
        #[arg(long)]
        overwrite: bool,
    },
}

impl Cli {
    pub fn run(self) -> Result<(), Box<dyn std::error::Error>> {
        let command = self.command;
        match command {
            Command::Export {
                project,
                output,
                frames,
                fps,
                width,
                height,
                codec,
                quality,
                alpha,
                background,
                audio,
                readback_slots,
                overwrite,
                timeout,
                strict,
                gpu_telemetry,
            } => run_export(
                project,
                output,
                frames,
                fps,
                width,
                height,
                codec,
                quality,
                alpha,
                background,
                audio,
                readback_slots,
                overwrite,
                timeout,
                strict,
                gpu_telemetry,
            ),
            Command::Determinism {
                scene,
                frames,
                cadence,
                audio_chunk,
                readback_slots,
                out,
            } => run_determinism(scene, frames, cadence, audio_chunk, readback_slots, out),
            Command::ValidateCharacterPack { pack, trim_table, root } => {
                run_validate_character_pack(pack, trim_table, root)
            }
            Command::ImportCharacterPack {
                pack,
                output,
                asset_root,
                fps,
                rig,
                clip_scale,
                scene_name,
                overwrite,
            } => run_import_character_pack(
                pack, output, asset_root, fps, rig, clip_scale, scene_name, overwrite,
            ),
        }
    }
}

fn run_validate_character_pack(
    pack: Option<PathBuf>,
    trim_table: Option<PathBuf>,
    root: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let report = match (pack, trim_table, root) {
        (Some(pack), None, None) => crate::character_pack::validate_pack(&pack)?,
        (None, Some(trim_table), Some(root)) => {
            crate::character_pack::validate_legacy_trim_table(&trim_table, &root)?
        }
        _ => {
            return Err(anyhow::anyhow!(
                "provide exactly one of --pack or --trim-table (with --root)"
            )
            .into())
        }
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    if !report.passed() {
        return Err(anyhow::anyhow!(
            "character-pack validation failed with {} error(s)",
            report.error_count()
        )
        .into());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_import_character_pack(
    pack: PathBuf,
    output: PathBuf,
    asset_root: PathBuf,
    fps: String,
    rig: Option<String>,
    clip_scale: Option<f64>,
    scene_name: Option<String>,
    overwrite: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let overwritten = output.exists();
    if overwritten && !overwrite {
        return Err(anyhow::anyhow!(
            "destination '{}' already exists; pass --overwrite to replace it",
            output.display()
        )
        .into());
    }
    let output_parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if normalized_path(output_parent)? != normalized_path(&asset_root)? {
        return Err(anyhow::anyhow!(
            "--asset-root must be the output document's parent directory"
        )
        .into());
    }
    let loaded = crate::character_pack::load_character_pack(&pack, rig.as_deref())?;
    let output_absolute = normalized_path(&output)?;
    if loaded.input_paths.contains(&output_absolute) {
        return Err(anyhow::anyhow!(
            "output document would overwrite a character-pack input"
        )
        .into());
    }
    if is_asset_object_path(&output_absolute) {
        return Err(
            anyhow::anyhow!("output document must not be inside assets/objects").into()
        );
    }
    let frame_rate = parse_frame_rate(&fps)?;
    let options = anim_project::CharacterPackImportOptions {
        project_id: anim_project::character_pack_project_id(
            &loaded.manifest.character_id,
            &loaded.rig.rig_id,
        ),
        scene_id: anim_project::character_pack_scene_id(
            &loaded.manifest.character_id,
            &loaded.rig.rig_id,
        ),
        frame_rate,
        rig_id: Some(loaded.rig.rig_id.clone()),
        clip_scale,
        scene_name,
    };
    let build = if rig.is_some() {
        anim_project::import_character_pack(
            &loaded.manifest,
            &loaded.rig,
            &loaded.master,
            &loaded.trim,
            &loaded.asset_bytes,
            options.clone(),
        )?
    } else {
        let inputs: Vec<_> = loaded
            .rigs
            .iter()
            .map(|loaded| anim_project::CharacterPackRigInput {
                rig: &loaded.rig,
                master: &loaded.master,
                trim: &loaded.trim,
            })
            .collect();
        let mut all_options = options.clone();
        all_options.rig_id = None;
        anim_project::import_character_pack_rigs(
            &loaded.manifest,
            &inputs,
            &loaded.asset_bytes,
            all_options,
        )?
    };

    let store = anim_assets::AssetStore::new(&asset_root);
    if !output_parent.as_os_str().is_empty() {
        std::fs::create_dir_all(output_parent)?;
    }
    store.ensure_layout()?;
    let canonical_output_parent = std::fs::canonicalize(output_parent)?;
    if canonical_output_parent != std::fs::canonicalize(&asset_root)? {
        return Err(anyhow::anyhow!(
            "--asset-root and output parent resolve to different directories"
        )
        .into());
    }
    let canonical_output = canonical_output_parent.join(
        output
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("output document has no file name"))?,
    );
    if is_asset_object_path(&canonical_output) {
        return Err(
            anyhow::anyhow!("output document must not be inside assets/objects").into()
        );
    }
    let objects: std::collections::BTreeMap<[u8; 32], &Vec<u8>> =
        build.objects.iter().map(|(hash, bytes)| (hash.0, bytes)).collect();
    let mut atlas_images = Vec::with_capacity(build.document.assets.records.len());
    for entry in build.document.assets.records.values() {
        let bytes = objects.get(&entry.content_hash.0).ok_or_else(|| {
            anyhow::anyhow!(
                "import build is missing object {}",
                entry.content_hash.to_hex()
            )
        })?;
        let image = anim_assets::image::decode_png_rgba8(bytes)?;
        atlas_images.push((
            entry.asset_id,
            anim_render::texture::RgbaImage {
                width: image.width,
                height: image.height,
                pixels: image.rgba,
            },
        ));
    }
    let atlas = anim_render::texture::pack_atlas_pages(&atlas_images)?;
    for entry in build.document.assets.records.values() {
        let bytes = objects.get(&entry.content_hash.0).ok_or_else(|| {
            anyhow::anyhow!(
                "import build is missing object {}",
                entry.content_hash.to_hex()
            )
        })?;
        let imported = anim_assets::import(
            &store,
            entry.asset_id,
            entry.display_name.clone(),
            anim_assets::AssetKind::Image,
            entry.importer_version,
            bytes.as_slice(),
        )?;
        if imported.asset_id != entry.asset_id
            || imported.content_hash != entry.content_hash
            || imported.byte_length != entry.byte_length
        {
            return Err(anyhow::anyhow!(
                "persisted asset {} does not match the imported manifest",
                entry.asset_id
            )
            .into());
        }
    }
    let ids: Vec<_> = build.document.assets.records.keys().copied().collect();
    anim_assets::AssetResolver::new(&store, &build.document.assets).verify_all(&ids)?;

    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let saved = if overwrite {
        anim_project::save_atomic(&build.document, &output)?
    } else {
        anim_project::save_atomic_no_replace(&build.document, &output)?
    };
    let scene = build
        .document
        .scenes
        .get(&options.scene_id)
        .ok_or_else(|| anyhow::anyhow!("imported scene is missing"))?;
    let report = serde_json::json!({
        "status": "pass",
        "character_id": loaded.manifest.character_id,
        "rig_id": build.imported_rig,
        "rigs": build.imported_rigs,
        "project_id": options.project_id.to_string(),
        "scene_id": options.scene_id.to_string(),
        "scene_name": scene.name,
        "document_hash": build.document_hash.full_hex(),
        "assets": build.document.assets.records.len(),
        "objects": build.objects.len(),
        "atlas": {
            "width": atlas.pages.iter().map(|page| page.width).max().unwrap_or(0),
            "height": atlas.pages.iter().map(|page| page.height).max().unwrap_or(0),
            "pages": atlas.pages.len(),
        },
        "skipped_variants": build.skipped_variants,
        "output": output.display().to_string(),
        "asset_root": asset_root.display().to_string(),
        "overwritten": overwritten,
        "durability_warning": saved.durability_warning,
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn normalized_path(path: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if path.exists() {
        Ok(path.canonicalize()?)
    } else {
        Ok(std::path::absolute(path)?)
    }
}

fn is_asset_object_path(path: &Path) -> bool {
    let components: Vec<_> =
        path.components().map(|component| component.as_os_str()).collect();
    components.windows(2).any(|pair| {
        pair[0].to_string_lossy().eq_ignore_ascii_case("assets")
            && pair[1].to_string_lossy().eq_ignore_ascii_case("objects")
    })
}

#[allow(clippy::too_many_arguments)]
fn run_export(
    project: PathBuf,
    output: PathBuf,
    frames: String,
    fps: Option<String>,
    width: u32,
    height: u32,
    codec: String,
    quality: String,
    alpha: String,
    background: Option<String>,
    audio: String,
    readback_slots: u32,
    overwrite: bool,
    timeout: u64,
    strict: bool,
    gpu_telemetry: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    // Parse frame range
    let frames = parse_frame_range(&frames)?;

    // The document is read BEFORE the rate is chosen, because the rate is the
    // document's property: an omitted --fps takes it from there, and an explicit
    // one is an assertion `validate` refuses when it disagrees.
    let document = anim_project::load_document(&project)?;

    // Parse frame rate
    let fps = match fps {
        Some(text) => parse_frame_rate(&text)?,
        None => document.frame_rate,
    };

    // Parse codec
    let codec = parse_codec(&codec)?;

    // Parse quality
    let quality = parse_quality(&quality)?;

    // Parse alpha mode
    let alpha = parse_alpha(&alpha)?;

    // Parse audio mode
    let audio = parse_audio(&audio)?;

    // Build export settings
    let settings = anim_export::ExportSettings {
        schema_version: 1,
        frames,
        fps,
        width,
        height,
        codec,
        quality,
        alpha,
        audio,
        destination: output,
        overwrite,
        background_color: background
            .map(|value| -> Result<[u8; 4], Box<dyn std::error::Error>> {
                if value.len() != 6 || !value.is_ascii() {
                    return Err("background must contain six RGB hexadecimal digits".into());
                }
                Ok([
                    u8::from_str_radix(&value[0..2], 16)?,
                    u8::from_str_radix(&value[2..4], 16)?,
                    u8::from_str_radix(&value[4..6], 16)?,
                    255,
                ])
            })
            .transpose()?,
        chunk_samples: 1024,
        readback_slots,
    };

    if timeout == 0 {
        return Err("timeout must be nonzero".into());
    }
    let resolved = settings.validate(&document)?;
    let working_dir = anim_export::create_job_temp_dir(&settings.destination)?;
    let manifest_hash = anim_assets::manifest_digest(&document.assets)?;
    let manifest = anim_export::ExportManifest::new(
        &document,
        &manifest_hash.full_hex(),
        &resolved,
        working_dir,
    )?;
    // #29-a strict gate + #29-R4 deform feed. The oracle rides ANY face-bearing
    // export - the solver is production, not a strict-mode appendix (ADR-0031).
    // A strict run over an EMPTY face keeps face_strict true with nothing to
    // solve; that combination is a documented no-op, byte-proven by the test of
    // the same name.
    //
    // Task 24: the production driver type now lives in `anim_playback`, which
    // sits above the solver. `anim_export::FaceOracle` is a re-export of the
    // same trait, so the job field type is unchanged.
    let scene_id = *document
        .scenes
        .keys()
        .next()
        .ok_or_else(|| anyhow::anyhow!("project has no scene"))?;
    let face = anim_playback::SolverFaceOracle::from_document(&document, scene_id)?;
    let face_strict = strict && face.is_some();
    let face_oracle: Option<Box<dyn anim_export::FaceOracle>> =
        face.map(|oracle| Box::new(oracle) as Box<dyn anim_export::FaceOracle>);
    let job = anim_export::ExportJob {
        manifest,
        resolved,
        project: document,
        asset_store: anim_assets::AssetStore::new(
            project.parent().unwrap_or(std::path::Path::new(".")),
        ),
        current_frame: 0,
        total_frames: u64::try_from(settings.frames.end - settings.frames.start)?,
        stage: anim_export::PipelineStage::Validating,
        cancellation_token: anim_export::CancellationToken::default(),
        progress_sink: Box::new(anim_export::ConsoleProgressSink::new()),
        gpu_telemetry,
        face_strict,
        camera_sampler: Some(crate::camera::sample),
        face_oracle,
    };
    let runtime = tokio::runtime::Runtime::new()?;
    let report = runtime.block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(timeout),
            anim_export::ExportPipeline::new(job).execute(),
        )
        .await
    })??;
    if gpu_telemetry {
        let mut report = serde_json::to_value(&report)?;
        report["peak_rss_bytes"] = peak_rss_bytes()?.into();
        println!("{report}");
    } else {
        println!("{}", serde_json::to_string(&report)?);
    }

    Ok(())
}

/// The one place in the workspace where the face solver and the export gate
/// meet is now `anim_playback::SolverFaceOracle`: that crate sits above the
/// solver, so the mapping (and its single refusal predicate) has one home. This
/// driver constructs it; it no longer carries a private copy.
fn parse_frame_range(
    s: &str,
) -> Result<anim_core::time::FrameRange, Box<dyn std::error::Error>> {
    let parts: Vec<&str> = s.split("..").collect();
    if parts.len() != 2 {
        return Err("frame range must be in format 'start..end'".into());
    }
    let start: i64 = parts[0].parse()?;
    let end: i64 = parts[1].parse()?;
    Ok(anim_core::time::FrameRange::new(start, end)?)
}

fn parse_frame_rate(
    s: &str,
) -> Result<anim_core::time::FrameRate, Box<dyn std::error::Error>> {
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() != 2 {
        return Err("frame rate must be in format 'num/den'".into());
    }
    let num: u32 = parts[0].parse()?;
    let den: u32 = parts[1].parse()?;
    Ok(anim_core::time::FrameRate::new(num, den)?)
}

fn parse_codec(s: &str) -> Result<anim_export::CodecId, Box<dyn std::error::Error>> {
    match s.to_lowercase().as_str() {
        "h264-mp4" | "h264mp4" => Ok(anim_export::CodecId::H264Mp4),
        "h264-mov" | "h264mov" => Ok(anim_export::CodecId::H264Mov),
        "prores-mov" | "proresmov" => Ok(anim_export::CodecId::ProresMov),
        "png-sequence" | "png" => Ok(anim_export::CodecId::PngSequence),
        _ => Err(format!("unknown codec: {}", s).into()),
    }
}

fn parse_quality(
    s: &str,
) -> Result<anim_export::QualityProfile, Box<dyn std::error::Error>> {
    match s.to_lowercase().as_str() {
        "lossless" => Ok(anim_export::QualityProfile::Lossless),
        "high" => Ok(anim_export::QualityProfile::High),
        "medium" => Ok(anim_export::QualityProfile::Medium),
        "preview" => Ok(anim_export::QualityProfile::Preview),
        _ => Err(format!("unknown quality: {}", s).into()),
    }
}

// parse_color removed (unused); color-a formats are parsed by parse_alpha/parse_audio.

/// Parse an export alpha-mode CLI value.
fn parse_alpha(
    s: &str,
) -> Result<anim_export::ExportAlphaMode, Box<dyn std::error::Error>> {
    match s.to_lowercase().as_str() {
        "reject" => Ok(anim_export::ExportAlphaMode::Reject),
        "premultiply" => Ok(anim_export::ExportAlphaMode::Premultiply),
        "keep" => Ok(anim_export::ExportAlphaMode::Keep),
        "composite" => Ok(anim_export::ExportAlphaMode::CompositeOver),
        _ => Err(format!("unknown alpha mode: {}", s).into()),
    }
}

fn parse_audio(s: &str) -> Result<anim_export::AudioMode, Box<dyn std::error::Error>> {
    match s.to_lowercase().as_str() {
        "none" => Ok(anim_export::AudioMode::None),
        "pcm" | "pcm_s16le" => Ok(anim_export::AudioMode::PcmS16le),
        "aac" => Ok(anim_export::AudioMode::Aac),
        _ => Err(format!("unknown audio mode: {}", s).into()),
    }
}

/// Run determinism gate on a frozen scene (spec §20.7).
///
/// The measurement itself lives in `crate::determinism`, which drives the
/// engine's own document loader, stepper, event canonicalization and offline
/// mixer. This function only reads the clock, asks for peak RSS, and writes the
/// report the release gate parses.
///
/// The report keeps the flat key names the gate and the §20.7 tests read
/// (`frames`, `frame_input_hash`, `pcm_hash`, `simulation_hash`, `event_hash`,
/// `peak_rss_bytes`) and adds `engine`, which echoes what was actually consumed:
/// the loaded document's own digest, the measured vs claimed scene triple, the
/// cadence in TICKS, the chunk size, the mixed sample-frame count and the
/// readback slot count - the last one labelled unexercised rather than implied.
fn run_determinism(
    scene_path: PathBuf,
    frames: u64,
    cadence: u64,
    audio_chunk: u64,
    readback_slots: u32,
    out_dir: PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::fs;
    use std::time::Instant;

    let start = Instant::now();
    let artifacts =
        crate::determinism::run(&scene_path, frames, cadence, audio_chunk, readback_slots)?;
    let elapsed = start.elapsed().as_micros() as u64;
    let peak_rss = peak_rss_bytes().unwrap_or(0);

    let report = serde_json::json!({
        "frames": artifacts.frames,
        "ticks": artifacts.ticks,
        "frame_input_hash": artifacts.frame_input_hash.full_hex(),
        "pcm_hash": artifacts.pcm_hash.full_hex(),
        "simulation_hash": artifacts.simulation_hash.full_hex(),
        "event_hash": artifacts.event_hash.full_hex(),
        "peak_rss_bytes": peak_rss,
        "elapsed_us": elapsed,
        "cadence": artifacts.cadence_frames,
        "engine": {
            "document_hash": artifacts.document_hash.full_hex(),
            "ticks": artifacts.ticks,
            "ticks_per_frame": artifacts.ticks_per_frame,
            "cadence_ticks": artifacts.cadence_ticks,
            "schedule_occurrences": artifacts.schedule_occurrences,
            "audio_chunk_samples": artifacts.audio_chunk_samples,
            "audio_sample_frames": artifacts.audio_sample_frames,
            "audio_cue_occurrences": artifacts.audio_cue_occurrences,
            "measured_nodes": artifacts.measured.nodes,
            "measured_tracks": artifacts.measured.tracks,
            "measured_events": artifacts.measured.events,
            "claimed_nodes": artifacts.claimed.nodes,
            "claimed_tracks": artifacts.claimed.tracks,
            "claimed_events": artifacts.claimed.events,
            "readback_slots": artifacts.readback_slots,
            "readback_exercised": false,
            "readback_note": "this runner folds no GPU artifact, so the slot count is echoed \n                              and NOT consumed here; the spec 20.7 slot-equivalence property is \n                              enforced on the export path, where a ReadbackRing is actually built \n                              from settings.readback_slots - see ADR-0026 and the tests \n                              export_slot_count_cannot_change_the_artifact and \n                              export_refuses_zero_readback_slots. ADR-0023 9's original reason for \n                              not wiring this here (no typed no-adapter refusal in production) was \n                              removed by ADR-0024 D4; the runner still has no reason to render, \n                              which is a scoping choice, not a missing capability"
        },
    });

    fs::create_dir_all(&out_dir)?;
    let report_path = out_dir.join("report.json");
    fs::write(&report_path, serde_json::to_vec_pretty(&report)?)?;

    println!(
        "Determinism run complete: {} frames / {} ticks in {} µs",
        artifacts.frames, artifacts.ticks, elapsed
    );
    println!("Report written to: {}", report_path.display());
    println!("  frame_input_hash: {}", artifacts.frame_input_hash.full_hex());
    println!("  pcm_hash: {}", artifacts.pcm_hash.full_hex());
    println!("  simulation_hash: {}", artifacts.simulation_hash.full_hex());
    println!("  event_hash: {}", artifacts.event_hash.full_hex());
    println!("  document_hash: {}", artifacts.document_hash.full_hex());
    println!("  peak_rss_bytes: {}", peak_rss);

    Ok(())
}

/// Peak RSS of THIS process via the Windows performance API.
fn peak_rss_bytes() -> Result<u64, Box<dyn std::error::Error>> {
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;

        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>())?,
            PageFaultCount: 0,
            PeakWorkingSetSize: 0,
            WorkingSetSize: 0,
            QuotaPeakPagedPoolUsage: 0,
            QuotaPagedPoolUsage: 0,
            QuotaPeakNonPagedPoolUsage: 0,
            QuotaNonPagedPoolUsage: 0,
            PagefileUsage: 0,
            PeakPagefileUsage: 0,
            PrivateUsage: 0,
        };
        let self_handle = unsafe { GetCurrentProcess() };
        let ok = unsafe {
            GetProcessMemoryInfo(
                self_handle,
                &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX
                    as *mut PROCESS_MEMORY_COUNTERS,
                counters.cb,
            )
        };
        if ok.is_err() {
            return Err("GetProcessMemoryInfo failed".into());
        }
        Ok(u64::try_from(counters.PeakWorkingSetSize)?)
    }
    #[cfg(not(windows))]
    {
        Err("peak_rss_bytes: no non-Windows RSS source".into())
    }
}
