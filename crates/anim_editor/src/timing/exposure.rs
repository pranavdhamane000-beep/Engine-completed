//! Exposure tools: ones/twos/threes schedules, hold detection and
//! compaction PROPOSALS (spec §43 algorithm "Exposure map" + step 7).
//!
//! Two rules from the spec are load-bearing here:
//!   * converting ones → twos SELECTS authored hold-start poses and
//!     RECORDS the dropped frames — it never blends them away;
//!   * converting twos → ones DOES NOT INVENT final poses. Frames that
//!     have no authored or held pose are reported as needing a generated
//!     key, and generating one requires an explicit animator-approved
//!     command (§43 error handling: "No automatic key insertion may happen
//!     without an explicit command and provenance flag").
//!
//! Nothing in this module mutates the document: proposals are data, and
//! the commands in `anim_commands::commands::timing` apply them.

use super::error::{TimingError, TimingResult};
use super::model::{KeyFlags, KeyRow, KeySlot};
use anim_core::{FramePos, Rational, SceneId};
use anim_project::property::PropertyValue;
use anim_project::schema::timing::{DrawableGroupId, ExposureMapData};
use anim_project::ProjectDocument;
use anim_project::StableId;

/// Frames shown per output tick (spec: ones / twos / threes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cadence {
    Ones = 1,
    Twos = 2,
    Threes = 3,
}

impl Cadence {
    pub fn from_u8(value: u8) -> TimingResult<Self> {
        match value {
            1 => Ok(Self::Ones),
            2 => Ok(Self::Twos),
            3 => Ok(Self::Threes),
            other => Err(TimingError::Validation(format!(
                "cadence must be 1, 2 or 3 frames per exposure, found {other}"
            ))),
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ones => "ones",
            Self::Twos => "twos",
            Self::Threes => "threes",
        }
    }
}

/// The displayed source of one output frame: the latest key at or before
/// the frame (WP04 hold semantics), or None before the first key.
pub fn displayed_source(row: &KeyRow, frame: FramePos) -> Option<&KeySlot> {
    row.keys.iter().filter(|slot| slot.frame <= frame).max_by(|a, b| a.time.cmp(&b.time))
}

/// A run of frames showing one held pose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldRun {
    pub key: StableId,
    pub start: FramePos,
    /// Inclusive.
    pub end: FramePos,
    pub frames: i64,
}

/// Detect held exposures in a row: every STEPPED key holds until the next
/// key's frame. Interpolated segments are NOT holds.
pub fn detect_holds(row: &KeyRow) -> Vec<HoldRun> {
    let mut runs = Vec::new();
    for (index, slot) in row.keys.iter().enumerate() {
        if !slot.flags.contains(KeyFlags::STEPPED) {
            continue;
        }
        let start = if slot.frame.subframe().is_zero() {
            slot.frame
        } else {
            // A subframe key first displays on the next whole frame.
            match FramePos::new(slot.frame.frame() + 1, Rational::zero()) {
                Ok(f) => f,
                Err(_) => continue,
            }
        };
        let end = match row.keys.get(index + 1) {
            Some(next) => {
                let next_start = if next.frame.subframe().is_zero() {
                    next.frame
                } else {
                    match FramePos::new(next.frame.frame() + 1, Rational::zero()) {
                        Ok(f) => f,
                        Err(_) => next.frame,
                    }
                };
                // The hold covers frames up to (but excluding) the next
                // exposure change.
                match FramePos::new(next_start.frame() - 1, Rational::zero()) {
                    Ok(f) => f,
                    Err(_) => start,
                }
            }
            None => start,
        };
        if end < start {
            continue;
        }
        runs.push(HoldRun {
            key: slot.key,
            start,
            end,
            frames: end.frame() - start.frame() + 1,
        });
    }
    runs
}

/// One key a compaction proposal wants to delete.
#[derive(Debug, Clone, PartialEq)]
pub struct RedundantKey {
    pub time: Rational,
    pub frame: FramePos,
    /// The value it duplicates.
    pub duplicate_of: PropertyValue,
}

/// Propose compaction of duplicate-value keys in `[start, end)` (spec §43
/// step 7: hold DETECTION and compaction PROPOSALS — the animator decides).
///
/// A key is redundant when it repeats its predecessor's value exactly; the
/// first key of a track is never redundant.
pub fn detect_redundant_holds(
    document: &ProjectDocument,
    scene: SceneId,
    node: anim_core::NodeId,
    property: &str,
    start: Rational,
    end: Rational,
) -> TimingResult<Vec<RedundantKey>> {
    if end <= start {
        return Err(TimingError::Validation(format!(
            "detect_redundant_holds: end {end} must be after start {start}"
        )));
    }
    let rate = frame_rate(document)?;
    let track = document
        .scenes
        .get(&scene)
        .and_then(|s| s.nodes.get(&node))
        .and_then(|n| n.properties.get(property))
        .cloned()
        .unwrap_or_default();
    let mut proposals = Vec::new();
    for index in 1..track.keys.len() {
        let key = &track.keys[index];
        if key.time < start || key.time >= end {
            continue;
        }
        if track.keys[index - 1].value == key.value {
            let frame = rate
                .frame_containing(key.time)
                .map_err(|e| TimingError::Validation(format!("frame_containing: {e}")))?;
            proposals.push(RedundantKey {
                time: key.time,
                frame,
                duplicate_of: track.keys[index - 1].value.clone(),
            });
        }
    }
    Ok(proposals)
}

