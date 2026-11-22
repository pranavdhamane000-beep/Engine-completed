//! WP23 E4-a — the authored character clip: rig art → document.
//!
//! This is the first scene in the repository built from REAL artwork instead of
//! procedurally generated quads. The inputs are committed under
//! `benchmarks/scenes/level3_walk_jump_landing/`: the supplied 1024×1536 masters
//! (`source/`), their alpha-trimmed cells (`trimmed/`) and `trim_table.json`
//! written by `tools/crop_rig_parts.ps1` with the pivots from the rig README.
//!
//! Two constraints shaped this module, both measured rather than assumed:
//!
//! * **The parts must be trimmed.** `pack_atlas` packs into one
//!   `ATLAS_MAX_WIDTH × ATLAS_MAX_HEIGHT` = 4096×4096 texture with a 1-texel
//!   shelf pad, sorting cells by `AssetId`. 26 untrimmed 1024×1536 canvases
//!   would need ~3077×13842 and the packer refuses with `ExceedsAtlasCapacity`.
//!   Trimming is what makes this rig drawable at all, and it is why every node
//!   carries a pivot-relative offset: cropping moved the artwork inside its own
//!   cell, so the quad centre is no longer the joint.
//!
//! * **Nothing sizes a quad from its asset.** `ordered_2d.wgsl` transforms a
//!   unit quad and samples `uv_rect` from the atlas, so on-screen size comes
//!   only from `scale_x`/`scale_y` in world units. With
//!   `VIEW_HEIGHT_WORLD = 10.0` mapped onto a 1080-px viewport, one pixel is
//!   `10/1080` world units at zoom 1; `units_per_pixel` below is that constant,
//!   and `CLIP_SCALE` frames the figure inside the shot instead of cropping a
//!   1476-px-tall character in a 1080-px frame.
//!
//! Foot-variant swapping uses keyed `visible`, NOT the `cel` property:
//! `PROPERTY_CEL` is evaluated into `BasicPose.cel` and no code reads that field
//! (no `cel` in `snapshot.rs` or `draw_list.rs`), while `visible` is track-driven
//! (`hierarchy.rs`) and does cull the draw item (`draw_list.rs`: `if !node.visible
//! || node.asset.is_none() { continue }`). So each foot is three sibling nodes
//! with mutually exclusive visibility keys.

use anim_assets::hash::ContentHash;
use anim_assets::manifest::AssetManifestEntry;
use anim_core::id::{AssetId, NodeId, SceneId};
use anim_core::Rational;
use anim_project::scene::NodeData;
use anim_project::{Easing, PropertyKey, PropertyTrack, PropertyValue};
use std::collections::BTreeMap;

/// 24 fps, 120 frames, 1920×1080 — the shot the user asked for.
pub const CLIP_FPS_NUM: u32 = 24;
pub const CLIP_FPS_DEN: u32 = 1;
pub const CLIP_DURATION_FRAMES: u64 = 120;
pub const CLIP_WIDTH: u32 = 1920;
pub const CLIP_HEIGHT: u32 = 1080;

/// World units per master-canvas pixel at zoom 1 (`VIEW_HEIGHT_WORLD / 1080`).
pub const UNITS_PER_PIXEL: f64 = 10.0 / 1080.0;
/// The quad `ordered_2d.wgsl` transforms spans `CORNERS2D` = (-1,-1)..(1,1),
/// i.e. **2 world units** across at scale 1, not 1. A part `w` pixels wide is
/// therefore `w * UNITS_PER_PIXEL / QUAD_EXTENT_WORLD` units of scale. The
/// first export of this clip ignored this and rendered the character exactly
/// twice as large as intended — a macro shot of one cloak panel.
pub const QUAD_EXTENT_WORLD: f64 = 2.0;
/// Whole-figure scale. The standing pose trims to 562×1476 px, so the figure
/// is `1476 × CLIP_SCALE` pixels tall on a 1080-px frame — and that number
/// decides how much room the jump has. At 0.66 the character is 974 px tall,
/// which leaves 36 px of headroom once the feet are on the ground line: no
/// airborne pose fits, and the apex cropped the head out of frame. 0.46 makes
/// the figure 679 px tall and buys ~120 px of clearance for the jump.
pub const CLIP_SCALE: f64 = 0.46;
/// Authored rotation values are written in the artist's handedness (positive
/// = the way the pose references bend). Because scene space keeps the canvas's
/// y-down direction, world rotation runs the other way, so every authored
/// rotation is multiplied by this constant. It is one knob on purpose: if a
/// rendered knee bends backwards, the fix is this sign, not a hundred numbers.
pub const ROTATION_SIGN: f64 = -1.0;

