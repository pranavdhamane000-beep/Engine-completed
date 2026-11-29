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

use anim_actions::baker::{bake_digest, bake_mechanic};
use anim_actions::types::{ActionClip, BakeContext, LoopMode, ParamsMap};
use anim_actions::MechanicLibrary;
use anim_assets::hash::ContentHash;
use anim_assets::manifest::AssetManifestEntry;
use anim_core::id::{AssetId, NodeId, SceneId};
use anim_core::FramePos;
use anim_core::MechanicInstanceId;
use anim_core::Rational;
use anim_project::scene::NodeData;
use anim_project::schema::actions::{BakeRecord, MechanicInstance, ParamValue};
use anim_project::schema::character::{
    ArtBinding, BoneRest, CharacterBinding, CharacterBone, ContactPin, ContactSpan,
    IkChainSpec, IkTargetKey, SocketLocal, SocketSpec, WireJointLimit, WirePoleSource,
    WireSolverKind, CHARACTER_SCHEMA_VERSION,
};
use anim_project::{Easing, PropertyKey, PropertyTrack, PropertyValue};
use std::collections::BTreeMap;
use uuid::Uuid;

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

/// Fixed rig UUID for the character binding — byte-stable across builds.
const CLIP_RIG_UUID: Uuid = Uuid::from_u128(0x4c13_0000_0000_0000_0000_0000_0000_0000);

/// Frame index → exact rational SECONDS, the same conversion the acceptance
/// fixtures use after ADR-0023 §9 found frame counts authored as times.
fn frame_time(frame: i64) -> Rational {
    Rational::new(i128::from(frame) * i128::from(CLIP_FPS_DEN), i128::from(CLIP_FPS_NUM))
        .expect("integral frame time at 24/1")
}

/// Convert a canvas pivot delta to scene-world units. Scene space is Y-down,
/// matching the evaluated hierarchy and renderer; the solver consumes those
/// same coordinates and must not mirror them a second time.
fn pivot_to_world(pivot_px: [f64; 2], parent_pivot_px: [f64; 2]) -> [f64; 2] {
    let dx = (pivot_px[0] - parent_pivot_px[0]) * UNITS_PER_PIXEL * CLIP_SCALE;
    let dy = (pivot_px[1] - parent_pivot_px[1]) * UNITS_PER_PIXEL * CLIP_SCALE;
    [dx, dy]
}

pub const ARTICULATED_PARTS: [&str; 15] = [
    "upper_torso_collar",
    "pelvis",
    "head_neck",
    "thigh_near",
    "shin_near",
    "foot_near",
    "thigh_far",
    "shin_far",
    "foot_far",
    "upper_arm_near",
    "forearm_near",
    "hand_near",
    "upper_arm_far",
    "forearm_far",
    "hand_far",
];

fn binding_bone_for_part(part: &str) -> &'static str {
    if let Some(part) =
        ARTICULATED_PARTS.iter().copied().find(|candidate| *candidate == part)
    {
        return part;
    }
    let base = part
        .strip_suffix("_heel_contact")
        .or_else(|| part.strip_suffix("_toe_off"))
        .unwrap_or(part);
    if let Some(base) =
        ARTICULATED_PARTS.iter().copied().find(|candidate| *candidate == base)
    {
        return base;
    }
    let mut parent = RIG_STACK
        .iter()
        .find(|rig| rig.part == part)
        .and_then(|rig| rig.parent)
        .expect("decorative part has a parent");
    while !ARTICULATED_PARTS.contains(&parent) {
        parent = RIG_STACK
            .iter()
            .find(|rig| rig.part == parent)
            .and_then(|rig| rig.parent)
            .expect("decorative part has an articulated ancestor");
    }
    parent
}

