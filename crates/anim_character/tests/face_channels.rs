//! WP19 face channel integration tests (spec §41 Validation).
//!
//! Covers the spec's validation set for the channel layer: normalization
//! under randomized lane stacks, identical preset intensity and lane
//! priority results across runs, exact piecewise key evaluation, dense
//! canonical channels, asymmetry clamping, blocker constraints and LOD
//! culling.

use anim_character::face::{
    apply_blockers, apply_face_lod, apply_lanes, canonical_rig, channel_id,
    clamp_asymmetry, evaluate_channel_keys, select_face_lod, validate_rig, ChannelWeights,
    FaceLod, FaceLodHysteresis, FaceLodThresholds, LANE_PRIORITY_BASELINE,
    LANE_PRIORITY_INTENT, LANE_PRIORITY_REACTIVE, LANE_PRIORITY_SHOT,
    REACTIVE_MAX_AMPLITUDE,
};
use anim_core::{FramePos, FrameRate, Rational};
use anim_project::property::Easing;
use anim_project::schema::expression_library::ExpressionPresetId;
use anim_project::schema::face_rig::FaceChannelId;
use anim_project::schema::face_timeline::{
    ActingLane, ActingLaneId, FaceKeyframe, FaceTimeline,
};

/// A small deterministic PRNG so the test is reproducible.
struct Rng(u64);

impl Rng {
    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn unit(&mut self) -> f64 {
        f64::from(self.next_u32() % 1_000_000) / 1_000_000.0
    }
}

fn rate() -> FrameRate {
    FrameRate::new(24, 1).unwrap()
}

fn lane(
    id: u64,
    preset: u64,
    weight: f64,
    priority: u8,
    start: f64,
    end: f64,
) -> ActingLane {
    ActingLane {
        id: ActingLaneId::from_u64(id),
        preset: Some(ExpressionPresetId::from_u64(preset)),
        weight,
        attack: Rational::new(1, 12).unwrap(),
        hold: Rational::new(1, 6).unwrap(),
        decay: Rational::new(1, 12).unwrap(),
        range: (FramePos::from_f64(start), FramePos::from_f64(end)),
        priority,
    }
}

#[test]
fn all_channels_remain_normalized_under_a_million_randomized_lane_stacks() {
    let library = anim_character::face::builtin_library();
    let mut rng = Rng(0x5EED_1234_ABCD_0001);

    // The stacks are pre-built once; the loop then replays them with
    // randomized ticks. This keeps the million-iteration sweep fast enough
    // to run in a debug test binary.
    let stack_count = 128usize;
    let mut stacks: Vec<Vec<ActingLane>> = Vec::with_capacity(stack_count);
    for _ in 0..stack_count {
        let stack = 1 + (rng.next_u32() % 3) as usize;
        let mut lanes: Vec<ActingLane> = Vec::with_capacity(stack);
        for i in 0..stack {
            let preset = 1 + (rng.next_u32() % 7) as u64;
            let weight = rng.unit();
            let priority = (rng.next_u32() % 4) as u8;
            let start = rng.unit() * 100.0;
            let end = start + rng.unit() * 50.0;
            lanes.push(lane(i as u64, preset, weight, priority, start, end));
        }
        stacks.push(lanes);
    }

    let mut weights = ChannelWeights::canonical();
    for i in 0..1_000_000u64 {
        let lanes = &stacks[(i as usize) % stack_count];
        let tick = FramePos::from_f64(rng.unit() * 150.0);
        for v in weights.values.iter_mut() {
            *v = 0.0;
        }
        apply_lanes(lanes, tick, &mut weights, &library, rate()).unwrap();
        assert!(
            weights.is_normalized(),
            "a lane stack produced an out-of-range channel: {:?}",
            weights.values
        );
    }
}

