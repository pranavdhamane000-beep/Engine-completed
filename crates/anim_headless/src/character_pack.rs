use anim_assets::image::{
    alpha_stats as shared_alpha_stats, decode_png_rgba8, inspect_png_rgba8,
};
use anim_core::id::AssetId;
use anim_render::texture::{pack_atlas_pages, RgbaImage};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

const ATLAS_LIMIT: u32 = 4096;
const TOLERANCE: f64 = 1e-6;
const MAX_JOINT_DISK_SAMPLES: usize = 16_384;
const MAX_JOINT_SWEEP_CHECKS: usize = 2_000_000;

use anim_project::schema::character_pack::{
    canonical_asset_path, canonical_character_pack_part_names, validate_character_pack_rig,
    CharacterPackManifest, CharacterPackMasterSpec, CharacterPackPart,
    CharacterPackReference, CharacterPackRig, CharacterPackTrimRow, CharacterPackTrimTable,
    CHARACTER_PACK_SCHEMA_VERSION as PACK_SCHEMA_VERSION,
    CHARACTER_PACK_TRIM_SCHEMA_VERSION as TRIM_SCHEMA_VERSION,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyTrimTable {
    schema_version: u32,
    canvas: [u32; 2],
    viewport: [u32; 2],
    view_height_world: f64,
    units_per_pixel: f64,
    #[serde(rename = "note")]
    _note: String,
    parts: Vec<LegacyTrimRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyTrimRow {
    part: String,
    source: String,
    canvas: [u32; 2],
    trim: [u32; 4],
    pivot: [f64; 2],
    opaque_pixels: u64,
    offset_px: [f64; 2],
    scale_units: [f64; 2],
}

#[derive(Debug, Clone)]
struct RowData {
    part: String,
    canvas: [u32; 2],
    trim: [u32; 4],
    pivot: [f64; 2],
    opaque_pixels: u64,
    offset_px: [f64; 2],
    scale_units: [f64; 2],
}

impl From<&CharacterPackTrimRow> for RowData {
    fn from(row: &CharacterPackTrimRow) -> Self {
        Self {
            part: row.part.clone(),
            canvas: row.canvas,
            trim: row.trim,
            pivot: row.pivot,
            opaque_pixels: row.opaque_pixels,
            offset_px: row.offset_px,
            scale_units: row.scale_units,
        }
    }
}

impl From<&LegacyTrimRow> for RowData {
    fn from(row: &LegacyTrimRow) -> Self {
        Self {
            part: row.part.clone(),
            canvas: row.canvas,
            trim: row.trim,
            pivot: row.pivot,
            opaque_pixels: row.opaque_pixels,
            offset_px: row.offset_px,
            scale_units: row.scale_units,
        }
    }
}

#[derive(Debug, Clone)]
struct TrimMetrics {
    canvas: [u32; 2],
    viewport: [u32; 2],
    view_height_world: f64,
    units_per_pixel: f64,
}

#[derive(Debug)]
struct PngInfo {
    width: u32,
    height: u32,
    srgb: bool,
}

#[derive(Debug)]
struct DecodedPart {
    name: String,
    image: anim_assets::image::DecodedImage,
    trim: [u32; 4],
    pivot: [f64; 2],
}

#[derive(Debug)]
struct PackedImage {
    name: String,
    image: anim_assets::image::DecodedImage,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum CheckStatus {
    Pass,
    Fail,
    Skip,
}

#[derive(Debug, Serialize)]
struct CheckReport {
    status: CheckStatus,
    detail: String,
}

#[derive(Debug, Serialize)]
struct AtlasReport {
    width: u32,
    height: u32,
    pages: usize,
    images: usize,
}

#[derive(Debug, Serialize)]
struct RigReport {
    rig_id: String,
    view: String,
    parts: usize,
    images: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct ValidationReport {
    schema_version: u32,
    status: String,
    mode: String,
    certification: String,
    character_id: Option<String>,
    rig_count: usize,
    image_count: usize,
    checks: BTreeMap<String, CheckReport>,
    rigs: Vec<RigReport>,
    atlas: Option<AtlasReport>,
    errors: Vec<String>,
}

impl ValidationReport {
    pub fn passed(&self) -> bool {
        self.status == "pass"
    }

    pub fn error_count(&self) -> usize {
        self.errors.len()
    }
}

struct Validation {
    mode: &'static str,
    certification: String,
    character_id: Option<String>,
    checks: BTreeMap<String, CheckReport>,
    errors: Vec<String>,
    images: Vec<PackedImage>,
    asset_paths: BTreeSet<String>,
    rigs: Vec<RigReport>,
}

impl Validation {
    fn new(mode: &'static str, certification: &str, character_id: Option<String>) -> Self {
        Self {
            mode,
            certification: certification.to_string(),
            character_id,
            checks: BTreeMap::new(),
            errors: Vec::new(),
            images: Vec::new(),
            asset_paths: BTreeSet::new(),
            rigs: Vec::new(),
        }
    }

    fn pass(&mut self, check: &str, detail: impl Into<String>) {
        self.checks
            .entry(check.to_string())
            .or_insert(CheckReport { status: CheckStatus::Pass, detail: detail.into() });
    }

    fn fail(&mut self, check: &str, message: impl Into<String>) {
        let message = message.into();
        self.errors.push(message.clone());
        self.checks.insert(
            check.to_string(),
            CheckReport { status: CheckStatus::Fail, detail: message },
        );
    }

    fn skip(&mut self, check: &str, detail: impl Into<String>) {
        self.checks
            .entry(check.to_string())
            .or_insert(CheckReport { status: CheckStatus::Skip, detail: detail.into() });
    }

    fn finish(mut self) -> ValidationReport {
        self.errors.sort();
        self.errors.dedup();
        let image_count = self.images.len();
        let atlas = self.pack_atlas();
        let status = if self.errors.is_empty() { "pass" } else { "fail" }.to_string();
        ValidationReport {
            schema_version: 1,
            status,
            mode: self.mode.to_string(),
            certification: self.certification,
            character_id: self.character_id,
            rig_count: self.rigs.len(),
            image_count,
            checks: self.checks,
            rigs: self.rigs,
            atlas,
            errors: self.errors,
        }
    }

    fn pack_atlas(&mut self) -> Option<AtlasReport> {
        if self.images.is_empty() {
            self.fail("atlas", "no export images were supplied");
            return None;
        }
        self.images.sort_by(|a, b| a.name.cmp(&b.name));
        let mut images = Vec::with_capacity(self.images.len());
        for (index, item) in self.images.drain(..).enumerate() {
            let image = RgbaImage {
                width: item.image.width,
                height: item.image.height,
                pixels: item.image.rgba,
            };
            images.push((AssetId::from_u128(index as u128 + 1), image));
        }
        match pack_atlas_pages(&images) {
            Ok(atlas) => {
                let width = atlas.pages.iter().map(|page| page.width).max().unwrap_or(0);
                let height = atlas.pages.iter().map(|page| page.height).max().unwrap_or(0);
                self.pass(
                    "atlas",
                    if atlas.pages.len() == 1 {
                        format!("packed {} images into {}x{}", images.len(), width, height)
                    } else {
                        format!(
                            "packed {} images into {} pages ({}x{} max)",
                            images.len(),
                            atlas.pages.len(),
                            width,
                            height
                        )
                    },
                );
                if width > ATLAS_LIMIT || height > ATLAS_LIMIT {
                    self.fail("atlas", "packed atlas exceeds the validator limit");
                }
                Some(AtlasReport {
                    width,
                    height,
                    pages: atlas.pages.len(),
                    images: images.len(),
                })
            }
            Err(error) => {
                self.fail(
                    "atlas",
                    format!("real atlas packer refused the images: {error}"),
                );
                None
            }
        }
    }
}

pub fn validate_pack(pack: &Path) -> Result<ValidationReport> {
    let root = pack.canonicalize().context("canonicalize character pack")?;
    ensure!(root.is_dir(), "character pack path is not a directory: {}", pack.display());
    let manifest_path = resolve_relative(&root, "pack.json")?;
    let manifest: CharacterPackManifest = read_json(&manifest_path)?;
    let mut validation =
        Validation::new("pack", "full_pack", Some(manifest.character_id.clone()));

    validate_manifest(&mut validation, &manifest);
    validate_references(&mut validation, &root, &manifest.reference);

    let mut rigs = manifest.rigs.clone();
    rigs.sort_by(|a, b| a.rig_id.cmp(&b.rig_id));
    for entry in rigs {
        let rig_dir = resolve_relative(&root, &entry.path)?;
        ensure!(rig_dir.is_dir(), "rig path '{}' is not a directory", entry.path);
        let master_relative = format!("{}/master_spec.json", entry.path.replace('\\', "/"));
        let trim_relative = format!("{}/trim_table.json", entry.path.replace('\\', "/"));
        let master: CharacterPackMasterSpec =
            read_json(&resolve_relative(&root, &master_relative)?)?;
        let trim: CharacterPackTrimTable =
            read_json(&resolve_relative(&root, &trim_relative)?)?;
        validate_rig(&mut validation, &root, &manifest, &entry, &master, &trim)?;
    }

    if validation.rigs.is_empty() {
        validation.fail("pack_schema", "pack contains no rigs");
    }
    Ok(validation.finish())
}

pub(crate) struct LoadedCharacterRig {
    pub rig: CharacterPackRig,
    pub master: CharacterPackMasterSpec,
    pub trim: CharacterPackTrimTable,
}

pub(crate) struct LoadedCharacterPack {
    pub manifest: CharacterPackManifest,
    pub rig: CharacterPackRig,
    pub master: CharacterPackMasterSpec,
    pub trim: CharacterPackTrimTable,
    pub rigs: Vec<LoadedCharacterRig>,
    pub asset_bytes: BTreeMap<String, Vec<u8>>,
    pub input_paths: BTreeSet<PathBuf>,
}

pub(crate) fn load_character_pack(
    pack: &Path,
    rig_id: Option<&str>,
) -> Result<LoadedCharacterPack> {
    let root = pack.canonicalize().context("canonicalize character pack")?;
    let mut snapshot: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut input_paths = BTreeSet::new();
    let manifest_bytes =
        read_snapshot_file(&root, "pack.json", &mut snapshot, &mut input_paths)?;
    let manifest: CharacterPackManifest =
        serde_json::from_slice(&manifest_bytes).context("parse character-pack manifest")?;
    for path in [&manifest.reference.turnaround, &manifest.reference.expression] {
        read_snapshot_file(&root, path, &mut snapshot, &mut input_paths)?;
    }

    let mut rig_data = BTreeMap::new();
    let mut asset_bytes = BTreeMap::new();
    for entry in &manifest.rigs {
        let master_relative = format!("{}/master_spec.json", entry.path.replace('\\', "/"));
        let trim_relative = format!("{}/trim_table.json", entry.path.replace('\\', "/"));
        let master_bytes =
            read_snapshot_file(&root, &master_relative, &mut snapshot, &mut input_paths)?;
        let trim_bytes =
            read_snapshot_file(&root, &trim_relative, &mut snapshot, &mut input_paths)?;
        let master: CharacterPackMasterSpec =
            serde_json::from_slice(&master_bytes).context("parse master_spec.json")?;
        let trim: CharacterPackTrimTable =
            serde_json::from_slice(&trim_bytes).context("parse trim_table.json")?;
        for row in &trim.parts {
            read_snapshot_file(&root, &row.source, &mut snapshot, &mut input_paths)?;
            let bytes =
                read_snapshot_file(&root, &row.asset, &mut snapshot, &mut input_paths)?;
            asset_bytes.entry(row.asset.clone()).or_insert(bytes);
        }
        for cel in &master.key_cels {
            let bytes =
                read_snapshot_file(&root, &cel.asset, &mut snapshot, &mut input_paths)?;
            asset_bytes.entry(cel.asset.clone()).or_insert(bytes);
        }
        rig_data.insert(entry.rig_id.clone(), (entry.clone(), master, trim));
    }

    let selected = rig_id.unwrap_or(&manifest.default_rig);
    let (rig, master, trim) = rig_data
        .get(selected)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("rig '{selected}' is absent from pack manifest"))?;
    let rigs = manifest
        .rigs
        .iter()
        .map(|entry| {
            let (rig, master, trim) =
                rig_data.get(&entry.rig_id).cloned().ok_or_else(|| {
                    anyhow::anyhow!("rig '{}' is absent from pack manifest", entry.rig_id)
                })?;
            Ok(LoadedCharacterRig { rig, master, trim })
        })
        .collect::<Result<Vec<_>, anyhow::Error>>()?;

    let temporary =
        tempfile::tempdir().context("create character-pack validation snapshot")?;
    for (relative, bytes) in &snapshot {
        let destination = temporary.path().join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create snapshot directory for '{relative}'"))?;
        }
        fs::write(&destination, bytes)
            .with_context(|| format!("write snapshot file '{relative}'"))?;
    }
    let report = validate_pack(temporary.path())?;
    if !report.passed() {
        bail!("character-pack validation failed: {}", report.errors.join("; "));
    }
    Ok(LoadedCharacterPack { manifest, rig, master, trim, rigs, asset_bytes, input_paths })
}

fn read_snapshot_file(
    root: &Path,
    relative: &str,
    snapshot: &mut BTreeMap<String, Vec<u8>>,
    input_paths: &mut BTreeSet<PathBuf>,
) -> Result<Vec<u8>> {
    let path = resolve_relative(root, relative)?;
    input_paths.insert(path.clone());
    let key = canonical_asset_path(relative)?;
    if let Some(bytes) = snapshot.get(&key) {
        return Ok(bytes.clone());
    }
    let bytes = fs::read(&path)
        .with_context(|| format!("read character-pack file '{relative}'"))?;
    snapshot.insert(key, bytes.clone());
    Ok(bytes)
}

pub fn validate_legacy_trim_table(
    table_path: &Path,
    root: &Path,
) -> Result<ValidationReport> {
    let root = root.canonicalize().context("canonicalize legacy root")?;
    let table_path = table_path.canonicalize().context("canonicalize trim table")?;
    ensure!(table_path.starts_with(&root), "trim table escapes the supplied root");
    let table: LegacyTrimTable = read_json(&table_path)?;
    let mut validation = Validation::new("legacy_trim_table", "asset_integrity_only", None);
    validation.skip("pack_schema", "legacy trim-table mode has no pack.json");
    validation.skip("rig_schema", "legacy trim-table mode has no master_spec.json");
    validation.skip("hierarchy", "legacy trim-table mode has no authored hierarchy");
    validation.skip("joint_limits", "legacy trim-table mode has no joint limits");
    validation
        .skip("joint_sweep", "legacy trim-table mode has no hierarchy for compositing");
    validation.skip("swap_groups", "legacy trim-table mode has no swap-group manifest");
    validation.skip("key_cels", "legacy trim-table mode has no key-cel ranges");
    validation.skip("framing", "legacy trim-table mode has no reference shot framing");
    validation
        .skip("reference_assets", "legacy trim-table mode has no reference-sheet manifest");

    let metrics = TrimMetrics {
        canvas: table.canvas,
        viewport: table.viewport,
        view_height_world: table.view_height_world,
        units_per_pixel: table.units_per_pixel,
    };
    validate_metrics(&mut validation, &metrics);
    if table.schema_version != TRIM_SCHEMA_VERSION {
        validation.fail(
            "trim_schema",
            format!("unsupported trim schema version {}", table.schema_version),
        );
    } else {
        validation.pass("trim_schema", "trim schema version 1");
    }

    let trimmed_dir = table_path
        .parent()
        .context("trim table parent")?
        .join("trimmed")
        .canonicalize()
        .context("canonicalize trimmed asset directory")?;
    ensure!(trimmed_dir.starts_with(&root), "trimmed directory escapes the supplied root");
    let mut names = BTreeSet::new();
    let mut rows: Vec<&LegacyTrimRow> = table.parts.iter().collect();
    rows.sort_by(|a, b| a.part.cmp(&b.part));
    for row in rows {
        if !names.insert(row.part.clone()) {
            validation.fail("trim_schema", format!("duplicate trim row '{}'", row.part));
            continue;
        }
        if !valid_part_filename(&row.part) {
            validation.fail(
                "trim_schema",
                format!("trim row '{}' is not a single safe filename", row.part),
            );
            continue;
        }
        let source = resolve_relative(&root, &row.source)?;
        let asset = trimmed_dir.join(format!("{}.png", row.part));
        if asset.exists() {
            let canonical = asset.canonicalize().context("canonicalize trimmed asset")?;
            ensure!(
                canonical.starts_with(&trimmed_dir),
                "trimmed asset escapes its directory"
            );
        }
        if let Some(part) = validate_row(
            &mut validation,
            &RowData::from(row),
            &metrics,
            &source,
            &asset,
            &row.source,
            &format!("trimmed/{}.png", row.part),
            None,
        ) {
            validation
                .images
                .push(PackedImage { name: row.part.clone(), image: part.image });
        }
    }
    validation.rigs.push(RigReport {
        rig_id: "legacy".to_string(),
        view: "legacy_trim_table".to_string(),
        parts: names.len(),
        images: validation.images.len(),
    });
    Ok(validation.finish())
}

fn validate_manifest(validation: &mut Validation, manifest: &CharacterPackManifest) {
    if manifest.schema_version != PACK_SCHEMA_VERSION {
        validation.fail(
            "pack_schema",
            format!("unsupported pack schema version {}", manifest.schema_version),
        );
    }
    if manifest.character_id.trim().is_empty() {
        validation.fail("pack_schema", "character_id must not be empty");
    }
    if manifest.alpha_mode != "straight" {
        validation.fail("pack_schema", "alpha_mode must be 'straight'");
    }
    if !matches!(
        manifest.mirror_policy.as_str(),
        "mirror_ok" | "require_left_variant" | "require_right_variant"
    ) {
        validation.fail("pack_schema", "mirror_policy is not recognized");
    }
    let mut ids = BTreeSet::new();
    for rig in &manifest.rigs {
        if rig.rig_id.trim().is_empty() || !ids.insert(rig.rig_id.clone()) {
            validation
                .fail("pack_schema", format!("duplicate or empty rig_id '{}'", rig.rig_id));
        }
        if rig.path.trim().is_empty() || rig.view.trim().is_empty() {
            validation.fail(
                "pack_schema",
                format!("rig '{}' has an empty path or view", rig.rig_id),
            );
        }
        if !matches!(rig.facing.as_str(), "+x" | "-x") {
            validation.fail(
                "pack_schema",
                format!("rig '{}' has invalid facing '{}'", rig.rig_id, rig.facing),
            );
        }
    }
    if !ids.contains(&manifest.default_rig) {
        validation.fail("pack_schema", "default_rig does not name a catalog entry");
    }
    if validation
        .checks
        .get("pack_schema")
        .is_none_or(|check| matches!(check.status, CheckStatus::Fail))
    {
        return;
    }
    validation.pass("pack_schema", "pack manifest is internally consistent");
}

fn validate_references(
    validation: &mut Validation,
    root: &Path,
    reference: &CharacterPackReference,
) {
    for (label, relative) in
        [("turnaround", &reference.turnaround), ("expression", &reference.expression)]
    {
        let path = match resolve_relative(root, relative) {
            Ok(path) => path,
            Err(error) => {
                validation.fail(
                    "reference_assets",
                    format!("{label} reference is invalid: {error}"),
                );
                continue;
            }
        };
        if load_png(validation, &path, relative, true).is_none() {
            validation.fail(
                "reference_assets",
                format!("{label} reference is not a valid sRGB RGBA8 PNG"),
            );
        }
    }
    if !validation
        .checks
        .get("reference_assets")
        .is_some_and(|check| matches!(check.status, CheckStatus::Fail))
    {
        validation.pass("reference_assets", "reference sheets exist and decode");
    }
}

fn validate_rig(
    validation: &mut Validation,
    root: &Path,
    manifest: &CharacterPackManifest,
    entry: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    trim: &CharacterPackTrimTable,
) -> Result<()> {
    let before_errors = validation.errors.len();
    let images_before = validation.images.len();
    if let Err(error) = validate_character_pack_rig(manifest, entry, master, trim) {
        validation.fail("rig_schema", error.to_string());
    }
    if master.schema_version != PACK_SCHEMA_VERSION
        || trim.schema_version != TRIM_SCHEMA_VERSION
    {
        validation.fail(
            "rig_schema",
            format!("rig '{}' has an unsupported schema version", entry.rig_id),
        );
    }
    if master.rig_id != entry.rig_id || trim.rig_id != entry.rig_id {
        validation.fail(
            "rig_schema",
            format!("rig '{}' ids disagree across manifests", entry.rig_id),
        );
    }
    if master.canvas != trim.canvas {
        validation.fail(
            "rig_schema",
            format!("rig '{}' canvas disagrees with trim table", entry.rig_id),
        );
    }
    if master.reference_viewport != trim.viewport {
        validation.fail(
            "rig_schema",
            format!("rig '{}' reference viewport disagrees with trim table", entry.rig_id),
        );
    }
    if !valid_point(master.root_origin_px, master.canvas) {
        validation.fail(
            "rig_schema",
            format!("rig '{}' root origin is outside the canvas", entry.rig_id),
        );
    }
    if !finite(master.ground_y_px)
        || master.ground_y_px < 0.0
        || master.ground_y_px > master.canvas[1] as f64
    {
        validation.fail(
            "rig_schema",
            format!("rig '{}' ground baseline is outside the canvas", entry.rig_id),
        );
    }
    if master.rotation_sign != -1 && master.rotation_sign != 1 {
        validation.fail(
            "rig_schema",
            format!("rig '{}' rotation_sign must be +1 or -1", entry.rig_id),
        );
    }
    if !finite(master.reference_clip_scale) || master.reference_clip_scale <= 0.0 {
        validation.fail(
            "framing",
            format!("rig '{}' reference_clip_scale must be positive", entry.rig_id),
        );
    }
    if !finite(master.reference_ground_offset_px)
        || !finite(master.reference_jump_lift_screen_px)
        || master.reference_jump_lift_screen_px < 0.0
    {
        validation.fail(
            "framing",
            format!("rig '{}' reference framing offsets must be finite", entry.rig_id),
        );
    }
    if validation.errors.len() == before_errors {
        validation
            .pass("rig_schema", format!("rig '{}' schema is consistent", entry.rig_id));
    }

    let metrics = TrimMetrics {
        canvas: trim.canvas,
        viewport: trim.viewport,
        view_height_world: trim.view_height_world,
        units_per_pixel: trim.units_per_pixel,
    };
    validate_metrics(validation, &metrics);

    let mut master_parts: BTreeMap<String, &CharacterPackPart> = BTreeMap::new();
    for part in &master.parts {
        if part.name.trim().is_empty()
            || master_parts.insert(part.name.clone(), part).is_some()
        {
            validation.fail(
                "hierarchy",
                format!(
                    "rig '{}' has duplicate or empty part '{}'",
                    entry.rig_id, part.name
                ),
            );
        }
        if !valid_point(part.pivot_px, master.canvas) {
            validation.fail(
                "hierarchy",
                format!(
                    "rig '{}' part '{}' pivot is outside the canvas",
                    entry.rig_id, part.name
                ),
            );
        }
    }
    validate_hierarchy(validation, entry, master, &master_parts);
    validate_joint_limits(validation, entry, master, &master_parts);
    validate_swaps(validation, entry, master, &master_parts);

    let mut trim_parts: BTreeMap<String, &CharacterPackTrimRow> = BTreeMap::new();
    for row in &trim.parts {
        if row.part.trim().is_empty() || trim_parts.insert(row.part.clone(), row).is_some()
        {
            validation.fail(
                "trim_schema",
                format!(
                    "rig '{}' has duplicate or empty trim row '{}'",
                    entry.rig_id, row.part
                ),
            );
        }
    }
    if master_parts.keys().ne(trim_parts.keys()) {
        validation.fail(
            "trim_schema",
            format!("rig '{}' master and trim part sets disagree", entry.rig_id),
        );
    }

    let mut decoded = Vec::new();
    let mut rows: Vec<&CharacterPackTrimRow> = trim.parts.iter().collect();
    rows.sort_by(|a, b| a.part.cmp(&b.part));
    for row in rows {
        let Some(master_part) = master_parts.get(&row.part) else { continue };
        let source = resolve_relative(root, &row.source)?;
        let asset = resolve_relative(root, &row.asset)?;
        let errors_before_row = validation.errors.len();
        if let Some(part) = validate_row(
            validation,
            &RowData::from(row),
            &metrics,
            &source,
            &asset,
            &row.source,
            &row.asset,
            Some(master_part.pivot_px),
        ) {
            if validation.errors.len() == errors_before_row {
                decoded.push(DecodedPart {
                    name: row.part.clone(),
                    image: part.image.clone(),
                    trim: part.trim,
                    pivot: part.pivot,
                });
            }
            let asset_key = canonical_asset_path(&row.asset)?;
            if validation.asset_paths.insert(asset_key) {
                validation.images.push(PackedImage {
                    name: format!("{}/{}", entry.rig_id, row.part),
                    image: part.image,
                });
            }
        }
    }

    validate_joint_sweep(validation, entry, master, &master_parts, &decoded);
    validate_key_cels(validation, root, entry, master, trim)?;
    validate_framing(validation, entry, master, trim);

    validation.rigs.push(RigReport {
        rig_id: entry.rig_id.clone(),
        view: entry.view.clone(),
        parts: master.parts.len(),
        images: validation.images.len() - images_before,
    });
    Ok(())
}

fn validate_metrics(validation: &mut Validation, metrics: &TrimMetrics) {
    if metrics.canvas[0] == 0
        || metrics.canvas[1] == 0
        || metrics.viewport[0] == 0
        || metrics.viewport[1] == 0
    {
        validation.fail("trim_schema", "canvas and viewport dimensions must be positive");
    }
    if !finite(metrics.view_height_world)
        || metrics.view_height_world <= 0.0
        || !finite(metrics.units_per_pixel)
        || metrics.units_per_pixel <= 0.0
    {
        validation.fail(
            "trim_schema",
            "view height and units-per-pixel must be positive and finite",
        );
        return;
    }
    let expected = metrics.view_height_world / metrics.viewport[1] as f64;
    if !finite(expected) || expected <= 0.0 {
        validation
            .fail("trim_schema", "computed units-per-pixel must be strictly positive");
    } else if (metrics.units_per_pixel - expected).abs() > expected * TOLERANCE {
        validation.fail(
            "trim_schema",
            format!(
                "units_per_pixel {} disagrees with view height/viewport ({expected})",
                metrics.units_per_pixel
            ),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_row(
    validation: &mut Validation,
    row: &RowData,
    metrics: &TrimMetrics,
    source_path: &Path,
    asset_path: &Path,
    source_label: &str,
    asset_label: &str,
    expected_pivot: Option<[f64; 2]>,
) -> Option<DecodedPart> {
    let before_errors = validation.errors.len();
    if row.canvas != metrics.canvas {
        validation.fail(
            "trim_registration",
            format!("'{}' canvas disagrees with the rig", row.part),
        );
    }
    if row.trim[2] == 0 || row.trim[3] == 0 {
        validation.fail("trim_registration", format!("'{}' has an empty trim", row.part));
        return None;
    }
    if row.trim[0].saturating_add(row.trim[2]) > metrics.canvas[0]
        || row.trim[1].saturating_add(row.trim[3]) > metrics.canvas[1]
    {
        validation.fail(
            "trim_registration",
            format!("'{}' trim escapes the master canvas", row.part),
        );
    }
    if !valid_point(row.pivot, metrics.canvas) {
        validation.fail(
            "trim_registration",
            format!("'{}' pivot escapes the master canvas", row.part),
        );
    }
    if expected_pivot.is_some_and(|pivot| point_distance(pivot, row.pivot) > TOLERANCE) {
        validation.fail(
            "trim_registration",
            format!("'{}' pivot disagrees with master_spec", row.part),
        );
    }
    let center = [
        row.trim[0] as f64 + row.trim[2] as f64 / 2.0,
        row.trim[1] as f64 + row.trim[3] as f64 / 2.0,
    ];
    let expected_offset = [center[0] - row.pivot[0], center[1] - row.pivot[1]];
    if point_distance(expected_offset, row.offset_px) > TOLERANCE {
        validation.fail(
            "trim_registration",
            format!("'{}' offset_px disagrees with trim center minus pivot", row.part),
        );
    }
    let expected_scale = [
        row.trim[2] as f64 * metrics.units_per_pixel,
        row.trim[3] as f64 * metrics.units_per_pixel,
    ];
    if point_distance(expected_scale, row.scale_units) > TOLERANCE {
        validation.fail(
            "trim_registration",
            format!("'{}' scale_units disagrees with trim size", row.part),
        );
    }

    let source = load_png(validation, source_path, source_label, false)?;
    let asset = load_png(validation, asset_path, asset_label, true)?;
    if source.width != metrics.canvas[0] || source.height != metrics.canvas[1] {
        validation.fail(
            "trim_registration",
            format!("'{}' source is not the declared master canvas", row.part),
        );
    }
    if asset.width != row.trim[2] || asset.height != row.trim[3] {
        validation.fail(
            "trim_registration",
            format!("'{}' trimmed asset dimensions disagree with trim", row.part),
        );
    }
    let (source_bounds, source_count, source_contamination) = alpha_stats(&source);
    let (asset_bounds, asset_count, asset_contamination) = alpha_stats(&asset);
    if source_contamination != 0 || asset_contamination != 0 {
        validation.fail(
            "alpha_hygiene",
            format!(
                "'{}' has {} zero-alpha RGB-contaminated pixels",
                row.part,
                source_contamination + asset_contamination
            ),
        );
    }
    if source_bounds != Some(row.trim) {
        validation.fail(
            "trim_registration",
            format!("'{}' source alpha bounds disagree with trim", row.part),
        );
    }
    if asset_bounds != Some([0, 0, row.trim[2], row.trim[3]]) {
        validation.fail(
            "trim_registration",
            format!("'{}' trimmed asset is not tightly alpha-bounded", row.part),
        );
    }
    if source_count != row.opaque_pixels || asset_count != row.opaque_pixels {
        validation.fail(
            "trim_registration",
            format!("'{}' opaque_pixels disagrees with decoded alpha", row.part),
        );
    }
    if !source_crop_matches(&source, &asset, row.trim) {
        validation.fail(
            "source_crop",
            format!("'{}' trimmed pixels disagree with the source crop", row.part),
        );
    }
    if validation.errors.len() == before_errors {
        validation.pass(
            "png_format",
            format!("'{}' is RGBA8 with an sRGB export asset", row.part),
        );
        validation
            .pass("alpha_hygiene", format!("'{}' has clean transparent pixels", row.part));
        validation.pass(
            "trim_registration",
            format!("'{}' trim, pivot, offset and scale agree", row.part),
        );
        validation.pass(
            "source_crop",
            format!("'{}' trimmed pixels equal the source crop", row.part),
        );
    }
    Some(DecodedPart {
        name: row.part.clone(),
        image: asset,
        trim: row.trim,
        pivot: row.pivot,
    })
}

fn validate_hierarchy(
    validation: &mut Validation,
    entry: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    parts: &BTreeMap<String, &CharacterPackPart>,
) {
    let before_errors = validation.errors.len();
    let mut z_slots: BTreeMap<i32, String> = BTreeMap::new();
    for pair in master.parts.windows(2) {
        if pair[0].z > pair[1].z {
            validation.fail(
                "hierarchy",
                format!("rig '{}' parts are not ordered by ascending z", entry.rig_id),
            );
        }
    }
    for part in &master.parts {
        let slot = part
            .swap_group
            .as_ref()
            .map_or_else(|| format!("part:{}", part.name), |group| format!("swap:{group}"));
        if let Some(existing) = z_slots.get(&part.z) {
            if existing != &slot {
                validation.fail(
                    "hierarchy",
                    format!(
                        "rig '{}' z {} is shared by different slots",
                        entry.rig_id, part.z
                    ),
                );
            }
        } else {
            z_slots.insert(part.z, slot);
        }
        if part.parent != "character_root" && !parts.contains_key(&part.parent) {
            validation.fail(
                "hierarchy",
                format!(
                    "rig '{}' part '{}' has missing parent '{}'",
                    entry.rig_id, part.name, part.parent
                ),
            );
        }
    }
    if validation.errors.len() == before_errors {
        validation.pass(
            "hierarchy",
            format!("rig '{}' hierarchy and z slots are valid", entry.rig_id),
        );
    }
}

fn validate_joint_limits(
    validation: &mut Validation,
    entry: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    parts: &BTreeMap<String, &CharacterPackPart>,
) {
    let before_errors = validation.errors.len();
    if master.joint_limits.is_empty() {
        validation
            .fail("joint_limits", format!("rig '{}' has no joint limits", entry.rig_id));
    }
    for part in &master.parts {
        if part.articulated
            && part.parent != "character_root"
            && !master.joint_limits.contains_key(&part.name)
        {
            validation.fail(
                "joint_limits",
                format!(
                    "rig '{}' articulated child '{}' has no joint limit",
                    entry.rig_id, part.name
                ),
            );
        }
    }
    for (name, limit) in &master.joint_limits {
        if !parts.contains_key(name) {
            validation.fail(
                "joint_limits",
                format!("rig '{}' limit names missing part '{}'", entry.rig_id, name),
            );
        }
        if !finite(limit.min_deg)
            || !finite(limit.max_deg)
            || limit.min_deg >= limit.max_deg
            || limit.min_deg < -180.0
            || limit.max_deg > 180.0
        {
            validation.fail(
                "joint_limits",
                format!(
                    "rig '{}' part '{}' has invalid limits [{}, {}]",
                    entry.rig_id, name, limit.min_deg, limit.max_deg
                ),
            );
        }
    }
    if validation.errors.len() == before_errors {
        validation
            .pass("joint_limits", format!("rig '{}' joint limits are valid", entry.rig_id));
    }
}

fn validate_swaps(
    validation: &mut Validation,
    entry: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    parts: &BTreeMap<String, &CharacterPackPart>,
) {
    let before_errors = validation.errors.len();
    let mut groups: BTreeMap<String, Vec<&CharacterPackPart>> = BTreeMap::new();
    for part in &master.parts {
        if let Some(group) = &part.swap_group {
            if group.trim().is_empty() {
                validation.fail(
                    "swap_groups",
                    format!(
                        "rig '{}' part '{}' has an empty swap group",
                        entry.rig_id, part.name
                    ),
                );
            }
            groups.entry(group.clone()).or_default().push(part);
        }
    }
    let has_groups = !groups.is_empty();
    for (group, members) in groups {
        if members.len() < 2 {
            validation.fail(
                "swap_groups",
                format!(
                    "rig '{}' swap group '{}' has fewer than two members",
                    entry.rig_id, group
                ),
            );
            continue;
        }
        let neutral_count = members.iter().filter(|member| member.neutral).count();
        if neutral_count != 1 {
            validation.fail(
                "swap_groups",
                format!(
                    "rig '{}' swap group '{}' must have exactly one neutral member",
                    entry.rig_id, group
                ),
            );
        }
        let first = members[0];
        for member in members.iter().skip(1) {
            if member.parent != first.parent
                || member.z != first.z
                || member.articulated != first.articulated
                || member.persistent != first.persistent
                || (member.length_px - first.length_px).abs() > TOLERANCE
                || point_distance(member.pivot_px, first.pivot_px) > TOLERANCE
            {
                validation.fail(
                    "swap_groups",
                    format!(
                        "rig '{}' swap group '{}' has misaligned member '{}'",
                        entry.rig_id, group, member.name
                    ),
                );
            }
        }
        if members.iter().any(|member| !parts.contains_key(&member.name)) {
            validation.fail(
                "swap_groups",
                format!(
                    "rig '{}' swap group '{}' references a missing part",
                    entry.rig_id, group
                ),
            );
        }
    }
    if validation.errors.len() == before_errors {
        if has_groups {
            validation.pass(
                "swap_groups",
                format!("rig '{}' swap groups are aligned", entry.rig_id),
            );
        } else {
            validation
                .skip("swap_groups", format!("rig '{}' has no swap groups", entry.rig_id));
        }
    }
    validation.skip(
        "swap_timing",
        "frame exclusivity is checked after project animation is authored",
    );
}

fn validate_joint_sweep(
    validation: &mut Validation,
    entry: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    _parts: &BTreeMap<String, &CharacterPackPart>,
    decoded: &[DecodedPart],
) {
    let before_errors = validation.errors.len();
    let by_name: BTreeMap<&str, &DecodedPart> =
        decoded.iter().map(|part| (part.name.as_str(), part)).collect();
    let mut tested = 0usize;
    let mut joints = 0usize;
    for part in &master.parts {
        if !part.articulated || part.parent == "character_root" {
            continue;
        }
        joints += 1;
        let name = part.name.as_str();
        let Some(limit) = master.joint_limits.get(name) else {
            validation.fail(
                "joint_sweep",
                format!("rig '{}' joint '{}' has no limit to sweep", entry.rig_id, name),
            );
            continue;
        };
        if !finite(limit.min_deg)
            || !finite(limit.max_deg)
            || limit.min_deg >= limit.max_deg
            || limit.min_deg < -180.0
            || limit.max_deg > 180.0
        {
            validation.fail(
                "joint_sweep",
                format!("rig '{}' joint '{}' has invalid sweep limits", entry.rig_id, name),
            );
            continue;
        }
        let sample_count = ((limit.max_deg - limit.min_deg) / 5.0).ceil() as usize + 1;
        if sample_count > 144 {
            validation.fail(
                "joint_sweep",
                format!(
                    "rig '{}' joint '{}' exceeds the sweep sample limit",
                    entry.rig_id, name
                ),
            );
            continue;
        }
        let Some(child) = by_name.get(name) else {
            validation.fail(
                "joint_sweep",
                format!("rig '{}' joint '{}' has no decoded child art", entry.rig_id, name),
            );
            continue;
        };
        let Some(parent) = by_name.get(part.parent.as_str()) else {
            validation.fail(
                "joint_sweep",
                format!(
                    "rig '{}' joint '{}' has no decoded parent art",
                    entry.rig_id, name
                ),
            );
            continue;
        };
        let thickness = [child.trim[2], child.trim[3], parent.trim[2], parent.trim[3]]
            .into_iter()
            .min()
            .unwrap_or(0) as f64;
        let radius = thickness * 0.5;
        if radius < 2.0 {
            validation.fail(
                "joint_sweep",
                format!(
                    "rig '{}' joint '{}' is too small for a pivot-disk test",
                    entry.rig_id, name
                ),
            );
            continue;
        }
        let inner = radius * 0.8;
        let estimated_samples = std::f64::consts::PI * inner * inner;
        if estimated_samples > MAX_JOINT_DISK_SAMPLES as f64
            || estimated_samples * sample_count as f64 > MAX_JOINT_SWEEP_CHECKS as f64
        {
            validation.fail(
                "joint_sweep",
                format!(
                    "rig '{}' joint '{}' exceeds the sweep work budget",
                    entry.rig_id, name
                ),
            );
            continue;
        }
        let mut samples = Vec::new();
        let bound = inner.ceil() as i32;
        for dy in -bound..=bound {
            for dx in -bound..=bound {
                if (dx * dx + dy * dy) as f64 <= inner * inner {
                    samples.push((dx, dy));
                }
            }
        }
        if samples.is_empty() {
            validation.fail(
                "joint_sweep",
                format!(
                    "rig '{}' joint '{}' has no pivot-disk samples",
                    entry.rig_id, name
                ),
            );
            continue;
        }
        let mut angle = limit.min_deg;
        let mut angles = Vec::new();
        while angle < limit.max_deg {
            angles.push(angle);
            angle += 5.0;
        }
        angles.push(limit.max_deg);
        for angle in angles {
            let radians = angle.to_radians() * master.rotation_sign as f64;
            let cos = radians.cos();
            let sin = radians.sin();
            for (dx, dy) in &samples {
                let x = child.pivot[0] + *dx as f64;
                let y = child.pivot[1] + *dy as f64;
                let parent_covered = alpha_at_master(parent, x, y) > 0;
                let source_x = child.pivot[0] + *dx as f64 * cos + *dy as f64 * sin;
                let source_y = child.pivot[1] - *dx as f64 * sin + *dy as f64 * cos;
                let child_covered = alpha_at_master(child, source_x, source_y) > 0;
                if !parent_covered && !child_covered {
                    validation.fail(
                        "joint_sweep",
                        format!("rig '{}' joint '{}' opens a pivot-disk hole at {angle:.1} degrees", entry.rig_id, name),
                    );
                    break;
                }
            }
            tested += 1;
        }
    }
    if validation.errors.len() == before_errors {
        if joints == 0 {
            validation.skip(
                "joint_sweep",
                format!("rig '{}' has no articulated child joints", entry.rig_id),
            );
        } else {
            validation.pass(
                "joint_sweep",
                format!("rig '{}' passed {tested} joint-angle samples", entry.rig_id),
            );
        }
    }
}

fn alpha_at_master(part: &DecodedPart, x: f64, y: f64) -> u8 {
    let local_x = x.floor() as i64 - part.trim[0] as i64;
    let local_y = y.floor() as i64 - part.trim[1] as i64;
    if local_x < 0
        || local_y < 0
        || local_x >= part.image.width as i64
        || local_y >= part.image.height as i64
    {
        return 0;
    }
    let index = ((local_y as usize * part.image.width as usize + local_x as usize) * 4) + 3;
    part.image.rgba[index]
}

fn validate_key_cels(
    validation: &mut Validation,
    root: &Path,
    entry: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    trim: &CharacterPackTrimTable,
) -> Result<()> {
    let before_errors = validation.errors.len();
    let canonical = match canonical_character_pack_part_names(master) {
        Ok(canonical) => canonical,
        Err(error) => {
            validation.fail("key_cels", error.to_string());
            return Ok(());
        }
    };
    let trim_by_name: BTreeMap<&str, &CharacterPackTrimRow> =
        trim.parts.iter().map(|row| (row.part.as_str(), row)).collect();
    let mut ranges = Vec::new();
    for cel in &master.key_cels {
        let target = if cel.target == "whole_character" {
            "whole_character".to_string()
        } else {
            match canonical.get(&cel.target) {
                Some(target) => target.clone(),
                None => {
                    validation.fail(
                        "key_cels",
                        format!(
                            "rig '{}' key cel names missing target '{}'",
                            entry.rig_id, cel.target
                        ),
                    );
                    continue;
                }
            }
        };
        if cel.start_frame >= cel.end_frame {
            validation.fail(
                "key_cels",
                format!("rig '{}' key cel has an empty or reversed range", entry.rig_id),
            );
            continue;
        }
        ranges.push((target.clone(), cel.start_frame, cel.end_frame));
        let path = resolve_relative(root, &cel.asset)?;
        if let Some(image) = load_png(validation, &path, &cel.asset, true) {
            let (bounds, _, contamination) = alpha_stats(&image);
            if contamination != 0 {
                validation.fail(
                    "alpha_hygiene",
                    format!(
                        "rig '{}' key cel '{}' has zero-alpha RGB contamination",
                        entry.rig_id, cel.asset
                    ),
                );
            }
            if bounds.is_none() {
                validation.fail(
                    "key_cels",
                    format!(
                        "rig '{}' key cel '{}' is fully transparent",
                        entry.rig_id, cel.asset
                    ),
                );
            }
            let expected = if target == "whole_character" {
                master.canvas
            } else {
                trim_by_name
                    .get(cel.target.as_str())
                    .map(|row| [row.trim[2], row.trim[3]])
                    .unwrap_or([0, 0])
            };
            if [image.width, image.height] != expected {
                validation.fail(
                    "key_cels",
                    format!(
                        "rig '{}' key cel '{}' dimensions disagree with target '{}'",
                        entry.rig_id, cel.asset, target
                    ),
                );
            }
            let asset_key = canonical_asset_path(&cel.asset)?;
            if validation.asset_paths.insert(asset_key) {
                validation.images.push(PackedImage {
                    name: format!(
                        "{}/key_cel/{}/{}/{}",
                        entry.rig_id, cel.target, cel.start_frame, cel.asset
                    ),
                    image,
                });
            }
        }
    }
    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        if pair[1].1 < pair[0].2
            && (pair[0].0 == pair[1].0
                || pair[0].0 == "whole_character"
                || pair[1].0 == "whole_character")
        {
            validation.fail(
                "key_cels",
                format!(
                    "rig '{}' has conflicting overlapping key cels for '{}'",
                    entry.rig_id, pair[0].0
                ),
            );
        }
    }
    if validation.errors.len() == before_errors {
        validation.pass("key_cels", format!("rig '{}' key cels are valid", entry.rig_id));
    }
    Ok(())
}

fn validate_framing(
    validation: &mut Validation,
    entry: &CharacterPackRig,
    master: &CharacterPackMasterSpec,
    trim: &CharacterPackTrimTable,
) {
    let before_errors = validation.errors.len();
    let neutral_names: BTreeSet<&str> = master
        .parts
        .iter()
        .filter(|part| part.neutral)
        .map(|part| part.name.as_str())
        .collect();
    let persistent_names: BTreeSet<&str> = master
        .parts
        .iter()
        .filter(|part| part.persistent)
        .map(|part| part.name.as_str())
        .collect();
    let mut min_y = u32::MAX;
    for row in &trim.parts {
        if !neutral_names.contains(row.part.as_str())
            || persistent_names.contains(row.part.as_str())
            || is_contact_shadow(&row.part)
        {
            continue;
        }
        min_y = min_y.min(row.trim[1]);
    }
    if min_y == u32::MAX {
        validation.fail(
            "framing",
            format!("rig '{}' has no neutral character art to frame", entry.rig_id),
        );
        return;
    }
    let distance_from_ground = master.ground_y_px - min_y as f64;
    if distance_from_ground <= 0.0 {
        validation.fail(
            "framing",
            format!("rig '{}' ground baseline is above the character", entry.rig_id),
        );
        return;
    }
    let screen_height = distance_from_ground * master.reference_clip_scale;
    let standing_headroom = master.reference_viewport[1] as f64 * 0.5
        + master.reference_ground_offset_px
        - screen_height;
    let apex_headroom = standing_headroom - master.reference_jump_lift_screen_px;
    let standing_min = master.reference_viewport[1] as f64 * 0.10;
    let apex_min = master.reference_viewport[1] as f64 * 0.05;
    if standing_headroom < standing_min {
        validation.fail("framing", format!("rig '{}' standing headroom {standing_headroom:.1}px is below {standing_min:.1}px", entry.rig_id));
    }
    if apex_headroom < apex_min {
        validation.fail(
            "framing",
            format!(
                "rig '{}' apex headroom {apex_headroom:.1}px is below {apex_min:.1}px",
                entry.rig_id
            ),
        );
    }
    if validation.errors.len() == before_errors {
        validation.pass(
            "framing",
            format!("rig '{}' standing/apex headroom {standing_headroom:.1}/{apex_headroom:.1}px", entry.rig_id),
        );
    }
}

fn load_png(
    validation: &mut Validation,
    path: &Path,
    label: &str,
    require_srgb: bool,
) -> Option<anim_assets::image::DecodedImage> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            validation.fail("png_format", format!("cannot read '{label}': {error}"));
            return None;
        }
    };
    let info = match png_info(&bytes) {
        Ok(info) => info,
        Err(error) => {
            validation
                .fail("png_format", format!("'{label}' is not valid RGBA8 PNG: {error}"));
            return None;
        }
    };
    if require_srgb && !info.srgb {
        validation.fail("png_format", format!("'{label}' has no sRGB chunk"));
    }
    match decode_png_rgba8(&bytes) {
        Ok(image) => {
            if image.width != info.width || image.height != info.height {
                validation.fail(
                    "png_format",
                    format!("'{label}' decoder dimensions disagree with IHDR"),
                );
                None
            } else {
                Some(image)
            }
        }
        Err(error) => {
            validation.fail("png_format", format!("cannot decode '{label}': {error}"));
            None
        }
    }
}

fn png_info(bytes: &[u8]) -> Result<PngInfo> {
    let info =
        inspect_png_rgba8(bytes).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok(PngInfo { width: info.width, height: info.height, srgb: info.srgb })
}

fn alpha_stats(image: &anim_assets::image::DecodedImage) -> (Option<[u32; 4]>, u64, u64) {
    let stats = shared_alpha_stats(image);
    (stats.bounds, stats.nonzero_alpha, stats.zero_alpha_rgb)
}

fn source_crop_matches(
    source: &anim_assets::image::DecodedImage,
    asset: &anim_assets::image::DecodedImage,
    trim: [u32; 4],
) -> bool {
    if asset.width != trim[2] || asset.height != trim[3] {
        return false;
    }
    if trim[0].saturating_add(trim[2]) > source.width
        || trim[1].saturating_add(trim[3]) > source.height
    {
        return false;
    }
    let source_len = source.width as usize * source.height as usize * 4;
    let asset_len = asset.width as usize * asset.height as usize * 4;
    if source.rgba.len() != source_len || asset.rgba.len() != asset_len {
        return false;
    }
    let row_bytes = trim[2] as usize * 4;
    for y in 0..trim[3] as usize {
        let source_start =
            ((trim[1] as usize + y) * source.width as usize + trim[0] as usize) * 4;
        let asset_start = y * row_bytes;
        if source.rgba[source_start..source_start + row_bytes]
            != asset.rgba[asset_start..asset_start + row_bytes]
        {
            return false;
        }
    }
    true
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
}

fn resolve_relative(root: &Path, relative: &str) -> Result<PathBuf> {
    ensure!(!relative.trim().is_empty(), "empty relative path");
    let path = Path::new(relative);
    ensure!(!path.is_absolute(), "absolute path is not allowed: {relative}");
    ensure!(
        path.components().all(|component| !matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )),
        "parent/root path component is not allowed: {relative}"
    );
    let canonical =
        root.join(path).canonicalize().with_context(|| format!("resolve {relative}"))?;
    ensure!(canonical.starts_with(root), "path escapes the pack root: {relative}");
    Ok(canonical)
}