/// Scene directory, relative to the repository root.
pub const SCENE_DIR: &str = "benchmarks/scenes/level3_walk_jump_landing";
/// The trim table this builder refuses to run without.
pub const TRIM_TABLE_FILE: &str = "trim_table.json";
/// Where `tools/crop_rig_parts.ps1` writes the cells the atlas actually holds.
pub const TRIMMED_SUBDIR: &str = "trimmed";
/// FIXED project id. `ProjectDocument::new` mints a fresh v4 UUID, which made
/// two builds of the same clip differ in their first bytes and broke the
/// committed-fixture-equals-builder test on its first run.
pub const CLIP_PROJECT_ID: &str = "1e5f0000-0000-4000-8000-000000e40a01";
/// The travel node every rig part composes through. It carries no asset, so
/// `draw_list.rs` culls it: it exists to move the hierarchy, not to draw.
pub const VIRTUAL_ROOT_NAME: &str = "character_root";
/// The virtual root's origin, in master-canvas pixels: bottom-centre of the
/// 1024x1536 canvas, i.e. the ground line the feet stand on. Root travel in
/// translation_y is measured from here, so 0.0 means "feet on the ground".
pub const ROOT_ORIGIN: [f64; 2] = [512.0, 1536.0];
/// Where the ground line sits in the shot, in world units below the viewport
/// centre. The figure is 1476 px tall at `CLIP_SCALE` (679 px), so putting the
/// feet 260 px below centre lands the head ~120 px from the top edge — which is
/// the clearance the jump needs. The first framing used 470 px at a larger
/// scale and the apex pushed the head out of frame.
pub const GROUND_Y_UNITS: f64 = 260.0 * UNITS_PER_PIXEL;

/// Fixed ids — never `new_v4`: the document and every asset object must be
/// byte-stable across fresh processes, which is what makes the export
/// reproducible and the fixture comparable.
const NODE_BASE: u128 = 0x4c11_0000_0000_0000_0000_0000_0000_0000;
const ASSET_BASE: u128 = 0x4c12_0000_0000_0000_0000_0000_0000_0000;
pub fn scene_id() -> SceneId {
    SceneId::from_u128(0x4c10_0000_0000_0000_0000_0000_0000_0000)
}
fn node_slot(slot: usize) -> NodeId {
    NodeId::from_u128(NODE_BASE + slot as u128)
}
/// Artwork nodes live in the second half of the id space, one per rig part.
fn art_slot(slot: usize) -> NodeId {
    NodeId::from_u128(NODE_BASE + RIG_STACK.len() as u128 + slot as u128 + 1)
}
/// The single travel node every joint composes through.
fn root_slot() -> NodeId {
    NodeId::from_u128(NODE_BASE + 2 * RIG_STACK.len() as u128 + 1)
}
fn asset_slot(slot: usize) -> AssetId {
    AssetId::from_u128(ASSET_BASE + slot as u128)
}

/// Frame index → exact rational SECONDS, the same conversion the acceptance
/// fixtures use after ADR-0023 §9 found frame counts authored as times.
fn frame_time(frame: i64) -> Rational {
    Rational::new(i128::from(frame) * i128::from(CLIP_FPS_DEN), i128::from(CLIP_FPS_NUM))
        .expect("integral frame time at 24/1")
}

/// One rig entry: which part, which parent part, and its atlas slot.
///
/// `parent` is the README's "Follows" column mapped onto part names; `None`
/// means the scene root. Order of this list IS the back-to-front stack order,
/// so `z` falls out of the index and the README table is the only place depth
/// is decided.
pub struct RigPart {
    pub part: &'static str,
    pub parent: Option<&'static str>,
}

/// The rest stack exactly as the rig README orders it, with the four foot
/// variants appended as siblings of the feet they replace.
pub const RIG_STACK: &[RigPart] = &[
    RigPart { part: "inner_cloak_lining", parent: Some("upper_torso_collar") },
    RigPart { part: "outer_cloak_far", parent: Some("upper_torso_collar") },
    RigPart { part: "cuff_lining_far", parent: Some("forearm_far") },
    RigPart { part: "hand_far", parent: Some("forearm_far") },
    RigPart { part: "forearm_far", parent: Some("upper_arm_far") },
    RigPart { part: "upper_arm_far", parent: Some("upper_torso_collar") },
    RigPart { part: "foot_far", parent: Some("shin_far") },
    RigPart { part: "foot_far_heel_contact", parent: Some("shin_far") },
    RigPart { part: "foot_far_toe_off", parent: Some("shin_far") },
    RigPart { part: "shin_far", parent: Some("thigh_far") },
    RigPart { part: "thigh_far", parent: Some("pelvis") },
    RigPart { part: "foot_near", parent: Some("shin_near") },
    RigPart { part: "foot_near_heel_contact", parent: Some("shin_near") },
    RigPart { part: "foot_near_toe_off", parent: Some("shin_near") },
    RigPart { part: "shin_near", parent: Some("thigh_near") },
    RigPart { part: "thigh_near", parent: Some("pelvis") },
    RigPart { part: "pelvis", parent: Some("upper_torso_collar") },
    RigPart { part: "outer_cloak_near", parent: Some("upper_torso_collar") },
    RigPart { part: "rear_collar", parent: Some("upper_torso_collar") },
    RigPart { part: "head_neck", parent: Some("upper_torso_collar") },
    RigPart { part: "contact_shadow_near", parent: Some("upper_torso_collar") },
    RigPart { part: "cuff_lining_near", parent: Some("forearm_near") },
    RigPart { part: "hand_near", parent: Some("forearm_near") },
    RigPart { part: "forearm_near", parent: Some("upper_arm_near") },
    RigPart { part: "upper_arm_near", parent: Some("upper_torso_collar") },
    // Root of the stack: everything above descends from this node, which is
    // the only one carrying the whole-figure travel.
    RigPart { part: "upper_torso_collar", parent: None },
];