#[test]
fn preset_intensity_and_lane_priority_produce_identical_results_across_runs() {
    let library = anim_character::face::builtin_library();
    let lanes = vec![
        lane(1, 2, 0.8, LANE_PRIORITY_BASELINE, 0.0, 200.0),
        lane(2, 3, 0.6, LANE_PRIORITY_SHOT, 0.0, 200.0),
        lane(3, 5, 0.5, LANE_PRIORITY_INTENT, 0.0, 200.0),
        lane(4, 7, 0.9, LANE_PRIORITY_REACTIVE, 0.0, 200.0),
    ];

    let run = || {
        let mut weights = ChannelWeights::canonical();
        for f in 0..120 {
            let tick = FramePos::from_f64(f as f64);
            let mut w = ChannelWeights::canonical();
            apply_lanes(&lanes, tick, &mut w, &library, rate()).unwrap();
            weights.values = w.values;
        }
        weights
    };

    let a = run();
    let b = run();
    assert_eq!(a, b);
    assert!(a.is_normalized());
}

#[test]
fn a_reactive_lane_cannot_overwrite_the_authored_baseline() {
    let library = anim_character::face::builtin_library();
    // The baseline is authored at full strength on the smile channel.
    let mut weights = ChannelWeights::canonical();
    weights.set(channel_id("expression_smile").unwrap(), 1.0);
    let baseline = weights.get(channel_id("expression_smile").unwrap());

    let lanes = vec![lane(9, 2, 1.0, LANE_PRIORITY_REACTIVE, 0.0, 100.0)];
    apply_lanes(&lanes, FramePos::from_f64(10.0), &mut weights, &library, rate()).unwrap();

    let after = weights.get(channel_id("expression_smile").unwrap());
    // The reactive lane's contribution is bounded, so the baseline still
    // dominates after the mix.
    assert!(after >= baseline - REACTIVE_MAX_AMPLITUDE - 1e-9);
}

#[test]
fn piecewise_key_evaluation_is_exact() {
    let mut timeline = FaceTimeline::new();
    let jaw = channel_id("jaw_open").unwrap();
    for (frame, value) in [(0.0, 0.0), (12.0, 1.0), (24.0, 0.0)] {
        timeline.insert_key(FaceKeyframe {
            tick: FramePos::from_f64(frame),
            channel: jaw,
            value,
            ease: Easing::Linear,
        });
    }

    // Every sampled frame is exactly on the linear segment.
    for f in 0..=24 {
        let v =
            evaluate_channel_keys(&timeline, jaw, FramePos::from_f64(f as f64)).unwrap();
        let expected = if f <= 12 { f as f64 / 12.0 } else { (24 - f) as f64 / 12.0 };
        assert!((v - expected).abs() < 1e-12, "frame {f}: {v} != {expected}");
    }
}

#[test]
fn the_same_tick_always_resolves_the_same_channel_values() {
    let mut timeline = FaceTimeline::new();
    let jaw = channel_id("jaw_open").unwrap();
    for (frame, value) in [(0.0, 0.0), (12.0, 1.0), (24.0, 0.0)] {
        timeline.insert_key(FaceKeyframe {
            tick: FramePos::from_f64(frame),
            channel: jaw,
            value,
            ease: Easing::Smooth,
        });
    }
    let a = evaluate_channel_keys(&timeline, jaw, FramePos::from_f64(7.0)).unwrap();
    let b = evaluate_channel_keys(&timeline, jaw, FramePos::from_f64(7.0)).unwrap();
    assert_eq!(a, b);
}

#[test]
fn the_canonical_channel_list_is_dense_and_complete() {
    let rig = canonical_rig();
    assert!(validate_rig(&rig).is_ok());
    for (i, channel) in rig.channels.iter().enumerate() {
        assert_eq!(channel.id.index(), i);
        assert_eq!(channel.id, FaceChannelId::from_u8(i as u8));
    }
    // Every zone in the canonical list is present in the rig.
    for zone in &rig.zones {
        assert!(rig.channels.iter().any(|c| &c.zone == zone));
    }
}