/// Build the CharacterBinding for the clip's character.
///
/// The owner is the virtual root node. The rig root bone is `upper_torso_collar`
/// (parent None in binding; scene parent is owner). All other bones match
/// their scene parents from RIG_STACK. Segment lengths are derived from
/// consecutive pivots in world units. TwoBone IK chains for near/far legs
/// (thigh→shin→foot, effector = foot). Ground contact spans from
/// foot_windows heel/toe intervals. Foot sockets at ankle with sole offsets.
fn build_character_binding(
    table: &TrimTable,
    foot_offsets: &BTreeMap<String, [f64; 2]>,
    rig_root_node: NodeId,
) -> CharacterBinding {
    // Map part name -> pivot in canvas pixels
    let pivot_px: std::collections::BTreeMap<&str, [f64; 2]> = RIG_STACK
        .iter()
        .filter_map(|rig| {
            table
                .row(rig.part)
                .map(|row| (rig.part, [f64::from(row.pivot[0]), f64::from(row.pivot[1])]))
        })
        .collect();

    // Bone rest transforms: translation from parent pivot to this pivot in world units
    let mut bones: BTreeMap<NodeId, CharacterBone> = BTreeMap::new();
    let slot_of: BTreeMap<&str, usize> =
        RIG_STACK.iter().enumerate().map(|(i, p)| (p.part, i)).collect();

    for rig in RIG_STACK.iter().filter(|rig| ARTICULATED_PARTS.contains(&rig.part)) {
        let node = node_slot(slot_of[rig.part]);
        let pivot = *pivot_px.get(rig.part).expect("pivot for part");
        let parent_pivot = match rig.parent {
            Some(p) => *pivot_px.get(p).expect("parent pivot"),
            None => ROOT_ORIGIN,
        };
        let [rest_x, rest_y] = pivot_to_world(pivot, parent_pivot);

        // A bone's length is the segment from its head to the next joint.
        // Leaves retain their parent-segment length as a positive terminal
        // length; active two-bone chains always have an articulated child.
        let child_pivot = RIG_STACK
            .iter()
            .find(|child| {
                child.parent == Some(rig.part) && ARTICULATED_PARTS.contains(&child.part)
            })
            .and_then(|child| pivot_px.get(child.part).copied())
            .unwrap_or(parent_pivot);
        let length = {
            let dx = child_pivot[0] - pivot[0];
            let dy = child_pivot[1] - pivot[1];
            ((dx * dx + dy * dy).sqrt()) * UNITS_PER_PIXEL * CLIP_SCALE
        };

        // Joint limit: Fixed for root, Revolute for legs/arms, Free for torso/head
        let limit = match rig.part {
            "upper_torso_collar" => WireJointLimit::Fixed,
            "pelvis" => WireJointLimit::Revolute { min: -0.5, max: 0.5 },
            "thigh_near" | "thigh_far" => WireJointLimit::Revolute { min: -2.5, max: 1.0 },
            "shin_near" | "shin_far" => WireJointLimit::Revolute { min: -2.5, max: 2.5 },
            "foot_near" | "foot_far" => WireJointLimit::Revolute { min: -0.8, max: 0.8 },
            "upper_arm_near" | "upper_arm_far" => {
                WireJointLimit::Revolute { min: -2.5, max: 2.5 }
            }
            "forearm_near" | "forearm_far" => {
                WireJointLimit::Revolute { min: -2.5, max: 0.0 }
            }
            "hand_near" | "hand_far" => WireJointLimit::Revolute { min: -1.0, max: 1.0 },
            "head_neck" => WireJointLimit::Revolute { min: -0.8, max: 0.8 },
            _ => WireJointLimit::Free,
        };

        // Deform: true for main body parts, false for decorative/clothing
        let deform = matches!(
            rig.part,
            "upper_torso_collar"
                | "pelvis"
                | "head_neck"
                | "thigh_near"
                | "shin_near"
                | "foot_near"
                | "thigh_far"
                | "shin_far"
                | "foot_far"
                | "upper_arm_near"
                | "forearm_near"
                | "hand_near"
                | "upper_arm_far"
                | "forearm_far"
                | "hand_far"
        );

        // Parent in binding: None for rig root, else parent's node
        let binding_parent = if rig.part == "upper_torso_collar" {
            None
        } else {
            rig.parent.map(|p| node_slot(slot_of[p]))
        };

        bones.insert(
            node,
            CharacterBone {
                parent: binding_parent,
                rest: BoneRest {
                    x: rest_x,
                    y: rest_y,
                    rotation: 0.0,
                    depth: (RIG_STACK.len() - slot_of[rig.part]) as f64,
                },
                length,
                limit,
                deform,
            },
        );
    }

    // Every picture follows its own joint when articulated, the base foot for
    // alternate foot art, or the nearest articulated ancestor for decoration.
    let mut bindings: BTreeMap<NodeId, ArtBinding> = BTreeMap::new();
    for rig in RIG_STACK {
        let joint_node = node_slot(slot_of[binding_bone_for_part(rig.part)]);
        let art_node = art_slot(slot_of[rig.part]);
        bindings.insert(art_node, ArtBinding { bone: joint_node });
    }

    // The heel is the default foot socket; toe-off spans override it with
    // their own measured effector-local contact pin.
    let mut sockets: BTreeMap<Uuid, SocketSpec> = BTreeMap::new();
    for (side, is_left) in [("foot_near", true), ("foot_far", false)] {
        let foot_joint = node_slot(slot_of[side]);
        let heel_part = format!("{}_heel_contact", side);
        let [heel_x, heel_y] = foot_offsets[&heel_part];
        let socket_id = Uuid::from_u128(match side {
            "foot_near" => 0x4c14_0000_0000_0000_0000_0000_0000_0000,
            _ => 0x4c15_0000_0000_0000_0000_0000_0000_0000,
        });
        sockets.insert(
            socket_id,
            SocketSpec {
                bone: foot_joint,
                local: SocketLocal {
                    x: heel_x,
                    y: heel_y,
                    rotation: 0.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    depth: 0.0,
                },
                kind: anim_project::schema::character::WireSocketKind::Foot { is_left },
            },
        );
    }

    // IK Chains: TwoBone for near and far legs
    // Chain: thigh -> shin -> foot (effector = foot)
    let mut chains: BTreeMap<Uuid, IkChainSpec> = BTreeMap::new();
    let targets: BTreeMap<Uuid, Vec<IkTargetKey>> = BTreeMap::new();

    // Near leg
    let thigh_near = node_slot(slot_of["thigh_near"]);
    let shin_near = node_slot(slot_of["shin_near"]);
    let foot_near = node_slot(slot_of["foot_near"]);
    let chain_id_near = Uuid::from_u128(0x4c16_0000_0000_0000_0000_0000_0000_0000u128);

    chains.insert(
        chain_id_near,
        IkChainSpec {
            bones: vec![thigh_near, shin_near],
            effector: foot_near,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );
    // Far leg
    let thigh_far = node_slot(slot_of["thigh_far"]);
    let shin_far = node_slot(slot_of["shin_far"]);
    let foot_far = node_slot(slot_of["foot_far"]);
    let chain_id_far = Uuid::from_u128(0x4c17_0000_0000_0000_0000_0000_0000_0000u128);

    chains.insert(
        chain_id_far,
        IkChainSpec {
            bones: vec![thigh_far, shin_far],
            effector: foot_far,
            solver: WireSolverKind::TwoBone { pole: WirePoleSource::AuthoredSign(1) },
            blend: 1.0,
        },
    );
    // No empty target lists — contact locks will drive the targets at runtime.

    // Heel and toe windows are separate half-open contact spans. The saved
    // pin is effector-local; runtime acquisition projects it onto the plane
    // once at span start and then keeps that world point fixed.
    let mut contacts: BTreeMap<NodeId, Vec<ContactSpan>> = BTreeMap::new();
    let ground_plane_y = -GROUND_Y_UNITS; // n=(0,-1), n·p=distance => y=GROUND_Y_UNITS

    for side in ["foot_near", "foot_far"] {
        let foot = node_slot(slot_of[side]);
        let windows = foot_windows(side);
        let mut spans: Vec<ContactSpan> = Vec::new();

        for (name, intervals) in &windows {
            let variant = match *name {
                "heel_contact" => format!("{side}_heel_contact"),
                "toe_off" => format!("{side}_toe_off"),
                _ => continue,
            };
            let [x, y] = foot_offsets[&variant];
            for (start_frame, end_frame) in intervals {
                spans.push(ContactSpan {
                    start: FramePos::new(*start_frame, Rational::zero())
                        .expect("frame pos"),
                    end: FramePos::new(*end_frame, Rational::zero()).expect("frame pos"),
                    normal_x: 0.0,
                    normal_y: -1.0, // scene Y-down: upward is negative Y
                    plane_distance: ground_plane_y,
                    pin: Some(ContactPin { x, y }),
                });
            }
        }

        contacts.insert(foot, spans);
    }

    CharacterBinding {
        version: CHARACTER_SCHEMA_VERSION,
        rig_id: CLIP_RIG_UUID,
        root: rig_root_node,
        bones,
        sockets,
        bindings,
        chains,
        targets,
        contacts,
        pelvis_correction_limit_world: 1.0,
        skins: BTreeMap::new(),
        mechanic: None,
        face: None,
    }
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

fn ground_root_to_near_sole(document: &mut anim_project::ProjectDocument) {
    let scene_id = scene_id();
    let at = FramePos::zero();
    let snapshot = anim_scene::SceneEvaluator::evaluate(document, scene_id, at)
        .expect("frame-zero snapshot");
    let scene = document.scenes.get(&scene_id).expect("clip scene");
    let owner = root_slot();
    let binding = &scene.characters[&owner];
    let near = *scene
        .nodes
        .iter()
        .find(|(_, node)| node.name == "foot_near_joint")
        .expect("near foot")
        .0;
    let socket =
        binding.sockets.values().find(|socket| socket.bone == near).expect("near socket");
    let node =
        snapshot.nodes.iter().find(|node| node.id == near).expect("near foot snapshot");
    let rotation = node.world_transform[1][0].atan2(node.world_transform[0][0]);
    let (sin, cos) = rotation.sin_cos();
    let offset = [
        cos * socket.local.x - sin * socket.local.y,
        sin * socket.local.x + cos * socket.local.y,
    ];
    let sole_y = node.world_transform[1][2] + offset[1];
    let correction = GROUND_Y_UNITS - sole_y;
    let scene = document.scenes.get_mut(&scene_id).expect("clip scene");
    let root = scene.nodes.get_mut(&owner).expect("root node");
    let track = root.properties.get_mut("translation_y").expect("root y track");
    if let Some(anim_project::PropertyValue::Float(value)) = track.default.as_mut() {
        *value += correction;
    }
    for key in &mut track.keys {
        if let anim_project::PropertyValue::Float(value) = &mut key.value {
            *value += correction;
        }
    }
}

fn author_airborne_targets(document: &mut anim_project::ProjectDocument) {
    let scene_id = scene_id();
    let scene = document.scenes.get(&scene_id).expect("clip scene");
    let owner = root_slot();
    let binding = &scene.characters[&owner];
    let near = *scene
        .nodes
        .iter()
        .find(|(_, node)| node.name == "foot_near_joint")
        .expect("near foot")
        .0;
    let far = *scene
        .nodes
        .iter()
        .find(|(_, node)| node.name == "foot_far_joint")
        .expect("far foot")
        .0;
    let near_chain = *binding
        .chains
        .iter()
        .find(|(_, chain)| chain.effector == near)
        .expect("near chain")
        .0;
    let far_chain = *binding
        .chains
        .iter()
        .find(|(_, chain)| chain.effector == far)
        .expect("far chain")
        .0;
    let mut near_keys = Vec::new();
    let mut far_keys = Vec::new();
    for frame in 72..(CLIP_DURATION_FRAMES as i64) {
        for subframe in 0..4i128 {
            let at = FramePos::new(frame, Rational::new(subframe, 4).expect("subframe"))
                .expect("position");
            let snapshot = anim_scene::SceneEvaluator::evaluate(document, scene_id, at)
                .expect("airborne snapshot");
            let ankle = |foot| {
                let node = snapshot
                    .nodes
                    .iter()
                    .find(|node| node.id == foot)
                    .expect("ankle in snapshot");
                [node.world_transform[0][2], node.world_transform[1][2]]
            };
            near_keys.push(IkTargetKey {
                at,
                x: ankle(near)[0],
                y: ankle(near)[1],
                orientation: 0.0,
                weight: 1.0,
                node: None,
            });
            far_keys.push(IkTargetKey {
                at,
                x: ankle(far)[0],
                y: ankle(far)[1],
                orientation: 0.0,
                weight: 1.0,
                node: None,
            });
        }
    }
    let scene = document.scenes.get_mut(&scene_id).expect("clip scene");
    let binding = scene.characters.get_mut(&owner).expect("binding");
    binding.targets.insert(near_chain, near_keys);
    binding.targets.insert(far_chain, far_keys);
}

fn author_phase_linked_stances(document: &mut anim_project::ProjectDocument) {
    let scene_id = scene_id();
    let frame_rate = document.frame_rate;
    let scene = document.scenes.get_mut(&scene_id).expect("clip scene");
    let owner = root_slot();
    let contacts = scene.characters[&owner].contacts.clone();
    let library = MechanicLibrary::builtin();
    let template = library.by_kind(anim_actions::types::MechanicKind::Walk)[0].clone();
    let duration_param = template
        .param_by_name(anim_actions::baker::DURATION_PARAM)
        .expect("duration parameter")
        .id;
    let mut index = 0u128;
    for spans in contacts.values() {
        for span in spans {
            let length = span.end.frame() - span.start.frame();
            let total = length * 4;
            let id = MechanicInstanceId::from_u128(
                0x4c18_0000_0000_0000_0000_0000_0000_0000 + index,
            );
            index += 1;
            let anchor = FramePos::new(span.start.frame() - length, Rational::zero())
                .expect("stance anchor");
            let params =
                ParamsMap::from_pairs(vec![(duration_param, ParamValue::Int(total))]);
            let mut context = BakeContext {
                character: owner,
                instance: id,
                anchor,
                frame_rate,
                rig: Vec::new(),
                clips: BTreeMap::new(),
                base_values: BTreeMap::new(),
                current_positions: BTreeMap::new(),
                correction_cap: template.corrections.cap,
                seed: None,
            };
            for bone in &template.required_bones {
                context.rig.push(bone.name.clone());
                context.current_positions.insert(bone.name.clone(), [0.0, 0.0]);
            }
            for bones in template.corrections.bones.values() {
                for bone in bones {
                    if !context.rig.contains(bone) {
                        context.rig.push(bone.clone());
                    }
                    context.current_positions.insert(bone.clone(), [0.0, 0.0]);
                }
            }
            let clip_duration = Rational::new(i128::from(total), 1).expect("bake duration");
            for layer in &template.required_layers {
                context.clips.insert(
                    layer.clip.clone(),
                    ActionClip::single(
                        &layer.clip,
                        clip_duration,
                        LoopMode::Loop,
                        "spine.rotation",
                        vec![(Rational::zero(), 0.0), (clip_duration, 1.0)],
                    ),
                );
            }
            let bake = bake_mechanic(&template, &params, &context).expect("stance bake");
            assert_eq!(
                bake.error_count(),
                0,
                "stance bake reported an error: {:?}",
                bake.diagnostics
            );
            let digest = bake_digest(&bake).expect("bake digest");
            scene.mechanic_instances.insert(
                id,
                MechanicInstance {
                    id,
                    character: owner,
                    template: template.id,
                    template_revision: template.revision,
                    params: vec![(duration_param, ParamValue::Int(total))],
                    anchor,
                    bake_digest: Some(digest),
                    enabled: true,
                    corrections: BTreeMap::new(),
                },
            );
            scene.bake_records.insert(
                id,
                BakeRecord {
                    instance: id,
                    template: template.id,
                    template_revision: template.revision,
                    digest,
                    keys: bake.keys,
                    root_motion: bake.root_motion,
                    mixer_version: anim_actions::layers::POSE_MIXER_VERSION,
                    root_motion_version:
                        anim_actions::root_motion::ROOT_MOTION_ALGORITHM_VERSION,
                },
            );
        }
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
    document.simulation.ticks_per_frame = 4;
    let mut scene = anim_project::scene::SceneData {
        name: "walk_jump_landing".into(),
        ..Default::default()
    };

    // Slot order is RIG_STACK order, so ids and depth are both a function of
    // the README table and nothing else.
    let slot_of: BTreeMap<&str, usize> =
        RIG_STACK.iter().enumerate().map(|(i, p)| (p.part, i)).collect();

    let mut objects: Vec<(ContentHash, Vec<u8>)> = Vec::new();
    let mut foot_offsets: BTreeMap<String, [f64; 2]> = BTreeMap::new();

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
        let side = if rig.part.starts_with("foot_near") {
            Some("foot_near")
        } else if rig.part.starts_with("foot_far") {
            Some("foot_far")
        } else {
            None
        };
        if let Some(side) = side {
            let bottom = (0..decoded.1)
                .rev()
                .find(|y| {
                    (0..decoded.0)
                        .any(|x| decoded.2[((y * decoded.0 + x) * 4) as usize + 3] > 32)
                })
                .ok_or_else(|| format!("foot variant '{}' has no opaque sole", rig.part))?;
            let sole_x: Vec<u32> = (0..decoded.0)
                .filter(|x| decoded.2[((bottom * decoded.0 + x) * 4) as usize + 3] > 32)
                .collect();
            let contact_x = sole_x.iter().sum::<u32>() as f64 / sole_x.len() as f64;
            let ankle = table.row(side).expect("ankle pivot");
            foot_offsets.insert(
                rig.part.to_string(),
                pivot_to_world(
                    [
                        f64::from(row.trim[0]) + contact_x,
                        f64::from(row.trim[1]) + f64::from(bottom),
                    ],
                    [f64::from(ankle.pivot[0]), f64::from(ankle.pivot[1])],
                ),
            );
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

    // Build and insert the character binding (owner = virtual root).
    let rig_root_node = node_slot(slot_of["upper_torso_collar"]);
    let character = build_character_binding(&table, &foot_offsets, rig_root_node);
    scene.characters.insert(root_slot(), character);

    // Cycle guard the validator wants: a part may not be its own ancestor.
    // RIG_STACK is authored as a tree, and this says so in data.
    document.scenes.insert(scene_id(), scene);
    ground_root_to_near_sole(&mut document);
    author_airborne_targets(&mut document);
    author_phase_linked_stances(&mut document);
    Ok((document, objects))
}

/// Author a separate weighted version of the outer cloak using the clip's
/// trimmed artwork and neutral pivots. The contact acceptance clip stays rigid.
pub fn weighted_cloak_binding(
    repo_root: &std::path::Path,
    document: &anim_project::ProjectDocument,
) -> Result<(NodeId, NodeId, CharacterBinding), String> {
    use anim_project::schema::skin::{
        SkinBindingV1, SkinBone, SkinInfluence, SkinVertex, WireMatrix3,
        SKIN_BINDING_VERSION,
    };

    let table = TrimTable::load(repo_root).map_err(|error| error.to_string())?;
    let part = "outer_cloak_near";
    let torso = "upper_torso_collar";
    let hip = "pelvis";
    let slot =
        |name| RIG_STACK.iter().position(|rig| rig.part == name).expect("clip rig part");
    let art = art_slot(slot(part));
    let torso_id = node_slot(slot(torso));
    let hip_id = node_slot(slot(hip));
    let row = |name| table.row(name).ok_or_else(|| format!("missing trim row for {name}"));
    let [x, y, width, height] = row(part)?.trim.map(f64::from);
    let matrix =
        |sx, sy, tx, ty| WireMatrix3 { m: [[sx, 0.0, tx], [0.0, sy, ty], [0.0, 0.0, 1.0]] };
    let [cx, cy] = pivot_to_world([x + width / 2.0, y + height / 2.0], ROOT_ORIGIN);
    let unit = UNITS_PER_PIXEL * CLIP_SCALE / QUAD_EXTENT_WORLD;
    let [sx, sy] = [width * unit, height * unit];
    let mut bones = Vec::new();
    for (name, bone) in [(torso, torso_id), (hip, hip_id)] {
        // This clip's canonical rest has zero rotation and unit bone scales.
        // inverse(restBoneWorld) × restArtWorld subtracts the neutral pivot.
        let [bx, by] = pivot_to_world(row(name)?.pivot.map(f64::from), ROOT_ORIGIN);
        bones.push(SkinBone { bone, inverse_bind: matrix(sx, sy, cx - bx, cy - by) });
    }
    bones.sort_by_key(|entry| entry.bone);
    let mut vertices = Vec::new();
    for (y, hip_weight) in [(-1.0, 0.0), (0.0, 0.25), (1.0, 0.5)] {
        let mut influences =
            vec![SkinInfluence { bone: torso_id, weight: 1.0 - hip_weight }];
        if hip_weight > 0.0 {
            influences.push(SkinInfluence { bone: hip_id, weight: hip_weight });
        }
        influences.sort_by_key(|entry| entry.bone);
        for x in [-1.0, 1.0] {
            vertices.push(SkinVertex {
                bind: [x, y],
                uv: [(x + 1.0) / 2.0, (y + 1.0) / 2.0],
                influences: influences.clone(),
            });
        }
    }
    let owner = root_slot();
    let mut binding = document
        .scenes
        .get(&scene_id())
        .and_then(|scene| scene.characters.get(&owner))
        .ok_or_else(|| "contact clip character missing".to_owned())?
        .clone();
    binding.skins.insert(
        art,
        SkinBindingV1 {
            version: SKIN_BINDING_VERSION,
            rest_owner: matrix(1.0, 1.0, 0.0, 0.0),
            rest_art: matrix(sx, sy, cx, cy),
            bones,
            vertices,
            triangles: vec![[0, 1, 2], [2, 1, 3], [2, 3, 4], [4, 3, 5]],
        },
    );
    Ok((owner, art, binding))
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
    let scene = &document.scenes[&scene_id()];
    let counts = scene.counts();
    let owner = root_slot();
    let binding = &scene.characters[&owner];
    let manifest = serde_json::json!({
        "scene_id": "Level3WalkJumpLanding",
        "title": "Level 3 — Walk, Jump and Landing",
        "fps_num": CLIP_FPS_NUM,
        "fps_den": CLIP_FPS_DEN,
        "width": CLIP_WIDTH,
        "height": CLIP_HEIGHT,
        "duration_frames": CLIP_DURATION_FRAMES,
        "node_count": counts.nodes,
        "track_count": counts.tracks,
        "event_count": counts.events,
        "resource_counts": {
            "meshes": 0,
            "bones": binding.bones.len(),
            "particles": 0,
            "lights": 0,
            "contact_spans": binding.contacts.values().map(Vec::len).sum::<usize>(),
            "airborne_target_keys": binding.targets.values().map(Vec::len).sum::<usize>(),
        },
        "ticks_per_frame": document.simulation.ticks_per_frame,
        "review_frames": {
            "planted": 2,
            "passing": 15,
            "running": 30,
            "airborne": 86,
            "touchdown": 96,
            "recovered": 118,
        },
        "image_tolerance": 2,
        "pcm_tolerance": 0,
    });
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("manifest.json"), manifest).map_err(|e| e.to_string())?;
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