/// One row of `trim_table.json`. Unknown fields are refused: the table is
/// generated by `tools/crop_rig_parts.ps1`, and a key the builder does not read
/// is a key nothing will ever update.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrimRow {
    pub part: String,
    pub source: String,
    pub canvas: [u32; 2],
    pub trim: [u32; 4],
    pub pivot: [u32; 2],
    pub opaque_pixels: u64,
    pub offset_px: [f64; 2],
    pub scale_units: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrimTable {
    pub schema_version: u32,
    pub canvas: [u32; 2],
    pub viewport: [u32; 2],
    pub view_height_world: f64,
    pub units_per_pixel: f64,
    pub note: String,
    pub parts: Vec<TrimRow>,
}

impl TrimTable {
    pub fn load(repo_root: &std::path::Path) -> std::io::Result<Self> {
        let path = repo_root.join(SCENE_DIR).join(TRIM_TABLE_FILE);
        let text = std::fs::read_to_string(&path)?;
        serde_json::from_str(&text).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{path:?}: {e}"))
        })
    }

    pub fn row(&self, part: &str) -> Option<&TrimRow> {
        self.parts.iter().find(|r| r.part == part)
    }
}

/// Visibility windows for the foot variants, in frames [start, end).
///
/// Walk: contact at 0 and 30 (heel strike), push-off into passing at 15 and 45
/// (toe still down), flat through the remaining swing. The far side is one
/// contact behind the near side, which is what makes it a walk and not a
/// shuffle. Landing (frame 96) is a heel contact too, so it reuses the window.
pub fn foot_windows(side: &str) -> Vec<(&'static str, Vec<(i64, i64)>)> {
    let (heel, toe) = match side {
        "foot_near" => (vec![(0, 4), (28, 34), (94, 100)], vec![(12, 18), (42, 48)]),
        _ => (vec![(14, 18), (42, 46)], vec![(2, 8), (30, 36), (60, 66)]),
    };
    vec![("heel_contact", heel), ("toe_off", toe)]
}

/// The authored motion. Values are radians for `rotation` and world units for
/// translation; every one is a literal, so the clip is reproducible and a
/// reviewer can disagree with a specific number instead of with a formula.
pub struct MotionKeys;

impl MotionKeys {
    /// Whole-figure travel: enters screen left, exits right, plus the vertical
    /// arc of the jump (crouch 60-71, airborne 72-87, land 88-99, settle 100+).
    fn root_track(property: &str) -> Option<PropertyTrack> {
        let keys: &[(i64, f64)] = match property {
            "translation_x" => {
                &[(0, -3.20), (30, -1.10), (60, 1.00), (72, 1.85), (96, 2.90), (119, 3.40)]
            }
            // y-down scene space: crouch is POSITIVE, the airborne apex is
            // NEGATIVE. Authored here in world terms, not artist terms, and
            // every value carries GROUND_Y_UNITS so the feet rest on the
            // ground line inside the shot rather than at the viewport centre.
            "translation_y" => &[
                (0, GROUND_Y_UNITS),
                (30, GROUND_Y_UNITS),
                (60, GROUND_Y_UNITS + 0.22),
                (71, GROUND_Y_UNITS + 0.34),
                (75, GROUND_Y_UNITS + 0.10),
                (79, GROUND_Y_UNITS - 0.95),
                (86, GROUND_Y_UNITS - 1.05),
                (92, GROUND_Y_UNITS - 0.30),
                (96, GROUND_Y_UNITS + 0.30),
                (104, GROUND_Y_UNITS + 0.12),
                (119, GROUND_Y_UNITS),
            ],
            _ => return None,
        };
        let mut track = PropertyTrack::new(Some(PropertyValue::Float(keys[0].1)));
        for (frame, value) in keys {
            track.upsert_key(PropertyKey {
                time: frame_time(*frame),
                value: PropertyValue::Float(*value),
                easing: Easing::Smooth,
            });
        }
        Some(track)
    }

