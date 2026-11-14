//! Shared test helpers for the WP20 action mechanics suites.

#![allow(dead_code)]

use anim_actions::template::MechanicTemplate;
use anim_actions::types::{ActionClip, BakeContext, ClipKey, LoopMode, ParamsMap};
use anim_core::{FrameRate, NodeId, Rational};
use std::collections::BTreeMap;

/// The character node every test drives.
pub fn character() -> NodeId {
    NodeId::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0001)
}

/// The scene every test writes into.
pub fn scene() -> anim_core::SceneId {
    anim_core::SceneId::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0002)
}

/// A looping clip with one channel.
pub fn clip(name: &str, frames: i64, channel: &str) -> ActionClip {
    let duration = Rational::new(frames as i128, 1).expect("valid duration");
    let keys = vec![
        ClipKey { time: Rational::zero(), value: 0.0 },
        ClipKey { time: duration, value: 1.0 },
    ];
    let mut channels = BTreeMap::new();
    channels.insert(channel.to_string(), keys);
    ActionClip {
        name: name.to_string(),
        duration,
        loop_mode: LoopMode::Loop,
        rate: Rational::new(1, 1).expect("valid rate"),
        channels,
    }
}

/// A bake context that satisfies a template's requirements.
pub fn context_for(template: &MechanicTemplate) -> BakeContext {
    let mut context =
        BakeContext::new(character(), FrameRate::new(24, 1).expect("valid rate"));
    for bone in &template.required_bones {
        context.rig.push(bone.name.clone());
        context.current_positions.insert(bone.name.clone(), [0.0, 0.0]);
    }
    for layer in &template.required_layers {
        context.clips.insert(layer.clip.clone(), clip(&layer.clip, 96, "spine.rotation"));
    }
    context
}

/// An empty parameter map.
pub fn params() -> ParamsMap {
    ParamsMap::new()
}