fn valid_part_filename(name: &str) -> bool {
    let path = Path::new(name);
    let mut components = path.components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

fn is_contact_shadow(name: &str) -> bool {
    matches!(name, "contact_shadow" | "contact_shadow_near" | "contact_shadow_far")
}

fn valid_point(point: [f64; 2], canvas: [u32; 2]) -> bool {
    finite(point[0])
        && finite(point[1])
        && point[0] >= 0.0
        && point[1] >= 0.0
        && point[0] <= canvas[0] as f64
        && point[1] <= canvas[1] as f64
}

fn point_distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn finite(value: f64) -> bool {
    value.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::character_pack::CharacterPackJointLimit;
    use serde_json::{json, Value};

    const CANVAS: [u32; 2] = [128, 256];
    const UPP: f64 = 10.0 / 256.0;

    fn write_json(path: &Path, value: &Value) {
        fs::create_dir_all(path.parent().expect("json parent"))
            .expect("create json directory");
        fs::write(path, serde_json::to_vec_pretty(value).expect("serialize json"))
            .expect("write json");
    }

    fn read_json_value(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).expect("read json")).expect("parse json")
    }

    fn pixels(width: u32, height: u32) -> Vec<u8> {
        vec![0; width as usize * height as usize * 4]
    }

    fn paint_rect(
        buffer: &mut [u8],
        width: u32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        rgba: [u8; 4],
    ) {
        for py in y..y + h {
            for px in x..x + w {
                let index = ((py * width + px) * 4) as usize;
                buffer[index..index + 4].copy_from_slice(&rgba);
            }
        }
    }

    fn torso_pixels() -> Vec<u8> {
        let mut buffer = pixels(CANVAS[0], CANVAS[1]);
        paint_rect(&mut buffer, CANVAS[0], 48, 80, 32, 120, [80, 120, 160, 255]);
        buffer
    }

    fn forearm_pixels() -> Vec<u8> {
        let mut buffer = pixels(CANVAS[0], CANVAS[1]);
        for y in 144..=200 {
            for x in 48..=80 {
                let dx = x as f64 - 64.0;
                let dy = y as f64 - 160.0;
                if dx * dx + dy * dy <= 16.0 * 16.0 {
                    let index = ((y * CANVAS[0] + x) * 4) as usize;
                    buffer[index..index + 4].copy_from_slice(&[160, 80, 80, 255]);
                }
            }
        }
        paint_rect(&mut buffer, CANVAS[0], 56, 160, 16, 60, [160, 80, 80, 255]);
        buffer
    }

    fn crop_pixels(source: &[u8], width: u32, trim: [u32; 4]) -> Vec<u8> {
        let mut out = Vec::with_capacity(trim[2] as usize * trim[3] as usize * 4);
        for y in 0..trim[3] {
            let start = (((trim[1] + y) * width + trim[0]) * 4) as usize;
            out.extend_from_slice(&source[start..start + trim[2] as usize * 4]);
        }
        out
    }

    fn trim_row(
        name: &str,
        source: &str,
        asset: &str,
        trim: [u32; 4],
        pivot: [f64; 2],
        opaque: u64,
    ) -> Value {
        let center =
            [trim[0] as f64 + trim[2] as f64 / 2.0, trim[1] as f64 + trim[3] as f64 / 2.0];
        json!({
            "part": name,
            "source": source,
            "asset": asset,
            "canvas": CANVAS,
            "trim": trim,
            "pivot": pivot,
            "opaque_pixels": opaque,
            "offset_px": [center[0] - pivot[0], center[1] - pivot[1]],
            "scale_units": [trim[2] as f64 * UPP, trim[3] as f64 * UPP],
        })
    }

    fn write_pack(root: &Path) {
        fs::create_dir_all(root.join("reference")).expect("reference directory");
        fs::create_dir_all(root.join("rigs/side_combat")).expect("rig directory");
        fs::create_dir_all(root.join("masters")).expect("master directory");
        fs::create_dir_all(root.join("assets")).expect("asset directory");
        let reference = vec![20, 40, 60, 255].repeat(16 * 16);
        fs::write(
            root.join("reference/turnaround.png"),
            anim_test_support::png::png_rgba8_srgb(16, 16, &reference),
        )
        .expect("turnaround");
        fs::write(
            root.join("reference/expression.png"),
            anim_test_support::png::png_rgba8_srgb(16, 16, &reference),
        )
        .expect("expression");

        let torso = torso_pixels();
        let forearm = forearm_pixels();
        let torso_trim = [48, 80, 32, 120];
        let forearm_trim = [48, 144, 33, 76];
        let torso_opaque =
            torso.chunks_exact(4).filter(|pixel| pixel[3] != 0).count() as u64;
        let forearm_opaque =
            forearm.chunks_exact(4).filter(|pixel| pixel[3] != 0).count() as u64;
        fs::write(
            root.join("masters/upper_torso.png"),
            anim_test_support::png::png_rgba8(CANVAS[0], CANVAS[1], &torso),
        )
        .expect("torso master");
        fs::write(
            root.join("masters/forearm_near.png"),
            anim_test_support::png::png_rgba8(CANVAS[0], CANVAS[1], &forearm),
        )
        .expect("forearm master");
        fs::write(
            root.join("assets/upper_torso.png"),
            anim_test_support::png::png_rgba8_srgb(
                32,
                120,
                &crop_pixels(&torso, CANVAS[0], torso_trim),
            ),
        )
        .expect("torso asset");
        fs::write(
            root.join("assets/forearm_near.png"),
            anim_test_support::png::png_rgba8_srgb(
                33,
                76,
                &crop_pixels(&forearm, CANVAS[0], forearm_trim),
            ),
        )
        .expect("forearm asset");

        write_json(
            &root.join("pack.json"),
            &json!({
                "schema_version": PACK_SCHEMA_VERSION,
                "character_id": "test_character",
                "default_rig": "side_combat",
                "rigs": [{"rig_id": "side_combat", "path": "rigs/side_combat", "view": "side", "facing": "+x"}],
                "mirror_policy": "mirror_ok",
                "alpha_mode": "straight",
                "reference": {"turnaround": "reference/turnaround.png", "expression": "reference/expression.png"},
            }),
        );
        write_json(
            &root.join("rigs/side_combat/master_spec.json"),
            &json!({
                "schema_version": PACK_SCHEMA_VERSION,
                "rig_id": "side_combat",
                "canvas": CANVAS,
                "root_origin_px": [64, 256],
                "ground_y_px": 240,
                "rotation_sign": -1,
                "reference_viewport": [256, 256],
                "reference_clip_scale": 0.5,
                "reference_ground_offset_px": 20,
                "reference_jump_lift_screen_px": 5,
                "parts": [
                    {"name": "upper_torso", "parent": "character_root", "pivot_px": [64, 160], "length_px": 16, "z": 1, "swap_group": null, "neutral": true, "articulated": true, "persistent": false},
                    {"name": "forearm_near", "parent": "upper_torso", "pivot_px": [64, 160], "length_px": 16, "z": 2, "swap_group": null, "neutral": true, "articulated": true, "persistent": false},
                ],
                "joint_limits": {"forearm_near": {"min_deg": -135, "max_deg": 135}},
                "key_cels": [],
            }),
        );
        write_json(
            &root.join("rigs/side_combat/trim_table.json"),
            &json!({
                "schema_version": 1,
                "rig_id": "side_combat",
                "canvas": CANVAS,
                "viewport": [256, 256],
                "view_height_world": 10,
                "units_per_pixel": UPP,
                "parts": [
                    trim_row("upper_torso", "masters/upper_torso.png", "assets/upper_torso.png", torso_trim, [64.0, 160.0], torso_opaque),
                    trim_row("forearm_near", "masters/forearm_near.png", "assets/forearm_near.png", forearm_trim, [64.0, 160.0], forearm_opaque),
                ],
            }),
        );
    }

    #[test]
    fn synthetic_pack_passes_schema_alpha_joint_framing_and_atlas_checks() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(report.passed(), "errors: {:?}", report.errors);
        assert_eq!(report.image_count, 2);
        assert_eq!(report.atlas.as_ref().expect("atlas").images, 2);
        assert!(matches!(report.checks["joint_sweep"].status, CheckStatus::Pass));
        assert!(matches!(report.checks["framing"].status, CheckStatus::Pass));
        assert!(matches!(report.checks["swap_timing"].status, CheckStatus::Skip));
    }

    #[test]
    fn valid_swap_group_can_share_a_z_layer() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        write_pack(root);
        let master_path = root.join("rigs/side_combat/master_spec.json");
        let mut master = read_json_value(&master_path);
        master["parts"][1]["swap_group"] = json!("forearm");
        let mut variant = master["parts"][1].clone();
        variant["name"] = json!("forearm_swap");
        variant["neutral"] = json!(false);
        master["parts"].as_array_mut().expect("parts").push(variant);
        master["joint_limits"]["forearm_swap"] =
            master["joint_limits"]["forearm_near"].clone();
        write_json(&master_path, &master);

        let trim_path = root.join("rigs/side_combat/trim_table.json");
        let mut trim = read_json_value(&trim_path);
        let mut row = trim["parts"][1].clone();
        row["part"] = json!("forearm_swap");
        row["source"] = json!("masters/forearm_swap.png");
        row["asset"] = json!("assets/forearm_swap.png");
        trim["parts"].as_array_mut().expect("trim parts").push(row);
        write_json(&trim_path, &trim);
        fs::copy(
            root.join("masters/forearm_near.png"),
            root.join("masters/forearm_swap.png"),
        )
        .expect("copy variant master");
        fs::copy(
            root.join("assets/forearm_near.png"),
            root.join("assets/forearm_swap.png"),
        )
        .expect("copy variant asset");

        let report = validate_pack(root).expect("validate pack");
        assert!(report.passed(), "errors: {:?}", report.errors);
        assert_eq!(report.image_count, 3);
        assert!(matches!(report.checks["swap_groups"].status, CheckStatus::Pass));
    }

    #[test]
    fn swap_group_with_multiple_neutral_members_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        write_pack(root);
        let master_path = root.join("rigs/side_combat/master_spec.json");
        let mut master = read_json_value(&master_path);
        master["parts"][1]["swap_group"] = json!("forearm");
        let mut variant = master["parts"][1].clone();
        variant["name"] = json!("forearm_swap");
        master["parts"].as_array_mut().expect("parts").push(variant);
        master["joint_limits"]["forearm_swap"] =
            master["joint_limits"]["forearm_near"].clone();
        write_json(&master_path, &master);
        let trim_path = root.join("rigs/side_combat/trim_table.json");
        let mut trim = read_json_value(&trim_path);
        let mut row = trim["parts"][1].clone();
        row["part"] = json!("forearm_swap");
        row["source"] = json!("masters/forearm_swap.png");
        row["asset"] = json!("assets/forearm_swap.png");
        trim["parts"].as_array_mut().expect("trim parts").push(row);
        write_json(&trim_path, &trim);
        fs::copy(
            root.join("masters/forearm_near.png"),
            root.join("masters/forearm_swap.png"),
        )
        .expect("copy variant master");
        fs::copy(
            root.join("assets/forearm_near.png"),
            root.join("assets/forearm_swap.png"),
        )
        .expect("copy variant asset");
        let report = validate_pack(root).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("exactly one neutral")));
    }

    #[test]
    fn huge_joint_limits_fail_without_a_sweep_loop() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["joint_limits"]["forearm_near"]["max_deg"] = json!(1e300);
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("invalid sweep limits")
            || error.contains("invalid joint limits")));
    }

    #[test]
    fn joint_sweep_rejects_excessive_spatial_work() {
        let mut validation = Validation::new("test", "test", None);
        let entry = CharacterPackRig {
            rig_id: "test".into(),
            path: ".".into(),
            view: "side".into(),
            facing: "+x".into(),
        };
        let child = CharacterPackPart {
            name: "child".into(),
            parent: "parent".into(),
            pivot_px: [2048.0, 2048.0],
            length_px: 1.0,
            z: 2,
            swap_group: None,
            neutral: true,
            articulated: true,
            persistent: false,
        };
        let parent = CharacterPackPart {
            name: "parent".into(),
            parent: "character_root".into(),
            pivot_px: [2048.0, 2048.0],
            length_px: 1.0,
            z: 1,
            swap_group: None,
            neutral: true,
            articulated: true,
            persistent: false,
        };
        let master = CharacterPackMasterSpec {
            schema_version: PACK_SCHEMA_VERSION,
            rig_id: "test".into(),
            canvas: [4096, 4096],
            root_origin_px: [2048.0, 4096.0],
            ground_y_px: 4095.0,
            rotation_sign: 1,
            reference_viewport: [4096, 4096],
            reference_clip_scale: 1.0,
            reference_ground_offset_px: 0.0,
            reference_jump_lift_screen_px: 0.0,
            parts: vec![parent.clone(), child.clone()],
            joint_limits: BTreeMap::from([(
                "child".to_string(),
                CharacterPackJointLimit { min_deg: -180.0, max_deg: 180.0 },
            )]),
            key_cels: Vec::new(),
        };
        let decoded = vec![
            DecodedPart {
                name: "parent".into(),
                image: anim_assets::image::DecodedImage {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    has_alpha: true,
                    configuration: "test",
                },
                trim: [0, 0, 4096, 4096],
                pivot: [2048.0, 2048.0],
            },
            DecodedPart {
                name: "child".into(),
                image: anim_assets::image::DecodedImage {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    has_alpha: true,
                    configuration: "test",
                },
                trim: [0, 0, 4096, 4096],
                pivot: [2048.0, 2048.0],
            },
        ];
        validate_joint_sweep(&mut validation, &entry, &master, &BTreeMap::new(), &decoded);
        assert!(validation.errors.iter().any(|error| error.contains("work budget")));
    }

    #[test]
    fn alpha_bounds_use_row_major_x_and_y() {
        let image = anim_assets::image::DecodedImage {
            width: 2,
            height: 1,
            rgba: vec![0, 0, 0, 0, 1, 2, 3, 255],
            has_alpha: true,
            configuration: "test",
        };
        assert_eq!(alpha_stats(&image), (Some([1, 0, 1, 1]), 1, 0));
    }

    #[test]
    fn premultiplied_declaration_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("pack.json");
        let mut value = read_json_value(&path);
        value["alpha_mode"] = json!("premultiplied");
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("alpha_mode")));
    }

    #[test]
    fn unknown_schema_field_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("pack.json");
        let mut value = read_json_value(&path);
        value["unexpected"] = json!(true);
        write_json(&path, &value);
        let error = validate_pack(directory.path()).expect_err("unknown field must fail");
        assert!(format!("{error:#}").contains("unexpected"));
    }

    #[test]
    fn misaligned_swap_group_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["parts"][0]["swap_group"] = json!("limb");
        value["parts"][1]["swap_group"] = json!("limb");
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("swap group")));
    }

    #[test]
    fn source_crop_mismatch_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let source = forearm_pixels();
        let mut crop = crop_pixels(&source, CANVAS[0], [48, 144, 33, 76]);
        crop[0] = crop[0].wrapping_add(1);
        fs::write(
            directory.path().join("assets/forearm_near.png"),
            anim_test_support::png::png_rgba8_srgb(33, 76, &crop),
        )
        .expect("write mismatched crop");
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("source crop")));
    }

    #[test]
    fn zero_alpha_rgb_contamination_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let source = forearm_pixels();
        let mut crop = crop_pixels(&source, CANVAS[0], [48, 144, 33, 76]);
        let index = crop
            .chunks_exact(4)
            .position(|pixel| pixel[3] == 0)
            .expect("transparent pixel");
        crop[index * 4..index * 4 + 3].copy_from_slice(&[255, 255, 255]);
        fs::write(
            directory.path().join("assets/forearm_near.png"),
            anim_test_support::png::png_rgba8_srgb(33, 76, &crop),
        )
        .expect("write contaminated crop");
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("zero-alpha")));
    }

    #[test]
    fn pivot_outside_canvas_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["parts"][1]["pivot_px"] = json!([999, 999]);
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("pivot")));
    }

    #[test]
    fn framing_gate_rejects_insufficient_apex_clearance() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["reference_jump_lift_screen_px"] = json!(100);
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("apex headroom")));
    }

    #[test]
    fn real_atlas_capacity_failure_is_reported() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let oversized = vec![0; 4097 * 4];
        fs::write(
            directory.path().join("assets/forearm_near.png"),
            anim_test_support::png::png_rgba8_srgb(4097, 1, &oversized),
        )
        .expect("write oversized asset");
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("atlas packer")));
    }

    #[test]
    fn joint_sweep_detects_an_open_pivot_disk() {
        let mut validation = Validation::new("test", "test", None);
        let entry = CharacterPackRig {
            rig_id: "test".into(),
            path: ".".into(),
            view: "side".into(),
            facing: "+x".into(),
        };
        let child = CharacterPackPart {
            name: "child".into(),
            parent: "parent".into(),
            pivot_px: [16.0, 16.0],
            length_px: 16.0,
            z: 2,
            swap_group: None,
            neutral: true,
            articulated: true,
            persistent: false,
        };
        let parent = CharacterPackPart {
            name: "parent".into(),
            parent: "character_root".into(),
            pivot_px: [16.0, 16.0],
            length_px: 16.0,
            z: 1,
            swap_group: None,
            neutral: true,
            articulated: true,
            persistent: false,
        };
        let mut parts = BTreeMap::new();
        parts.insert("child".to_string(), &child);
        parts.insert("parent".to_string(), &parent);
        let master = CharacterPackMasterSpec {
            schema_version: PACK_SCHEMA_VERSION,
            rig_id: "test".into(),
            canvas: [32, 32],
            root_origin_px: [16.0, 32.0],
            ground_y_px: 30.0,
            rotation_sign: -1,
            reference_viewport: [64, 64],
            reference_clip_scale: 1.0,
            reference_ground_offset_px: 0.0,
            reference_jump_lift_screen_px: 0.0,
            parts: vec![parent.clone(), child.clone()],
            joint_limits: BTreeMap::from([(
                "child".to_string(),
                CharacterPackJointLimit { min_deg: -90.0, max_deg: 90.0 },
            )]),
            key_cels: Vec::new(),
        };
        let decoded = vec![
            DecodedPart {
                name: "parent".into(),
                image: anim_assets::image::DecodedImage {
                    width: 32,
                    height: 32,
                    rgba: vec![0; 32 * 32 * 4],
                    has_alpha: true,
                    configuration: "test",
                },
                trim: [0, 0, 32, 32],
                pivot: [16.0, 16.0],
            },
            DecodedPart {
                name: "child".into(),
                image: anim_assets::image::DecodedImage {
                    width: 32,
                    height: 32,
                    rgba: vec![0; 32 * 32 * 4],
                    has_alpha: true,
                    configuration: "test",
                },
                trim: [0, 0, 32, 32],
                pivot: [16.0, 16.0],
            },
        ];
        validate_joint_sweep(&mut validation, &entry, &master, &parts, &decoded);
        assert!(validation.errors.iter().any(|error| error.contains("pivot-disk hole")));
    }

    #[test]
    fn source_crop_dimension_mismatch_returns_false_without_panicking() {
        let source = anim_assets::image::DecodedImage {
            width: 4,
            height: 4,
            rgba: vec![255; 4 * 4 * 4],
            has_alpha: true,
            configuration: "test",
        };
        let asset = anim_assets::image::DecodedImage {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            has_alpha: true,
            configuration: "test",
        };
        assert!(!source_crop_matches(&source, &asset, [0, 0, 4, 4]));
    }

    #[test]
    fn legacy_part_names_reject_windows_traversal() {
        assert!(valid_part_filename("foot_near"));
        for invalid in ["..\\..\\outside", "C:outside", "a/b", "..", "."] {
            assert!(!valid_part_filename(invalid), "{invalid} was accepted");
        }
    }

    #[test]
    fn missing_parent_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["parts"][1].as_object_mut().expect("part object").remove("parent");
        write_json(&path, &value);
        assert!(validate_pack(directory.path()).is_err());
    }

    #[test]
    fn missing_articulated_joint_limit_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["joint_limits"] = json!({});
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report.errors.iter().any(|error| error.contains("no joint limit")));
    }

    #[test]
    fn key_cel_alpha_contamination_is_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        let mut cel = vec![0; 32 * 120 * 4];
        cel[..4].copy_from_slice(&[10, 20, 30, 255]);
        cel[4..7].copy_from_slice(&[255, 255, 255]);
        fs::write(
            directory.path().join("assets/key_cel.png"),
            anim_test_support::png::png_rgba8_srgb(32, 120, &cel),
        )
        .expect("key cel");
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["key_cels"] = json!([{
            "target": "upper_torso",
            "asset": "assets/key_cel.png",
            "start_frame": 0,
            "end_frame": 2,
        }]);
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert!(report
            .errors
            .iter()
            .any(|error| error.contains("key cel") && error.contains("contamination")));
    }

    #[test]
    fn png_scanner_rejects_trailing_data_duplicate_srgb_and_truncation() {
        let valid = anim_test_support::png::png_rgba8_srgb(1, 1, &[1, 2, 3, 255]);
        let mut trailing = valid.clone();
        trailing.push(0);
        assert!(png_info(&trailing).is_err());
        assert!(png_info(&valid[..valid.len() - 1]).is_err());
        let mut duplicate = valid.clone();
        let srgb_chunk = duplicate[33..46].to_vec();
        duplicate.splice(46..46, srgb_chunk);
        assert!(png_info(&duplicate).is_err());
    }

    #[test]
    fn joint_sweep_respects_rotation_sign() {
        let run = |rotation_sign| {
            let mut validation = Validation::new("test", "test", None);
            let entry = CharacterPackRig {
                rig_id: "test".into(),
                path: ".".into(),
                view: "side".into(),
                facing: "+x".into(),
            };
            let child = CharacterPackPart {
                name: "child".into(),
                parent: "parent".into(),
                pivot_px: [8.0, 8.0],
                length_px: 16.0,
                z: 2,
                swap_group: None,
                neutral: true,
                articulated: true,
                persistent: false,
            };
            let parent = CharacterPackPart {
                name: "parent".into(),
                parent: "character_root".into(),
                pivot_px: [8.0, 8.0],
                length_px: 16.0,
                z: 1,
                swap_group: None,
                neutral: true,
                articulated: true,
                persistent: false,
            };
            let mut parts = BTreeMap::new();
            parts.insert("child".to_string(), &child);
            parts.insert("parent".to_string(), &parent);
            let master = CharacterPackMasterSpec {
                schema_version: PACK_SCHEMA_VERSION,
                rig_id: "test".into(),
                canvas: [16, 16],
                root_origin_px: [8.0, 16.0],
                ground_y_px: 15.0,
                rotation_sign,
                reference_viewport: [32, 32],
                reference_clip_scale: 1.0,
                reference_ground_offset_px: 0.0,
                reference_jump_lift_screen_px: 0.0,
                parts: vec![parent.clone(), child.clone()],
                joint_limits: BTreeMap::from([(
                    "child".to_string(),
                    CharacterPackJointLimit { min_deg: 80.0, max_deg: 100.0 },
                )]),
                key_cels: Vec::new(),
            };
            let mut parent_pixels = vec![0; 16 * 16 * 4];
            for y in 0..12 {
                for x in 0..16 {
                    let index = ((y * 16 + x) * 4) as usize;
                    parent_pixels[index..index + 4].copy_from_slice(&[10, 20, 30, 255]);
                }
            }
            let mut child_pixels = vec![0; 16 * 16 * 4];
            for y in 0..16 {
                for x in 8..16 {
                    let index = ((y * 16 + x) * 4) as usize;
                    child_pixels[index..index + 4].copy_from_slice(&[40, 50, 60, 255]);
                }
            }
            let decoded = vec![
                DecodedPart {
                    name: "parent".into(),
                    image: anim_assets::image::DecodedImage {
                        width: 16,
                        height: 16,
                        rgba: parent_pixels,
                        has_alpha: true,
                        configuration: "test",
                    },
                    trim: [0, 0, 16, 16],
                    pivot: [8.0, 8.0],
                },
                DecodedPart {
                    name: "child".into(),
                    image: anim_assets::image::DecodedImage {
                        width: 16,
                        height: 16,
                        rgba: child_pixels,
                        has_alpha: true,
                        configuration: "test",
                    },
                    trim: [0, 0, 16, 16],
                    pivot: [8.0, 8.0],
                },
            ];
            validate_joint_sweep(&mut validation, &entry, &master, &parts, &decoded);
            validation.errors
        };
        assert!(run(1).is_empty(), "positive rotation should cover the tested arc");
        assert!(run(-1).iter().any(|error| error.contains("pivot-disk hole")));
    }

    #[test]
    fn framing_uses_neutral_parts_and_excludes_only_explicit_contact_shadows() {
        let mut validation = Validation::new("test", "test", None);
        let entry = CharacterPackRig {
            rig_id: "test".into(),
            path: ".".into(),
            view: "side".into(),
            facing: "+x".into(),
        };
        let part = |name: &str, neutral| CharacterPackPart {
            name: name.into(),
            parent: "character_root".into(),
            pivot_px: [0.0, 0.0],
            length_px: 0.0,
            z: 1,
            swap_group: None,
            neutral,
            articulated: false,
            persistent: false,
        };
        let master = CharacterPackMasterSpec {
            schema_version: PACK_SCHEMA_VERSION,
            rig_id: "test".into(),
            canvas: CANVAS,
            root_origin_px: [64.0, 256.0],
            ground_y_px: 240.0,
            rotation_sign: -1,
            reference_viewport: [256, 256],
            reference_clip_scale: 0.5,
            reference_ground_offset_px: 20.0,
            reference_jump_lift_screen_px: 5.0,
            parts: vec![
                part("shadow_cloak", true),
                part("contact_shadow", true),
                part("tall_swap", false),
            ],
            joint_limits: BTreeMap::new(),
            key_cels: Vec::new(),
        };
        let row = |name: &str, trim| CharacterPackTrimRow {
            part: name.into(),
            source: "unused.png".into(),
            asset: "unused.png".into(),
            canvas: CANVAS,
            trim,
            pivot: [0.0, 0.0],
            opaque_pixels: 0,
            offset_px: [0.0, 0.0],
            scale_units: [0.0, 0.0],
        };
        let trim = CharacterPackTrimTable {
            schema_version: TRIM_SCHEMA_VERSION,
            rig_id: "test".into(),
            canvas: CANVAS,
            viewport: [256, 256],
            view_height_world: 10.0,
            units_per_pixel: UPP,
            parts: vec![
                row("shadow_cloak", [0, 80, 32, 100]),
                row("contact_shadow", [0, 0, 32, 20]),
                row("tall_swap", [0, 0, 32, 240]),
            ],
        };
        validate_framing(&mut validation, &entry, &master, &trim);
        assert!(validation.errors.is_empty(), "errors: {:?}", validation.errors);
        assert!(matches!(validation.checks["framing"].status, CheckStatus::Pass));
    }

    #[test]
    fn rig_report_counts_only_images_actually_decoded() {
        let directory = tempfile::tempdir().expect("tempdir");
        write_pack(directory.path());
        fs::write(directory.path().join("assets/bad_key.png"), b"not a png")
            .expect("bad key cel");
        let path = directory.path().join("rigs/side_combat/master_spec.json");
        let mut value = read_json_value(&path);
        value["key_cels"] = json!([{
            "target": "upper_torso",
            "asset": "assets/bad_key.png",
            "start_frame": 0,
            "end_frame": 2,
        }]);
        write_json(&path, &value);
        let report = validate_pack(directory.path()).expect("validate pack");
        assert!(!report.passed());
        assert_eq!(report.rigs[0].images, 2);
        assert_eq!(report.image_count, 2);
    }

    #[test]
    fn relative_paths_cannot_escape_the_pack() {
        let directory = tempfile::tempdir().expect("tempdir");
        assert!(resolve_relative(directory.path(), "../outside.png").is_err());
        assert!(resolve_relative(directory.path(), "C:/outside.png").is_err());
    }
}