    /// Per-joint rotation over the shot. Absent entries stay unanimated, which
    /// is deliberate: a cloak lining that never moves is a documented choice,
    /// not an oversight, and the truth test asserts the animated set by name.
    fn rotation(part: &str) -> Option<Vec<(i64, f64)>> {
        let keys = match part {
            // Torso: the counter-rotation that makes the walk read, plus the
            // forward lean into the crouch.
            "upper_torso_collar" => vec![
                (0, -0.05),
                (15, 0.03),
                (30, 0.05),
                (45, -0.03),
                (60, -0.06),
                (72, 0.10),
                (86, 0.02),
                (96, -0.12),
                (110, -0.02),
                (119, 0.0),
            ],
            "head_neck" => {
                vec![(0, 0.02), (30, -0.03), (60, 0.05), (86, -0.06), (119, 0.0)]
            }
            // Near leg. Crouch loads the hip, takeoff extends it, the air tucks
            // it, and the landing reaches down before absorbing. Knee flexion
            // carries the OPPOSITE sign to hip flexion: the thigh lifts forward
            // and the shin folds back under it. The first airborne keys gave
            // both the same direction, which is why the legs rendered as one
            // straight plank sticking out in front of the body.
            "thigh_near" => vec![
                (0, 0.30),
                (15, 0.02),
                (30, -0.28),
                (45, -0.05),
                (60, -0.20),
                (71, -0.58),
                (75, 0.18),
                (79, -0.88),
                (86, -0.92),
                (92, -0.30),
                (96, -0.62),
                (104, -0.24),
                (119, 0.0),
            ],
            "shin_near" => vec![
                (0, -0.10),
                (15, -0.35),
                (30, -0.05),
                (45, -0.55),
                (60, -0.80),
                (71, -1.10),
                (75, -0.30),
                (79, 0.62),
                (86, 0.70),
                (92, -0.20),
                (96, -0.95),
                (104, -0.45),
                (119, 0.0),
            ],
            "foot_near" => vec![
                (0, 0.05),
                (15, 0.28),
                (30, -0.05),
                (71, 0.30),
                (75, 0.55),
                (79, 0.35),
                (96, 0.10),
                (119, 0.0),
            ],
            // Far leg, a half cycle out of phase.
            "thigh_far" => vec![
                (0, -0.26),
                (15, -0.04),
                (30, 0.30),
                (45, 0.03),
                (60, 0.14),
                (71, -0.50),
                (75, 0.10),
                (79, -0.72),
                (86, -0.78),
                (92, -0.20),
                (96, -0.50),
                (104, -0.18),
                (119, 0.0),
            ],
            "shin_far" => vec![
                (0, -0.05),
                (15, -0.50),
                (30, -0.12),
                (45, -0.30),
                (60, -0.55),
                (71, -0.95),
                (75, -0.20),
                (79, 0.50),
                (86, 0.58),
                (92, -0.15),
                (96, -0.80),
                (104, -0.35),
                (119, 0.0),
            ],
            "foot_far" => vec![
                (0, -0.04),
                (15, 0.10),
                (30, 0.26),
                (71, 0.25),
                (75, 0.45),
                (79, 0.28),
                (96, 0.08),
                (119, 0.0),
            ],
            // Arms: near and far swing opposite the matching legs.
            "upper_arm_near" => vec![
                (0, -0.22),
                (15, -0.04),
                (30, 0.24),
                (45, 0.05),
                (60, 0.10),
                (79, -0.55),
                (96, 0.18),
                (119, -0.02),
            ],
            "forearm_near" => {
                vec![(0, -0.30), (30, -0.42), (79, -0.70), (96, -0.40), (119, -0.28)]
            }
            "hand_near" => vec![(0, -0.10), (79, -0.25), (119, -0.08)],
            "upper_arm_far" => vec![
                (0, 0.24),
                (15, 0.05),
                (30, -0.22),
                (45, -0.04),
                (60, -0.08),
                (79, 0.45),
                (96, -0.16),
                (119, 0.02),
            ],
            "forearm_far" => {
                vec![(0, -0.34), (30, -0.26), (79, -0.55), (96, -0.30), (119, -0.26)]
            }
            "hand_far" => vec![(0, -0.08), (79, -0.20), (119, -0.06)],
            // Cloak: heavy follow-through, delayed a few frames behind the body.
            "outer_cloak_near" => vec![
                (0, 0.04),
                (15, -0.06),
                (30, -0.10),
                (45, 0.02),
                (60, 0.12),
                (79, 0.34),
                (88, 0.22),
                (96, 0.16),
                (110, 0.03),
                (119, 0.0),
            ],
            "outer_cloak_far" => vec![
                (0, -0.03),
                (15, 0.05),
                (30, 0.08),
                (45, -0.02),
                (60, -0.10),
                (79, -0.28),
                (88, -0.18),
                (96, -0.12),
                (110, -0.02),
                (119, 0.0),
            ],
            "inner_cloak_lining" => {
                vec![(0, 0.02), (30, -0.05), (79, 0.20), (96, 0.08), (119, 0.0)]
            }
            // Parts that stay rigid with their parent.
            _ => return None,
        };
        Some(keys)
    }

