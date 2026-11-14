//! Dope-sheet derivation (spec §43 steps 3-4): the canonical row/key
//! model built from one (document, revision, view config) triple.
//!
//! Pure function: derives from `ProjectDocument` data only, never
//! mutates (spec §43 validation: calling any read-only view must not
//! change the document digest). Rows carry BOTH currencies of key time:
//! the exact document time (identity + commands) and the frame-floor
//! position (display + X-sheet).

use super::error::{TimingError, TimingResult};
use super::model::{
    ChannelOwner, ChannelRef, ChannelRole, DopeSheetModel, IntervalBlock, KeyFlags,
    KeyOrigin, KeyRow, KeySlot, MarkerViewOrigin, PhaseMarkerView,
};
use anim_core::{
    hash::{append_bool, append_u8, Canonical},
    FramePos, FrameRate, NodeId, Rational, Revision, SceneId,
};
use anim_project::property::Easing;
use anim_project::schema::{ActionPhaseLeg, FaceKeyframe};
use anim_project::ProjectDocument;
use anim_project::StableId;
use std::collections::{BTreeMap, BTreeSet};

/// Canonical camera-related property names. Single source of truth: the
/// anim_scene hierarchy constants (spec §13) — the old local duplicate
/// drifted and omitted scale_x/scale_y/z. `opacity`/`visible` are
/// deliberately EXCLUDED: they are render channels every node carries,
/// not camera-ness properties.
pub const CAMERA_PROPERTY_NAMES: [&str; 8] = [
    anim_scene::hierarchy::PROPERTY_CAMERA,
    anim_scene::hierarchy::PROPERTY_CAMERA_ZOOM,
    anim_scene::hierarchy::PROPERTY_TRANSLATION_X,
    anim_scene::hierarchy::PROPERTY_TRANSLATION_Y,
    anim_scene::hierarchy::PROPERTY_ROTATION,
    anim_scene::hierarchy::PROPERTY_SCALE_X,
    anim_scene::hierarchy::PROPERTY_SCALE_Y,
    anim_scene::hierarchy::PROPERTY_Z,
];

/// Upper bound (inclusive frame count) for any windowed timing view.
/// 250 000 frames ≈ 2.9 h at 24 fps — beyond any real shot; the bound
/// exists so a pathological `0..1_000_000`-style window cannot hang the
/// per-frame resolution loops that make the dope sheet O(W·I²).
pub const MAX_WINDOW_FRAMES: i64 = 250_000;

/// The single bounded-window gate shared by every timing view loop
/// (dope sheet, X-sheet, spacing/derivative sampling, arc analysis,
/// phase measurement, exposure conversion). Rejects inverted and
/// pathological spans before any frame is resolved.
pub(crate) fn validate_window(
    start: FramePos,
    end: FramePos,
    what: &str,
) -> TimingResult<()> {
    if end < start {
        return Err(TimingError::Validation(format!(
            "{what}: end {} before start {}",
            end.frame(),
            start.frame()
        )));
    }
    let frames = end.frame() - start.frame() + 1;
    if frames > MAX_WINDOW_FRAMES {
        return Err(TimingError::Validation(format!(
            "{what}: window of {frames} frames exceeds the {MAX_WINDOW_FRAMES}-frame bound \
             (per-frame views are linear/quadratic in window size; narrow the range)"
        )));
    }
    Ok(())
}

/// Per-output-frame X-sheet display filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XSheetFilter {
    /// Show every output frame.
    All,
    /// Show only frames where some row sources a new key (exposure
    /// changes — the classic X-sheet reading).
    KeyChangesOnly,
    /// Show only frames where at least one source is animator-authored.
    AuthoredOnly,
}

/// View configuration digest input (spec §43: views are keyed by
/// (document digest, scene revision, view configuration digest)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewConfig {
    pub scene: SceneId,
    /// Inclusive frame window.
    pub start: FramePos,
    pub end: FramePos,
    /// Channel role inclusion flags (canonical enum order).
    pub include_property: bool,
    pub include_action: bool,
    pub include_face: bool,
    pub include_camera: bool,
    /// Exclude `Dismissed` annotations from the model's annotation list.
    pub hide_dismissed_annotations: bool,
    /// X-sheet display filter.
    pub xsheet_filter: XSheetFilter,
}

