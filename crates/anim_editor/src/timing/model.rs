//! Canonical dope-sheet row/key models (spec §43 implementation step 1).
//!
//! These are the ONE row/key source shared by the dope sheet, the X-sheet
//! and every timing view — "Dope sheet and X-sheet share the same
//! underlying row/key model, so views cannot disagree" (§43 internal
//! logic). They are derived (never authoritative): the document owns the
//! keys; a model is a pure function of (document, revision, view config).
//!
//! Ids inside a model are deterministic view ids derived by BLAKE3 from
//! the key's canonical identity material (node, role, channel, exact
//! time). They are stable across processes and cache states but change
//! when the key itself moves — selection references are re-validated
//! against the current model and stale entries are filtered + reported
//! (§43 error handling), never silently repaired.

use anim_core::{
    hash::{append_u32, append_u8, Canonical},
    FramePos, NodeId, Rational, Revision,
};
use anim_project::StableId;

/// Which document namespace owns a channel. Face timeline keys live on the
/// scene-level `FaceTimeline`, not on a node, so the dope model carries an
/// explicit owner instead of faking a node (spec §43: WP18/19 channels
/// become dope-sheet rows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChannelOwner {
    /// WP04/15/20 node property track on this scene node.
    Node(NodeId),
    /// WP19 scene-level face timeline.
    Face(anim_core::SceneId),
}

impl Canonical for ChannelOwner {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        match self {
            Self::Node(id) => {
                append_u8(out, 0);
                id.append_canonical(out);
            }
            Self::Face(scene) => {
                append_u8(out, 1);
                scene.append_canonical(out);
            }
        }
    }
}

/// Which WP owns the data behind a row. Rows from different sources never
/// merge: the role is part of the channel identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChannelRole {
    /// WP04 node property track (authored animation).
    Property,
    /// WP20 generated mechanic channel write (`action.` prefix).
    Action,
    /// WP19 face timeline channel.
    Face,
    /// WP15 camera-flagged node property track (canonical camera names).
    Camera,
}

impl ChannelRole {
    pub const fn code(self) -> u8 {
        match self {
            Self::Property => 0,
            Self::Action => 1,
            Self::Face => 2,
            Self::Camera => 3,
        }
    }
}

impl Canonical for ChannelRole {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        append_u8(out, self.code());
    }
}

/// Identifies one channel: owner + deterministic channel id + role. The
/// channel id is the BLAKE3-derived u64 of the canonical channel name
/// (`derive_channel_id`); names live on the row for display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelRef {
    pub owner: ChannelOwner,
    pub channel: u64,
    pub role: ChannelRole,
}

impl ChannelRef {
    /// Deterministic channel id from the canonical channel name.
    pub fn derive_channel_id(name: &str) -> u64 {
        let digest =
            anim_core::hash::domain_hash("anim_engine/channel_id_v1", name.as_bytes());
        u64::from_le_bytes(digest[..8].try_into().unwrap_or([0; 8]))
    }

    /// Deterministic row id derived from the canonical identity material.
    pub fn row_id(&self) -> KeyRowId {
        let mut payload = Vec::new();
        self.append_canonical(&mut payload);
        let digest = anim_core::hash::domain_hash("anim_engine/key_row_id_v1", &payload);
        KeyRowId(u64::from_le_bytes(digest[..8].try_into().unwrap_or([0; 8])))
    }
}

impl Canonical for ChannelRef {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        self.owner.append_canonical(out);
        out.extend_from_slice(&self.channel.to_le_bytes());
        self.role.append_canonical(out);
    }
}

/// Deterministic dope-sheet row identity (derived, not stored).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyRowId(pub u64);

impl Canonical for KeyRowId {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0.to_le_bytes());
    }
}

/// Where a key came from (spec §43: reports must distinguish authored,
/// generated and inferred data).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyOrigin {
    /// Animator-authored property key.
    Authored,
    /// WP20 mechanic bake output (present in a BakeRecord).
    Generated,
    /// Suggested by analysis (e.g. inferred phase boundaries) — never
    /// editable data; a view-side annotation only.
    Inferred,
}

impl KeyOrigin {
    pub const fn code(self) -> u8 {
        match self {
            Self::Authored => 0,
            Self::Generated => 1,
            Self::Inferred => 2,
        }
    }
}