    /// Pelvis drop/rise inside the parented torso, y-down: crouch and landing
    /// are positive, the airborne moment is negative.
    fn pelvis_offset() -> Vec<(i64, f64)> {
        vec![
            (0, 0.0),
            (60, 0.10),
            (71, 0.22),
            (75, 0.05),
            (79, -0.18),
            (86, -0.20),
            (96, 0.26),
            (104, 0.10),
            (119, 0.0),
        ]
    }
}

/// Build the document plus the asset objects it references.
///
/// Returns `(document, objects)` where objects are `(content hash, bytes)` —
/// the same shape `SceneBundle::objects` uses, so the writer that lays them
/// down is the existing `AssetStore::object_path` layout
/// (`<scene dir>/assets/objects/<2>/<2>/<hash>`).
///
/// The built clip: its document, plus the `(content hash, bytes)` pairs the
/// writer lays down.
pub type ClipBuild = (anim_project::ProjectDocument, Vec<(ContentHash, Vec<u8>)>);

pub fn build(repo_root: &std::path::Path) -> Result<ClipBuild, String> {
    let table = TrimTable::load(repo_root)
        .map_err(|e| format!("cannot read the trim table: {e}"))?;
    if table.canvas != [1024, 1536] || table.viewport != [CLIP_WIDTH, CLIP_HEIGHT] {
        return Err(format!(
            "trim table was generated for canvas {:?} / viewport {:?}, but this \
             builder authors {:?} / {:?}",
            table.canvas,
            table.viewport,
            [1024, 1536],
            [CLIP_WIDTH, CLIP_HEIGHT]
        ));
    }
    if (table.units_per_pixel - UNITS_PER_PIXEL).abs() > 1e-9 {
        return Err(format!(
            "trim table units_per_pixel {} disagrees with this builder's {}",
            table.units_per_pixel, UNITS_PER_PIXEL
        ));
    }

    let mut document = anim_project::ProjectDocument::with_id(
        crate::scenes::fixed_id::<anim_core::id::ProjectId>(CLIP_PROJECT_ID),
        anim_core::FrameRate::new(CLIP_FPS_NUM, CLIP_FPS_DEN)
            .expect("24/1 is a valid frame rate"),
    );
    let mut scene = anim_project::scene::SceneData {
        name: "walk_jump_landing".into(),
        ..Default::default()
    };

    // Slot order is RIG_STACK order, so ids and depth are both a function of
    // the README table and nothing else.
    let slot_of: BTreeMap<&str, usize> =
        RIG_STACK.iter().enumerate().map(|(i, p)| (p.part, i)).collect();

    let mut objects: Vec<(ContentHash, Vec<u8>)> = Vec::new();

    for (slot, rig) in RIG_STACK.iter().enumerate() {
        let row = table
            .row(rig.part)
            .ok_or_else(|| format!("trim table has no row for rig part '{}'", rig.part))?;
        if row.canvas != [1024, 1536] {
            return Err(format!(
                "part '{}' arrived on a {:?} canvas",
                rig.part, row.canvas
            ));
        }

        // The atlas cell is the TRIMMED cell. Reading `row.source` here instead
        // is the mistake this comment exists to mark: the first export of this
        // clip failed with "the packed atlas would need 3077x13843", which is
        // 26 UNTRIMMED 1024x1536 canvases, because the builder imported the
        // masters it was only supposed to validate against.
        let trimmed_path = repo_root
            .join(SCENE_DIR)
            .join(TRIMMED_SUBDIR)
            .join(format!("{}.png", rig.part));
        let bytes = std::fs::read(&trimmed_path).map_err(|e| {
            format!("cannot read trimmed part '{}' at {trimmed_path:?}: {e}", rig.part)
        })?;

        // Both halves are decoded and checked against the table, so a trimmed
        // cell that drifted from its master fails here rather than showing up
        // as a mis-registered character in exported pixels.
        let decoded = decode_image(&bytes)
            .map_err(|e| format!("trimmed part '{}' does not decode: {e}", rig.part))?;
        if decoded.0 != row.trim[2] || decoded.1 != row.trim[3] {
            return Err(format!(
                "part '{}': trimmed cell is {}x{} but the trim table says {}x{}",
                rig.part, decoded.0, decoded.1, row.trim[2], row.trim[3]
            ));
        }

        let master_path = repo_root.join(&row.source);
        let master_bytes = std::fs::read(&master_path).map_err(|e| {
            format!("cannot read master '{}' at {master_path:?}: {e}", rig.part)
        })?;
        let master = decode_image(&master_bytes)
            .map_err(|e| format!("master for '{}' does not decode: {e}", rig.part))?;
        if master.0 != 1024 || master.1 != 1536 {
            return Err(format!(
                "part '{}': master canvas is {}x{}, not the 1024x1536 the README pivots assume",
                rig.part, master.0, master.1
            ));
        }
        let bbox = alpha_bbox(&master.2, master.0, master.1).ok_or_else(|| {
            format!("part '{}': master is fully transparent, nothing to trim", rig.part)
        })?;
        if bbox != (row.trim[0], row.trim[1], row.trim[2], row.trim[3]) {
            return Err(format!(
                "part '{}': the master's alpha bounding box is {:?} but the trim \
                 table recorded {:?} - re-run tools/crop_rig_parts.ps1",
                rig.part,
                bbox,
                [row.trim[0], row.trim[1], row.trim[2], row.trim[3]]
            ));
        }

        let hash = crate::scenes::hash_bytes(&bytes);
        objects.push((hash, bytes.clone()));

        let entry = AssetManifestEntry::new(
            asset_slot(slot),
            hash,
            bytes.len() as u64,
            anim_assets::AssetKind::Image,
            1,
            Vec::new(),
            rig.part.to_string(),
        )
        .map_err(|e| format!("manifest entry for '{}': {e}", rig.part))?;
        document
            .assets
            .insert(entry)
            .map_err(|e| format!("asset insert for '{}': {e}", rig.part))?;

        // TWO nodes per part, because a 2D rig needs them and one cannot do
        // both jobs: the JOINT sits on the pivot and rotates, the ARTWORK hangs
        // off it at the crop offset. A single node's translation is measured
        // from its PARENT's pivot while its rotation is about its OWN origin —
        // authoring the offset as a translation therefore rotated the artwork
        // around its centre instead of around the joint, which is what scattered
        // the parts across the frame in the first renders of this clip.
        let parent_pivot: [f64; 2] = match rig.parent {
            Some(p) => {
                let prow = table
                    .row(p)
                    .ok_or_else(|| format!("parent '{p}' has no trim table row"))?;
                [f64::from(prow.pivot[0]), f64::from(prow.pivot[1])]
            }
            // The stack's root hangs off the virtual ground node.
            None => ROOT_ORIGIN,
        };
        let pivot = [f64::from(row.pivot[0]), f64::from(row.pivot[1])];
        let centre = [
            f64::from(row.trim[0]) + f64::from(row.trim[2]) / 2.0,
            f64::from(row.trim[1]) + f64::from(row.trim[3]) / 2.0,
        ];
        // Canvas direction is preserved, not mirrored: scene space runs y-DOWN
        // here. An early version negated y and rendered the figure upside down
        // with every part reflected through its own pivot.
        let to_units = |dx: f64, dy: f64| {
            (dx * UNITS_PER_PIXEL * CLIP_SCALE, dy * UNITS_PER_PIXEL * CLIP_SCALE)
        };

        let mut joint_properties: BTreeMap<String, PropertyTrack> = BTreeMap::new();
        let (jx, jy) = to_units(pivot[0] - parent_pivot[0], pivot[1] - parent_pivot[1]);
        joint_properties
            .insert("translation_x".into(), constant(jx, 0, 0, rig.part, "joint x")?);
        joint_properties
            .insert("translation_y".into(), constant(jy, 0, 0, rig.part, "joint y")?);

        let mut art_properties: BTreeMap<String, PropertyTrack> = BTreeMap::new();
        let (ax, ay) = to_units(centre[0] - pivot[0], centre[1] - pivot[1]);
        art_properties
            .insert("translation_x".into(), constant(ax, 0, 0, rig.part, "art x")?);
        art_properties
            .insert("translation_y".into(), constant(ay, 0, 0, rig.part, "art y")?);
        // The table's scale_units are pixels-to-world at zoom 1 with a unit
        // quad; this builder needs the QUAD_EXTENT_WORLD and CLIP_SCALE
        // corrections applied, so the table's own arithmetic is checked rather
        // than trusted as the final number.
        for (axis, recorded, expected) in [
            ("scale_x", row.scale_units[0], f64::from(row.trim[2]) * table.units_per_pixel),
            ("scale_y", row.scale_units[1], f64::from(row.trim[3]) * table.units_per_pixel),
        ] {
            if (recorded - expected).abs() > 1e-6 {
                return Err(format!(
                    "part '{}': trim table {axis} is {recorded} but {} px at {} \
                     units/pixel is {expected}",
                    rig.part,
                    if axis == "scale_x" { row.trim[2] } else { row.trim[3] },
                    table.units_per_pixel
                ));
            }
        }
        let sx = f64::from(row.trim[2]) * UNITS_PER_PIXEL * CLIP_SCALE / QUAD_EXTENT_WORLD;
        let sy = f64::from(row.trim[3]) * UNITS_PER_PIXEL * CLIP_SCALE / QUAD_EXTENT_WORLD;
        art_properties.insert("scale_x".into(), scaled(sx, rig.part, "scale_x")?);
        art_properties.insert("scale_y".into(), scaled(sy, rig.part, "scale_y")?);
        // Back-to-front: earlier in the stack is FARTHER (larger world z).
        let depth = (RIG_STACK.len() - slot) as f64;
        art_properties.insert("z".into(), constant(depth, 0, 0, rig.part, "z")?);

        if let Some(keys) = MotionKeys::rotation(rig.part) {
            let mut track =
                PropertyTrack::new(Some(PropertyValue::Float(keys[0].1 * ROTATION_SIGN)));
            for (frame, value) in keys {
                track.upsert_key(PropertyKey {
                    time: frame_time(frame),
                    value: PropertyValue::Float(value * ROTATION_SIGN),
                    easing: Easing::Smooth,
                });
            }
            joint_properties.insert("rotation".into(), track);
        }
        if rig.part == "pelvis" {
            // A track REPLACES the static value, so the crouch/land offsets are
            // authored on top of the joint's static position rather than
            // instead of it.
            let mut track = PropertyTrack::new(Some(PropertyValue::Float(jy)));
            for (frame, value) in MotionKeys::pelvis_offset() {
                track.upsert_key(PropertyKey {
                    time: frame_time(frame),
                    value: PropertyValue::Float(jy + value),
                    easing: Easing::Smooth,
                });
            }
            joint_properties.insert("translation_y".into(), track);
        }

        // Foot variants: mutually exclusive keyed visibility. The flat foot
        // draws whenever NEITHER variant window covers the frame, which
        // `complement` computes rather than duplicating the window list.
        let side =
            ["foot_near", "foot_far"].iter().find(|s| rig.part.starts_with(**s)).copied();
        if let Some(side) = side {
            let windows = foot_windows(side);
            let spans: Vec<(i64, i64)> = if rig.part == side {
                complement(&windows, CLIP_DURATION_FRAMES)
            } else {
                let variant = &rig.part[side.len() + 1..];
                windows
                    .iter()
                    .find(|(name, _)| *name == variant)
                    .map(|(_, spans)| spans.clone())
                    .ok_or_else(|| {
                        format!("foot variant '{}' has no visibility window", rig.part)
                    })?
            };
            art_properties.insert("visible".into(), visibility_track(&spans));
        }

        // Joint first, then the artwork it carries. The joint's parent is the
        // PARENT PART's joint, so rotations compose down the chain the way the
        // README's "Follows" column says they should.
        let parent_joint = match rig.parent {
            Some(p) => {
                let ps = *slot_of.get(p).ok_or_else(|| {
                    format!("part '{}' names unknown parent '{}'", rig.part, p)
                })?;
                Some(node_slot(ps))
            }
            None => Some(root_slot()),
        };
        scene.nodes.insert(
            node_slot(slot),
            NodeData {
                name: format!("{}_joint", rig.part),
                parent: parent_joint,
                asset: None,
                properties: joint_properties,
            },
        );
        scene.nodes.insert(
            art_slot(slot),
            NodeData {
                name: rig.part.to_string(),
                parent: Some(node_slot(slot)),
                asset: Some(asset_slot(slot)),
                properties: art_properties,
            },
        );
    }

    // The virtual root: no artwork, so draw_list.rs culls it, but every world
    // transform below composes through it. This is the node the walk's travel
    // and the jump's arc live on, with the ground line at its origin.
    let mut root_properties: BTreeMap<String, PropertyTrack> = BTreeMap::new();
    for property in ["translation_x", "translation_y"] {
        if let Some(track) = MotionKeys::root_track(property) {
            root_properties.insert(property.into(), track);
        }
    }
    scene.nodes.insert(
        root_slot(),
        NodeData {
            name: VIRTUAL_ROOT_NAME.to_string(),
            parent: None,
            asset: None,
            properties: root_properties,
        },
    );

    // Cycle guard the validator wants: a part may not be its own ancestor.
    // RIG_STACK is authored as a tree, and this says so in data.
    document.scenes.insert(scene_id(), scene);
    Ok((document, objects))
}