fn frame_rate(document: &ProjectDocument) -> TimingResult<anim_core::FrameRate> {
    anim_core::FrameRate::new(document.frame_rate.num, document.frame_rate.den)
        .map_err(|e| TimingError::Validation(format!("frame rate: {e}")))
}

/// The result of an exposure conversion, including what it dropped and
/// what it would need generated.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversionReport {
    pub map: ExposureMapData,
    pub from: Cadence,
    pub to: Cadence,
    /// Change frames that stopped being exposures (ones → twos).
    pub dropped: Vec<FramePos>,
    /// Frames that have NO authored or held pose and would need a
    /// generated key (twos → ones). Never invented here.
    pub needs_generated_key: Vec<FramePos>,
    /// True when the animator must approve generated keys before the
    /// schedule is complete.
    pub requires_animator_approval: bool,
}

/// Convert a row's display schedule to a coarser cadence by selecting
/// authored hold-start poses (spec §43 "Convert ones to twos by selecting
/// authored hold-start poses and recording dropped frames").
pub fn to_cadence(
    row: &KeyRow,
    base: FramePos,
    end: FramePos,
    to: Cadence,
) -> TimingResult<ConversionReport> {
    if end < base {
        return Err(TimingError::Validation(format!(
            "to_cadence: end {} before base {}",
            end.frame(),
            base.frame()
        )));
    }
    let from = Cadence::Ones;
    // Frames where the row's exposed source changes.
    let mut changes: Vec<FramePos> = Vec::new();
    let mut frame = base;
    loop {
        if let Some(slot) = displayed_source(row, frame) {
            let change_frame = display_start(slot);
            if change_frame == Some(frame) {
                changes.push(frame);
            }
        }
        if frame >= end {
            break;
        }
        frame = FramePos::new(frame.frame() + 1, Rational::zero())
            .map_err(|e| TimingError::Validation(format!("frame step: {e}")))?;
    }
    // Keep every `to`-th frame from the base; a change frame that is not
    // kept becomes a dropped frame.
    let mut source_ticks: Vec<FramePos> = Vec::new();
    let mut dropped: Vec<FramePos> = Vec::new();
    let mut frame = base;
    loop {
        let is_change = changes.contains(&frame);
        let on_grid = (frame.frame() - base.frame()) % (to.as_u8() as i64) == 0;
        if on_grid
            && (is_change || source_ticks.is_empty())
            && displayed_source(row, frame).is_some()
        {
            source_ticks.push(frame);
        } else if is_change {
            dropped.push(frame);
        }
        if frame >= end {
            break;
        }
        frame = FramePos::new(frame.frame() + 1, Rational::zero())
            .map_err(|e| TimingError::Validation(format!("frame step: {e}")))?;
    }
    let map = ExposureMapData {
        group: DrawableGroupId(match row.channel.owner {
            super::model::ChannelOwner::Node(node) => node,
            super::model::ChannelOwner::Face(owner) => {
                return Err(TimingError::Validation(format!(
                    "to_cadence: face-owned row '{}' has no drawable group (owner scene {owner})",
                    row.name
                )));
            }
        }),
        base,
        displayed_per_output: to.as_u8(),
        source_ticks,
        overrides: Vec::new(),
    };
    map.validate().map_err(|e| TimingError::Validation(format!("to_cadence: {e}")))?;
    Ok(ConversionReport {
        map,
        from,
        to,
        dropped,
        needs_generated_key: Vec::new(),
        requires_animator_approval: false,
    })
}

/// Expand a coarser schedule back to ones. Frames whose pose is neither
/// authored on the frame nor held there are reported as needing a
/// generated key — the conversion NEVER creates them.
pub fn back_to_ones(
    row: &KeyRow,
    map: &ExposureMapData,
    end: FramePos,
) -> TimingResult<ConversionReport> {
    let from = Cadence::from_u8(map.displayed_per_output)?;
    let to = Cadence::Ones;
    let mut source_ticks: Vec<FramePos> = Vec::new();
    let mut needs_generated_key: Vec<FramePos> = Vec::new();
    let mut frame = map.base;
    while frame <= end {
        match displayed_source(row, frame) {
            None => {
                // Nothing has started yet: no pose exists to show.
                needs_generated_key.push(frame);
            }
            Some(slot) => {
                let authored_here = display_start(slot) == Some(frame);
                let held = slot.flags.contains(KeyFlags::STEPPED);
                if authored_here || held {
                    source_ticks.push(frame);
                } else {
                    // The pose at this frame is an interpolation the
                    // animator has not authored. Approving it is an
                    // explicit PlaceKey command.
                    needs_generated_key.push(frame);
                }
            }
        }
        frame = match FramePos::new(frame.frame() + 1, Rational::zero()) {
            Ok(f) => f,
            Err(_) => break,
        };
    }
    let expanded = ExposureMapData {
        group: map.group,
        base: map.base,
        displayed_per_output: to.as_u8(),
        source_ticks,
        overrides: Vec::new(),
    };
    expanded
        .validate()
        .map_err(|e| TimingError::Validation(format!("back_to_ones: {e}")))?;
    let requires_animator_approval = !needs_generated_key.is_empty();
    Ok(ConversionReport {
        map: expanded,
        from,
        to,
        dropped: Vec::new(),
        needs_generated_key,
        requires_animator_approval,
    })
}

/// The first whole output frame a key is displayed on.
fn display_start(slot: &KeySlot) -> Option<FramePos> {
    if slot.frame.subframe().is_zero() {
        Some(slot.frame)
    } else {
        FramePos::new(slot.frame.frame() + 1, Rational::zero()).ok()
    }
}