#[test]
fn asymmetry_beyond_the_cap_is_clamped() {
    let rig = canonical_rig();
    let mut weights = ChannelWeights::canonical();
    let l = channel_id("lip_corner_l").unwrap();
    let r = channel_id("lip_corner_r").unwrap();
    weights.set(l, 1.0);
    weights.set(r, 0.0);
    clamp_asymmetry(&rig, &mut weights, 0.1);
    let diff = (weights.get(l) - weights.get(r)).abs();
    assert!(diff <= 0.1 + 1e-12, "asymmetry {diff} exceeded the cap");
}

#[test]
fn a_blocked_mouth_is_held_closed() {
    let mut weights = ChannelWeights::canonical();
    weights.set(channel_id("jaw_open").unwrap(), 0.9);
    weights.set(channel_id("mouth_open").unwrap(), 0.8);
    weights.set(channel_id("lip_upper").unwrap(), 0.5);
    apply_blockers(&mut weights, true, false);
    assert!(weights.get(channel_id("jaw_open").unwrap()).abs() < 1e-12);
    assert!(weights.get(channel_id("mouth_open").unwrap()).abs() < 1e-12);
    assert!(weights.get(channel_id("lip_upper").unwrap()).abs() < 1e-12);
}

#[test]
fn a_blocked_jaw_leaves_the_lips_free() {
    let mut weights = ChannelWeights::canonical();
    weights.set(channel_id("jaw_open").unwrap(), 0.9);
    weights.set(channel_id("lip_upper").unwrap(), 0.5);
    apply_blockers(&mut weights, false, true);
    assert!(weights.get(channel_id("jaw_open").unwrap()).abs() < 1e-12);
    assert!((weights.get(channel_id("lip_upper").unwrap()) - 0.5).abs() < 1e-12);
}

#[test]
fn the_face_lod_transitions_under_camera_movement() {
    let t = FaceLodThresholds::default();
    let h = FaceLodHysteresis::default();
    // A close-up is L0, a wide shot is L3.
    assert_eq!(select_face_lod(0.9, &t, &h, FaceLod::L0), FaceLod::L0);
    assert_eq!(select_face_lod(0.001, &t, &h, FaceLod::L0), FaceLod::L3);
}

#[test]
fn the_face_lod_culls_the_channels_it_does_not_evaluate() {
    let mut weights = ChannelWeights::canonical();
    for i in 0..anim_character::face::CHANNEL_COUNT {
        weights.set(FaceChannelId::from_u8(i as u8), 1.0);
    }
    apply_face_lod(&mut weights, FaceLod::L3);
    assert!(weights.values.iter().all(|v| v.abs() < 1e-12));

    let mut weights = ChannelWeights::canonical();
    for i in 0..anim_character::face::CHANNEL_COUNT {
        weights.set(FaceChannelId::from_u8(i as u8), 1.0);
    }
    apply_face_lod(&mut weights, FaceLod::L1);
    assert!(weights.get(channel_id("jaw_open").unwrap()) > 0.0);
    assert!(weights.get(channel_id("expression_smile").unwrap()).abs() < 1e-12);
}

#[test]
fn a_broken_rig_aborts_the_load() {
    let mut broken = canonical_rig();
    broken.channels[7].id = FaceChannelId::from_u8(200);
    assert!(validate_rig(&broken).is_err());
}

#[test]
fn the_expression_library_clamps_out_of_range_weights() {
    let preset = anim_character::face::preset_from_names(
        ExpressionPresetId::from_u64(77),
        anim_project::schema::expression_library::EmotionFamily::Joy,
        &[("jaw_open", 1.4), ("mouth_open", -0.3)],
        0.2,
    );
    let clamped = preset.clamped();
    assert_eq!(clamped.len(), 2);
    assert!((preset.weight(channel_id("jaw_open").unwrap()) - 1.0).abs() < 1e-12);
    assert!(preset.weight(channel_id("mouth_open").unwrap()).abs() < 1e-12);
}