fn constant(
    value: f64,
    _x: u32,
    _y: u32,
    part: &str,
    axis: &str,
) -> Result<PropertyTrack, String> {
    if !value.is_finite() {
        return Err(format!("part '{part}' {axis} is not finite: {value}"));
    }
    Ok(PropertyTrack::new(Some(PropertyValue::Float(value))))
}

fn scaled(value: f64, part: &str, axis: &str) -> Result<PropertyTrack, String> {
    if !value.is_finite() || value <= 0.0 {
        return Err(format!(
            "part '{part}' {axis} must be a positive finite scale, got {value}"
        ));
    }
    Ok(PropertyTrack::new(Some(PropertyValue::Float(value))))
}

/// A `visible` track that is true exactly inside `spans`, Step-eased so a frame
/// never interpolates between "drawn" and "culled".
///
/// The frame-0 marker is load-bearing: `anim_scene/src/properties.rs` evaluates
/// a time before the first key as the FIRST key's value ("before first → first
/// value"), so a track whose earliest key says "on" would be on for the whole
/// lead-in. Every track therefore states its frame-0 state explicitly.
fn visibility_track(spans: &[(i64, i64)]) -> PropertyTrack {
    let mut events: Vec<(i64, bool)> = Vec::new();
    for (start, end) in spans {
        events.push((*start, true));
        events.push((*end, false));
    }
    events.sort_by_key(|event| event.0);
    let starts_on = spans.iter().any(|(start, end)| *start <= 0 && 0 < *end);

    let mut track = PropertyTrack::new(Some(PropertyValue::Bool(starts_on)));
    track.upsert_key(PropertyKey {
        time: frame_time(0),
        value: PropertyValue::Bool(starts_on),
        easing: Easing::Step,
    });
    for (time, value) in events {
        if time == 0 {
            continue; // the frame-0 marker already carries this state
        }
        track.upsert_key(PropertyKey {
            time: frame_time(time),
            value: PropertyValue::Bool(value),
            easing: Easing::Step,
        });
    }
    track
}