impl ViewConfig {
    /// A config spanning the whole scene with every role visible.
    pub fn full(scene: SceneId, start: FramePos, end: FramePos) -> Self {
        Self {
            scene,
            start,
            end,
            include_property: true,
            include_action: true,
            include_face: true,
            include_camera: true,
            hide_dismissed_annotations: true,
            xsheet_filter: XSheetFilter::All,
        }
    }

    pub fn validate(&self) -> TimingResult<()> {
        validate_window(
            self.start,
            self.end,
            &format!("view config (scene {})", self.scene),
        )
    }

    /// Domain-separated canonical digest of the configuration.
    pub fn digest(&self) -> [u8; 32] {
        let mut payload = Vec::new();
        self.append_canonical(&mut payload);
        anim_core::hash::domain_hash("anim_engine/view_config_v1", &payload)
    }

    fn admits(&self, role: ChannelRole) -> bool {
        match role {
            ChannelRole::Property => self.include_property,
            ChannelRole::Action => self.include_action,
            ChannelRole::Face => self.include_face,
            ChannelRole::Camera => self.include_camera,
        }
    }
}

impl Canonical for ViewConfig {
    fn append_canonical(&self, out: &mut Vec<u8>) {
        self.scene.append_canonical(out);
        self.start.append_canonical(out);
        self.end.append_canonical(out);
        append_bool(out, self.include_property);
        append_bool(out, self.include_action);
        append_bool(out, self.include_face);
        append_bool(out, self.include_camera);
        append_bool(out, self.hide_dismissed_annotations);
        let filter_code: u8 = match self.xsheet_filter {
            XSheetFilter::All => 0,
            XSheetFilter::KeyChangesOnly => 1,
            XSheetFilter::AuthoredOnly => 2,
        };
        append_u8(out, filter_code);
    }
}

/// Deterministic marker-view id: derived from identity material prefixed
/// by the origin code so merged origins can never collide.
fn derive_marker_id(origin_code: u8, material: &[u8]) -> StableId {
    let mut payload = Vec::with_capacity(material.len() + 1);
    append_u8(&mut payload, origin_code);
    payload.extend_from_slice(material);
    let digest =
        anim_core::hash::domain_hash("anim_engine/phase_marker_view_id_v1", &payload);
    StableId::from_u64(u64::from_le_bytes(digest[..8].try_into().unwrap_or([0; 8])))
}

/// A row under construction: the model row plus per-key easing kept in
/// canonical key order (the block pass needs easing; the model type
/// deliberately does not carry it).
struct BuiltRow {
    row: KeyRow,
    /// (slot exact time, easing) ascending — aligned to `row.keys`.
    easings: Vec<(Rational, Easing)>,
}

impl BuiltRow {
    fn easing_for(&self, slot: &KeySlot) -> Easing {
        self.easings
            .binary_search_by(|(t, _)| t.cmp(&slot.time))
            .map(|i| self.easings[i].1)
            .unwrap_or(Easing::Linear)
    }
}