impl Canonical for KeyOrigin {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        append_u8(out, self.code());
    }
}

/// Compact key flags carried into every view (bit flags keep the model
/// free of per-flag vectors).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct KeyFlags(pub u32);

impl KeyFlags {
    /// Key present in a WP20 BakeRecord (generated data).
    pub const GENERATED: Self = Self(1 << 0);
    /// Key locked against move/edit by an editor tool (session-side flag
    /// folded into the view; never persisted).
    pub const LOCKED: Self = Self(1 << 1);
    /// Key sits exactly on a frame boundary (no subframe offset).
    pub const ON_FRAME: Self = Self(1 << 2);
    /// The key's OUTGOING easing is Step, so its pose is held to the next
    /// key (spacing charts and X-sheet cells mark this as an exposure).
    pub const STEPPED: Self = Self(1 << 4);
    /// Value at this key is nonfinite (InvalidNumericValue-era authored
    /// data can never persist, so this marks VIEW-evaluation failures only).
    pub const INVALID: Self = Self(1 << 3);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl Canonical for KeyFlags {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        append_u32(out, self.0);
    }
}

/// One key slot in the canonical model. `time` is the exact document
/// time (seconds Rational — the identity currency shared by property and
/// action keys); `frame` is its floor position on the project grid for
/// display. Both are carried because §43 pins `KeySlot.time: FramePos`
/// for display while commands must locate keys by EXACT time.
///
/// Field order IS the canonical order (time-major): the derived `Ord`
/// sorts keys along the timeline, with the derived id as the final
/// tie-breaker. `append_canonical` keeps its released field order and is
/// deliberately NOT declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeySlot {
    pub time: Rational,
    pub frame: FramePos,
    pub origin: KeyOrigin,
    pub flags: KeyFlags,
    /// Deterministic view id: BLAKE3 of the canonical identity material.
    pub key: StableId,
}

impl KeySlot {
    /// Derive the deterministic id for one key's identity material.
    pub fn derive_id(channel: ChannelRef, time: &Rational) -> StableId {
        let mut payload = Vec::new();
        channel.append_canonical(&mut payload);
        time.append_canonical(&mut payload);
        let digest = anim_core::hash::domain_hash("anim_engine/key_slot_id_v1", &payload);
        StableId::from_u64(u64::from_le_bytes(digest[..8].try_into().unwrap_or([0; 8])))
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.append_canonical(&mut out);
        out
    }
}

impl Canonical for KeySlot {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.key.0.to_le_bytes());
        self.time.append_canonical(out);
        self.frame.append_canonical(out);
        self.origin.append_canonical(out);
        self.flags.append_canonical(out);
    }
}

/// One channel's worth of keys. Keys are canonically ordered by
/// (exact time, id); rows are canonically ordered by (owner, role, id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    pub id: KeyRowId,
    pub channel: ChannelRef,
    /// Canonical channel name for display (property name, or
    /// `face.{index:02}` for face channels).
    pub name: String,
    pub keys: Vec<KeySlot>,
}

impl KeyRow {
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.append_canonical(&mut out);
        out
    }
}

impl Canonical for KeyRow {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        self.id.append_canonical(out);
        self.channel.append_canonical(out);
        self.name.append_canonical(out);
        append_u32(out, self.keys.len() as u32);
        for k in &self.keys {
            k.append_canonical(out);
        }
    }
}

/// Segment between consecutive keys of a row (dope-sheet block). The
/// block AFTER the final key is included as `tail = true` (held forever
/// by WP04 evaluation semantics); tail `end` repeats the start frame to
/// mark "open-ended".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntervalBlock {
    pub row: KeyRowId,
    pub start: FramePos,
    pub end: FramePos,
    /// Segment after the final key (held indefinitely).
    pub tail: bool,
    /// Previous key easing was Step (value constant across the segment).
    pub hold: bool,
}

impl Canonical for IntervalBlock {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        self.row.append_canonical(out);
        self.start.append_canonical(out);
        self.end.append_canonical(out);
        anim_core::hash::append_bool(out, self.tail);
        anim_core::hash::append_bool(out, self.hold);
    }
}

