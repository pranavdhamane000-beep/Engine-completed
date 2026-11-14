//! Face timeline schema (spec §41,
//! `crates/anim_project/src/schema/face_timeline.rs`).
//!
//! Absolute keyed channel data plus the authored acting lanes. Evaluation
//! reads this data directly — there is no mutable accumulator.

use crate::schema::expression_library::ExpressionPresetId;
use crate::schema::face_rig::FaceChannelId;
use anim_core::{FramePos, Rational};
use serde::{Deserialize, Serialize};

/// Version of the face timeline schema.
pub const FACE_TIMELINE_VERSION: u32 = 1;

/// Identifier of an acting lane.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ActingLaneId(pub u64);

impl ActingLaneId {
    pub const fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// A keyed face channel value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceKeyframe {
    pub tick: FramePos,
    pub channel: FaceChannelId,
    pub value: f64,
    pub ease: crate::property::Easing,
}

/// The face timeline — absolute keyed channel data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceTimeline {
    pub version: u32,
    /// Keyframes in canonical (channel, tick) order.
    pub keys: Vec<FaceKeyframe>,
    /// Authored acting lanes in fixed priority order.
    pub lanes: Vec<ActingLane>,
}

impl Default for FaceTimeline {
    /// A fresh timeline at the CURRENT schema version.
    fn default() -> Self {
        Self::new()
    }
}

impl FaceTimeline {
    /// An empty timeline at the current schema version.
    pub fn new() -> Self {
        Self { version: FACE_TIMELINE_VERSION, keys: Vec::new(), lanes: Vec::new() }
    }

    /// Insert a key, keeping the canonical (channel, tick) order.
    pub fn insert_key(&mut self, key: FaceKeyframe) {
        self.keys.push(key);
        self.keys.sort_by(|a, b| {
            a.channel.0.cmp(&b.channel.0).then(a.tick.to_f64().total_cmp(&b.tick.to_f64()))
        });
    }

    /// Remove every key of a channel.
    pub fn remove_channel(&mut self, channel: FaceChannelId) -> usize {
        let before = self.keys.len();
        self.keys.retain(|k| k.channel != channel);
        before - self.keys.len()
    }

    /// The keys of one channel, in ascending tick order.
    pub fn channel_keys(&self, channel: FaceChannelId) -> Vec<&FaceKeyframe> {
        self.keys.iter().filter(|k| k.channel == channel).collect()
    }

    /// Insert an acting lane, keeping the lanes in ascending priority order
    /// (ties break on the lane id).
    pub fn insert_lane(&mut self, lane: ActingLane) {
        self.lanes.push(lane);
        self.lanes.sort_by(|a, b| a.priority.cmp(&b.priority).then(a.id.0.cmp(&b.id.0)));
    }
}

/// An authored acting lane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActingLane {
    pub id: ActingLaneId,
    pub preset: Option<ExpressionPresetId>,
    pub weight: f64,
    pub attack: Rational,
    pub hold: Rational,
    pub decay: Rational,
    pub range: (FramePos, FramePos),
    pub priority: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::property::Easing;

    #[test]
    fn keys_stay_in_canonical_order() {
        let mut t = FaceTimeline::new();
        t.insert_key(FaceKeyframe {
            tick: FramePos::from_f64(10.0),
            channel: FaceChannelId::from_u8(2),
            value: 0.5,
            ease: Easing::Linear,
        });
        t.insert_key(FaceKeyframe {
            tick: FramePos::from_f64(5.0),
            channel: FaceChannelId::from_u8(1),
            value: 0.5,
            ease: Easing::Linear,
        });
        assert!(t.keys[0].channel.0 < t.keys[1].channel.0);
    }

    #[test]
    fn channel_keys_are_ascending_in_tick() {
        let mut t = FaceTimeline::new();
        for f in [20.0_f64, 10.0, 30.0] {
            t.insert_key(FaceKeyframe {
                tick: FramePos::from_f64(f),
                channel: FaceChannelId::from_u8(0),
                value: 0.5,
                ease: Easing::Linear,
            });
        }
        let keys = t.channel_keys(FaceChannelId::from_u8(0));
        assert_eq!(keys.len(), 3);
        assert!(keys[0].tick.to_f64() < keys[1].tick.to_f64());
        assert!(keys[1].tick.to_f64() < keys[2].tick.to_f64());
    }

    #[test]
    fn removing_a_channel_drops_only_its_keys() {
        let mut t = FaceTimeline::new();
        for c in [0u8, 1, 2] {
            t.insert_key(FaceKeyframe {
                tick: FramePos::from_f64(0.0),
                channel: FaceChannelId::from_u8(c),
                value: 0.5,
                ease: Easing::Linear,
            });
        }
        assert_eq!(t.remove_channel(FaceChannelId::from_u8(1)), 1);
        assert_eq!(t.keys.len(), 2);
    }

    #[test]
    fn lanes_stay_in_ascending_priority_order() {
        let mut t = FaceTimeline::new();
        for (id, prio) in [(3u64, 2u8), (1, 0), (2, 1)] {
            t.insert_lane(ActingLane {
                id: ActingLaneId::from_u64(id),
                preset: None,
                weight: 1.0,
                attack: Rational::new(1, 10).unwrap(),
                hold: Rational::new(1, 10).unwrap(),
                decay: Rational::new(1, 10).unwrap(),
                range: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
                priority: prio,
            });
        }
        assert_eq!(t.lanes[0].priority, 0);
        assert_eq!(t.lanes[1].priority, 1);
        assert_eq!(t.lanes[2].priority, 2);
    }
}