/// Derive the canonical dope-sheet model (spec §43
/// `derive_dope_sheet`). `revision` must equal the document's current
/// revision — a stale pair is a caller bug and typed-rejected rather
/// than silently re-read.
pub fn derive_dope_sheet(
    document: &ProjectDocument,
    revision: Revision,
    config: &ViewConfig,
) -> TimingResult<std::sync::Arc<DopeSheetModel>> {
    config.validate()?;
    if revision != document.revision {
        return Err(TimingError::Validation(format!(
            "derive_dope_sheet: requested revision {} disagrees with document revision {}",
            revision.0, document.revision.0
        )));
    }
    let scene = document
        .scenes
        .get(&config.scene)
        .ok_or_else(|| TimingError::MissingScene(config.scene.to_string()))?;
    let rate = FrameRate::new(document.frame_rate.num, document.frame_rate.den)
        .map_err(|e| TimingError::Validation(format!("frame rate: {e}")))?;

    // (node, property, time) provenance set from WP20 bake records →
    // Generated origin + baked easing override.
    let mut baked: BTreeMap<(NodeId, String, Rational), Easing> = BTreeMap::new();
    for record in scene.bake_records.values() {
        for write in &record.keys {
            baked.insert((write.node, write.property.clone(), write.time), write.easing);
        }
    }

    let mut built_rows: Vec<BuiltRow> = Vec::new();

    // ── Node property rows (WP04 authored, WP20 action, WP15 camera). ──
    for (node_id, node) in &scene.nodes {
        for (name, track) in &node.properties {
            let role = if name.starts_with(anim_actions::types::ACTION_PROPERTY_PREFIX) {
                ChannelRole::Action
            } else if CAMERA_PROPERTY_NAMES.contains(&name.as_str()) {
                ChannelRole::Camera
            } else {
                ChannelRole::Property
            };
            if !config.admits(role) {
                continue;
            }
            let channel = ChannelRef {
                owner: ChannelOwner::Node(*node_id),
                channel: ChannelRef::derive_channel_id(name),
                role,
            };
            let mut keys: Vec<KeySlot> = Vec::with_capacity(track.keys.len());
            let mut easings: Vec<(Rational, Easing)> = Vec::with_capacity(track.keys.len());
            for key in &track.keys {
                let frame = match rate.frame_containing(key.time) {
                    Ok(f) => f,
                    // Negative-time keys cannot be placed on the grid;
                    // they stay out of the view (validation guarantees
                    // well-formed documents; defense in depth).
                    Err(_) => continue,
                };
                let mut flags = KeyFlags::default();
                if frame.subframe().is_zero() {
                    flags = flags.union(KeyFlags::ON_FRAME);
                }
                let (origin, easing) = match baked.get(&(*node_id, name.clone(), key.time))
                {
                    Some(e) => {
                        flags = flags.union(KeyFlags::GENERATED);
                        (KeyOrigin::Generated, *e)
                    }
                    None => (KeyOrigin::Authored, key.easing),
                };
                if easing == Easing::Step {
                    flags = flags.union(KeyFlags::STEPPED);
                }
                keys.push(KeySlot {
                    key: KeySlot::derive_id(channel, &key.time),
                    time: key.time,
                    frame,
                    origin,
                    flags,
                });
                easings.push((key.time, easing));
            }
            keys.sort_unstable();
            keys.dedup_by(|a, b| a.key == b.key);
            easings.sort_unstable_by_key(|a| a.0);
            easings.dedup_by(|a, b| a.0 == b.0);
            if keys.is_empty() && track.default.is_none() {
                continue; // empty track with no authored default: nothing to show
            }
            built_rows.push(BuiltRow {
                row: KeyRow { id: channel.row_id(), channel, name: name.clone(), keys },
                easings,
            });
        }
    }

    // ── Face timeline rows (WP19; scene-level channels). ──
    if config.admits(ChannelRole::Face) {
        let timeline = &document.face.timeline;
        let mut by_channel: BTreeMap<u8, Vec<&FaceKeyframe>> = BTreeMap::new();
        for key in &timeline.keys {
            by_channel.entry(key.channel.0).or_default().push(key);
        }
        for (channel_index, keys) in by_channel {
            let name = match document
                .face
                .rig
                .as_ref()
                .and_then(|rig| rig.channels.iter().find(|c| c.id.0 == channel_index))
                .map(|c| c.name.clone())
            {
                Some(display) if !display.is_empty() => {
                    format!("face.{channel_index:02}.{display}")
                }
                _ => format!("face.{channel_index:02}"),
            };
            let channel = ChannelRef {
                owner: ChannelOwner::Face(config.scene),
                channel: ChannelRef::derive_channel_id(&name),
                role: ChannelRole::Face,
            };
            let mut slots: Vec<KeySlot> = Vec::with_capacity(keys.len());
            let mut easings: Vec<(Rational, Easing)> = Vec::with_capacity(keys.len());
            for key in keys {
                let time = match rate.time_of(key.tick) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let mut flags = KeyFlags::default();
                if key.tick.subframe().is_zero() {
                    flags = flags.union(KeyFlags::ON_FRAME);
                }
                if key.ease == Easing::Step {
                    flags = flags.union(KeyFlags::STEPPED);
                }
                slots.push(KeySlot {
                    key: KeySlot::derive_id(channel, &time),
                    time,
                    frame: key.tick,
                    origin: KeyOrigin::Authored,
                    flags,
                });
                easings.push((time, key.ease));
            }
            slots.sort_unstable();
            slots.dedup_by(|a, b| a.key == b.key);
            easings.sort_unstable_by_key(|a| a.0);
            easings.dedup_by(|a, b| a.0 == b.0);
            built_rows.push(BuiltRow {
                row: KeyRow { id: channel.row_id(), channel, name, keys: slots },
                easings,
            });
        }
    }

    // Canonical row order: owner, then role, then channel name.
    built_rows.sort_unstable_by(|a, b| {
        (&a.row.channel.owner, a.row.channel.role, &a.row.name).cmp(&(
            &b.row.channel.owner,
            b.row.channel.role,
            &b.row.name,
        ))
    });
    built_rows.dedup_by(|a, b| a.row.id == b.row.id);
    let rows: Vec<KeyRow> = built_rows.iter().map(|b| b.row.clone()).collect();

    // ── Interval blocks (dope-sheet segments between keys + tail hold). ──
    let mut blocks: Vec<IntervalBlock> = Vec::new();
    for built in &built_rows {
        let row = &built.row;
        for pair in row.keys.windows(2) {
            blocks.push(IntervalBlock {
                row: row.id,
                start: pair[0].frame,
                end: pair[1].frame,
                tail: false,
                hold: built.easing_for(&pair[0]) == Easing::Step,
            });
        }
        if let Some(last) = row.keys.last() {
            blocks.push(IntervalBlock {
                row: row.id,
                start: last.frame,
                end: last.frame,
                tail: true,
                hold: built.easing_for(last) == Easing::Step,
            });
        }
    }

    // ── Markers: persisted (Manual/Generated) + derived (Cut/Phase). ──
    let mut markers: Vec<PhaseMarkerView> = Vec::new();
    for marker in scene.timing.markers.values() {
        let origin = match marker.origin {
            anim_project::schema::MarkerOrigin::Manual => MarkerViewOrigin::Manual,
            anim_project::schema::MarkerOrigin::Generated => MarkerViewOrigin::Generated,
        };
        let mut material = marker.id.0.to_le_bytes().to_vec();
        marker.tick.append_canonical(&mut material);
        markers.push(PhaseMarkerView {
            id: derive_marker_id(origin.code(), &material),
            tick: marker.tick,
            origin,
        });
    }
    for cut in scene.markers.iter().filter(|m| m.kind == anim_project::MarkerKind::Cut) {
        let mut material = cut.name.as_bytes().to_vec();
        cut.at.append_canonical(&mut material);
        markers.push(PhaseMarkerView {
            id: derive_marker_id(MarkerViewOrigin::Cut.code(), &material),
            tick: cut.at,
            origin: MarkerViewOrigin::Cut,
        });
    }
    // WP20 leg boundaries, resolved through the SAME function the
    // simulation stage uses (spec §42: the editor never re-bakes and
    // never re-derives phase math with its own copy).
    let library = anim_actions::MechanicLibrary::builtin();
    let instances: Vec<anim_project::schema::MechanicInstance> =
        scene.mechanic_instances.values().cloned().collect();
    let mut active_legs: BTreeMap<anim_core::MechanicInstanceId, Option<ActionPhaseLeg>> =
        scene.mechanic_instances.keys().map(|id| (*id, None)).collect();
    let mut frame = config.start;
    while frame <= config.end {
        let events = anim_actions::resolve_action_phase(
            anim_actions::ActionTick(frame.frame()),
            &instances,
            &library,
        );
        let mut seen: BTreeSet<anim_core::MechanicInstanceId> = BTreeSet::new();
        for event in &events {
            seen.insert(event.instance);
            let previous = active_legs.get(&event.instance).copied().unwrap_or(None);
            if previous.is_some_and(|p| p != event.leg) {
                let mut material = event.instance.0.as_bytes().to_vec();
                append_u8(&mut material, event.leg.canonical_index() as u8);
                frame.append_canonical(&mut material);
                markers.push(PhaseMarkerView {
                    id: derive_marker_id(MarkerViewOrigin::Phase.code(), &material),
                    tick: frame,
                    origin: MarkerViewOrigin::Phase,
                });
            }
            *active_legs.entry(event.instance).or_insert(None) = Some(event.leg);
        }
        // Instances that ended their action release the leg.
        for (id, slot) in active_legs.iter_mut() {
            if !seen.contains(id) {
                *slot = None;
            }
        }
        let next = FramePos::new(frame.frame() + 1, Rational::zero());
        match next {
            Ok(f) => frame = f,
            Err(_) => break,
        }
    }
    markers.sort_unstable();
    markers.dedup();

    // ── Annotations (open/resolved per config). ──
    let annotations: Vec<anim_project::schema::AnnotationId> = scene
        .annotations
        .items
        .values()
        .filter(|a| match a.state {
            anim_project::schema::AnnotationState::Dismissed => {
                !config.hide_dismissed_annotations
            }
            _ => true,
        })
        .map(|a| a.id)
        .collect();

    Ok(std::sync::Arc::new(DopeSheetModel {
        scene: config.scene,
        revision,
        rows,
        blocks,
        markers,
        annotations,
    }))
}