/// View-side phase marker. The model merges persisted WP21 markers,
/// derived WP20 phase-boundary markers and scene Cut markers; origin +
/// the id-derivation material keep them distinguishable (spec §43
/// "WP20 phase data becomes markers and review rows").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PhaseMarkerView {
    pub id: StableId,
    pub tick: FramePos,
    pub origin: MarkerViewOrigin,
}

/// Where a view marker came from. `Cut`/`Phase` are derived, read-only;
/// `Manual`/`Generated` mirror the persisted `MarkerOrigin` (the full
/// label lives in the document).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkerViewOrigin {
    Manual,
    Generated,
    /// Camera cut from `SceneMarker { kind: Cut }`.
    Cut,
    /// WP20 bake phase boundary (leg transition), derived at view time.
    Phase,
}

impl MarkerViewOrigin {
    pub const fn code(self) -> u8 {
        match self {
            Self::Manual => 0,
            Self::Generated => 1,
            Self::Cut => 2,
            Self::Phase => 3,
        }
    }
}

impl Canonical for MarkerViewOrigin {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        append_u8(out, self.code());
    }
}

impl Canonical for PhaseMarkerView {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.id.0.to_le_bytes());
        self.tick.append_canonical(out);
        self.origin.append_canonical(out);
    }
}

/// The canonical dope-sheet model (spec §43 `DopeSheetModel`). Derived
/// from one (document, revision, view config) triple; every field is in
/// canonical order, so two builds over the same inputs hash identically
/// across processes and cache states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DopeSheetModel {
    pub scene: anim_core::SceneId,
    pub revision: Revision,
    pub rows: Vec<KeyRow>,
    pub blocks: Vec<IntervalBlock>,
    pub markers: Vec<PhaseMarkerView>,
    pub annotations: Vec<anim_project::schema::AnnotationId>,
}

impl DopeSheetModel {
    /// Canonical hash material for the whole model (report/cache checks).
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.append_canonical(&mut out);
        out
    }

    /// Domain-separated digest of the model.
    pub fn model_digest(&self) -> [u8; 32] {
        anim_core::hash::domain_hash(
            "anim_engine/dope_sheet_model_v1",
            &self.canonical_bytes(),
        )
    }
}

impl Canonical for DopeSheetModel {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        self.scene.append_canonical(out);
        self.revision.append_canonical(out);
        append_u32(out, self.rows.len() as u32);
        for r in &self.rows {
            r.append_canonical(out);
        }
        append_u32(out, self.blocks.len() as u32);
        for b in &self.blocks {
            b.append_canonical(out);
        }
        append_u32(out, self.markers.len() as u32);
        for m in &self.markers {
            m.append_canonical(out);
        }
        append_u32(out, self.annotations.len() as u32);
        for a in &self.annotations {
            out.extend_from_slice(&a.0.to_le_bytes());
        }
    }
}

/// A selection entry: (channel, key id) handles. Handles are resolved
/// against a model; unresolvable entries are STALE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeyHandle {
    pub row: KeyRowId,
    pub key: StableId,
}

/// Exact selection filter (§43 error handling: "Stale selection entries
/// are filtered and reported; commands do not partially apply").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionResolution {
    pub live: Vec<KeyHandle>,
    pub stale: Vec<KeyHandle>,
}

/// Resolve handles against a model, splitting live vs stale. `live` is in
/// canonical HANDLE order (row id, then derived key id) — not selection
/// order, and not timeline order (commands must be selection-order
/// independent; the derived key id is a BLAKE3 view id, so this sort is
/// identity-stable but not chronological).
pub fn resolve_selection(
    model: &DopeSheetModel,
    handles: &[KeyHandle],
) -> SelectionResolution {
    let mut live = Vec::new();
    let mut stale = Vec::new();
    for handle in handles {
        let found = model.rows.iter().any(|row| {
            row.id == handle.row && row.keys.iter().any(|k| k.key == handle.key)
        });
        if found {
            if !live.contains(handle) {
                live.push(*handle);
            }
        } else {
            stale.push(*handle);
        }
    }
    // Canonical order (row, key) regardless of input order.
    live.sort_unstable();
    live.dedup();
    stale.sort_unstable();
    stale.dedup();
    SelectionResolution { live, stale }
}