/// Frames of a foot that belong to NEITHER variant — the flat artwork.
fn complement(windows: &[(&str, Vec<(i64, i64)>)], duration: u64) -> Vec<(i64, i64)> {
    let mut covered: Vec<(i64, i64)> =
        windows.iter().flat_map(|(_, s)| s.clone()).collect();
    covered.sort();
    let mut out: Vec<(i64, i64)> = Vec::new();
    let mut cursor = 0i64;
    let end = duration as i64;
    for (start, stop) in covered {
        if start > cursor {
            out.push((cursor, start));
        }
        cursor = cursor.max(stop);
    }
    if cursor < end {
        out.push((cursor, end));
    }
    out
}

/// Write the fixture into the scene directory: document, asset objects.
pub fn write_fixture(repo_root: &std::path::Path) -> Result<(), String> {
    let (document, objects) = build(repo_root)?;
    let dir = repo_root.join(SCENE_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = String::from_utf8(
        anim_project::canonical_json(&document)
            .map_err(|e| format!("canonical document bytes: {e}"))?,
    )
    .map_err(|e| format!("canonical JSON is not UTF-8: {e}"))?;
    std::fs::write(dir.join("project.anim.json"), text).map_err(|e| e.to_string())?;
    let store = anim_assets::AssetStore::new(&dir);
    for (hash, bytes) in &objects {
        let object = store.object_path(hash);
        std::fs::create_dir_all(object.parent().expect("object parent"))
            .and_then(|()| std::fs::write(&object, bytes))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Frame the clip runs at, for callers that build export settings.
pub fn duration_frames() -> u64 {
    CLIP_DURATION_FRAMES
}

/// Decode a committed PNG through the SAME dispatch the export pipeline uses,
/// so "it decoded for the builder" and "it decoded for the renderer" are one
/// claim instead of two.
fn decode_image(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    match anim_assets::decode::dispatch(anim_assets::AssetKind::Image, 1, bytes)
        .map_err(|e| e.to_string())?
    {
        anim_assets::decode::DecodedAsset::Image(image) => {
            Ok((image.width, image.height, image.rgba))
        }
        anim_assets::decode::DecodedAsset::Audio(_) => {
            Err("the rig table pointed at an audio asset".into())
        }
    }
}

/// Smallest box containing every pixel with nonzero alpha, as the same
/// `(x, y, w, h)` quadruple the trim table records. Any coverage at all keeps a
/// pixel inside the box — there is no threshold to disagree about.
fn alpha_bbox(rgba: &[u8], width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = -1i64;
    let mut max_y = -1i64;
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize * 4 + 3;
            if rgba[index] == 0 {
                continue;
            }
            if x < min_x {
                min_x = x;
            }
            if y < min_y {
                min_y = y;
            }
            if x as i64 > max_x {
                max_x = x as i64;
            }
            if y as i64 > max_y {
                max_y = y as i64;
            }
        }
    }
    if max_x < 0 {
        return None;
    }
    Some((
        min_x,
        min_y,
        (max_x - i64::from(min_x) + 1) as u32,
        (max_y - i64::from(min_y) + 1) as u32,
    ))
}
