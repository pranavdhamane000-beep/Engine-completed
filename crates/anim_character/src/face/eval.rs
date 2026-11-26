//! Face evaluation: key evaluation, lane mixing and the per-tick solve
//! (spec §41, `crates/anim_character/src/face/eval.rs`).
//!
//! Face evaluation uses ABSOLUTE project/timeline data, not mutable
//! accumulators. The only stream position in the whole face system is the
//! blink draw count, and it is checkpointed.

use crate::face::blink::{advance_blink, BlinkProfile, BlinkState};
use crate::face::channels::{channel_id, ChannelWeights};
use crate::face::envelope::{frame_rational, lane_envelope};
use crate::face::error::{FaceError, FaceResult};
use crate::face::gaze::{eval_gaze, GazeFixation, GazeState, HeadLookRequest};
use crate::face::presets::{apply_preset, resolve_preset};
use crate::face::rig::{clamp_asymmetry, validate_rig};
use crate::face::visemes::viseme_to_channels;
use anim_core::{FramePos, FrameRate};
use anim_project::property::Easing;
use anim_project::schema::dialogue::{VisemeCue, VisemeId};
use anim_project::schema::expression_library::{ExpressionLibrary, ExpressionPresetId};
use anim_project::schema::face_rig::{FaceChannelId, FaceRig};
use anim_project::schema::face_timeline::{ActingLane, ActingLaneId, FaceTimeline};
use glam::DVec3;

/// The fixed lane priority order (spec §41 Channel mixing).
///
/// Baseline < Shot < Intent < Reactive.
pub const LANE_PRIORITY_BASELINE: u8 = 0;
/// The shot lane priority.
pub const LANE_PRIORITY_SHOT: u8 = 1;
/// The intent lane priority.
pub const LANE_PRIORITY_INTENT: u8 = 2;
/// The reactive lane priority.
pub const LANE_PRIORITY_REACTIVE: u8 = 3;

/// The maximum amplitude a reactive lane may contribute.
///
/// A bounded amplitude means an automatic/layered system cannot overwrite
/// the authored baseline without explicit control.
pub const REACTIVE_MAX_AMPLITUDE: f64 = 0.35;

/// The default asymmetry cap applied when a preset does not set one.
pub const DEFAULT_ASYMMETRY_CAP: f64 = 0.25;

/// The report of a lane mix (spec §41 Interfaces).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LaneMixReport {
    /// The lanes that contributed, in mixing order.
    pub lanes_applied: Vec<ActingLaneId>,
    /// The envelope value of each applied lane.
    pub envelopes: Vec<(ActingLaneId, f64)>,
    /// The channels whose accumulated value had to be clamped.
    pub clamped_channels: Vec<FaceChannelId>,
    /// Whether a reactive lane was bounded.
    pub reactive_bounded: bool,
}

/// The context the face solver needs (spec §41 Internal logic).
#[derive(Debug, Clone)]
pub struct FaceContext {
    /// The project frame rate.
    pub rate: FrameRate,
    /// The character the face belongs to (keys the blink stream).
    pub character_id: u64,
    /// The head's forward direction in world space.
    pub head_forward: DVec3,
    /// The head's angular velocity in radians per frame.
    pub head_angular_velocity: DVec3,
    /// The head pivot in world space.
    pub head_pivot_world: DVec3,
    /// The current gaze target in world space.
    pub gaze_target_world: DVec3,
    /// Authored frames the eyes lead the head by.
    pub gaze_lead_frames: u32,
    /// The interpupillary distance, in millimetres.
    pub ipd_mm: f64,
    /// The screen height of the face in normalized units (WP15).
    pub screen_height: f64,
    /// Whether the shot is a close-up (WP15).
    pub shot_is_close_up: bool,
    /// Whether a hand or prop blocks the mouth (WP18/WP13).
    pub mouth_blocked: bool,
    /// Whether a prop blocks the jaw (WP13).
    pub jaw_blocked: bool,
    /// A global amplitude multiplier.
    pub amplitude: f64,
    /// The authored blink profile.
    pub blink_profile: BlinkProfile,
    /// The authored gaze fixations.
    pub fixations: Vec<GazeFixation>,
    /// The angular distance beyond which a head-look request is emitted.
    pub head_look_threshold_rad: f64,
    /// The camera side (0 = left, 1 = right) used for the cel key.
    pub camera_side: u8,
    /// The saved viseme cue list.
    pub viseme_cues: Vec<VisemeCue>,
    /// The expression library.
    pub library: ExpressionLibrary,
    /// The baseline expression preset applied before the lanes mix.
    pub baseline_preset: Option<ExpressionPresetId>,
    /// The intensity of the baseline expression, 0..1.
    pub baseline_intensity: f64,
    /// The face cel library.
    pub cel_library: anim_project::schema::face_override::FaceCelLibrary,
}

impl Default for FaceContext {
    fn default() -> Self {
        Self {
            rate: FrameRate::new(24, 1).unwrap_or(FrameRate { num: 24, den: 1 }),
            character_id: 0,
            head_forward: DVec3::Z,
            head_angular_velocity: DVec3::ZERO,
            head_pivot_world: DVec3::ZERO,
            gaze_target_world: DVec3::Z,
            gaze_lead_frames: 0,
            ipd_mm: crate::face::gaze::DEFAULT_IPD_MM,
            screen_height: 1.0,
            shot_is_close_up: true,
            mouth_blocked: false,
            jaw_blocked: false,
            amplitude: 1.0,
            blink_profile: BlinkProfile::default(),
            fixations: Vec::new(),
            head_look_threshold_rad: 0.35,
            camera_side: 0,
            viseme_cues: Vec::new(),
            library: ExpressionLibrary::new(),
            baseline_preset: None,
            baseline_intensity: 1.0,
            cel_library: anim_project::schema::face_override::FaceCelLibrary::new(),
        }
    }
}

/// Evaluate the keyed value of one channel at a tick.
///
/// Before the first key the first key's value is held; after the last key
/// the last key's value is held. The interpolation fraction is computed with
/// exact rational interval math.
pub fn evaluate_channel_keys(
    timeline: &FaceTimeline,
    channel: FaceChannelId,
    at: FramePos,
) -> Option<f64> {
    let keys = timeline.channel_keys(channel);
    if keys.is_empty() {
        return None;
    }
    let first = keys[0];
    let t = frame_rational(&at);
    let first_t = frame_rational(&first.tick);
    if t < first_t {
        return Some(first.value);
    }
    let last = keys[keys.len() - 1];
    let last_t = frame_rational(&last.tick);
    if t >= last_t {
        return Some(last.value);
    }

    // Find the interval containing the tick.
    let mut index = 0;
    while index + 1 < keys.len() {
        let a = frame_rational(&keys[index].tick);
        let b = frame_rational(&keys[index + 1].tick);
        if t >= a && t < b {
            break;
        }
        index += 1;
    }
    let k0 = keys[index];
    let k1 = keys.get(index + 1)?;
    let a = frame_rational(&k0.tick);
    let b = frame_rational(&k1.tick);
    let span = b.checked_sub(a).ok()?;
    if span.is_zero() {
        return Some(k0.value);
    }
    let elapsed = t.checked_sub(a).ok()?;
    let u = elapsed.checked_div(span).ok()?.to_f64().clamp(0.0, 1.0);
    Some(interpolate(k0.value, k1.value, u, k0.ease))
}

/// Interpolate between two keyed values.
fn interpolate(v0: f64, v1: f64, u: f64, ease: Easing) -> f64 {
    match ease {
        Easing::Step => v0,
        Easing::Linear => v0 + (v1 - v0) * u,
        Easing::Smooth => {
            let p = u * u * (3.0 - 2.0 * u);
            v0 + (v1 - v0) * p
        }
    }
}

/// Mix the acting lanes into a weight vector (spec §41 Interfaces).
///
/// Lanes are mixed in the fixed priority order
/// `Baseline < Shot < Intent < Reactive`. Each lane contributes
/// `lane_weight * envelope(t) * preset_channel`; the sum is clamped in
/// canonical channel order.
pub fn apply_lanes(
    lanes: &[ActingLane],
    tick: FramePos,
    weights: &mut ChannelWeights,
    library: &ExpressionLibrary,
    rate: FrameRate,
) -> FaceResult<LaneMixReport> {
    let mut report = LaneMixReport::default();

    // The lanes are mixed in ascending priority order.
    let mut ordered: Vec<&ActingLane> = lanes.iter().collect();
    ordered.sort_by(|a, b| a.priority.cmp(&b.priority).then(a.id.0.cmp(&b.id.0)));

    // The contribution of every lane, accumulated per channel.
    let mut contributions: Vec<(FaceChannelId, f64)> = Vec::new();

    for lane in ordered {
        let envelope = lane_envelope(lane, tick, rate);
        if envelope <= 0.0 {
            continue;
        }
        let mut scale = lane.weight.clamp(0.0, 1.0) * envelope;
        if lane.priority >= LANE_PRIORITY_REACTIVE {
            // Reactive lanes have a bounded amplitude.
            if scale > REACTIVE_MAX_AMPLITUDE {
                scale = REACTIVE_MAX_AMPLITUDE;
                report.reactive_bounded = true;
            }
        }
        if scale <= 0.0 {
            continue;
        }

        let Some(preset_id) = lane.preset else {
            // A lane without a preset carries no expression contribution.
            continue;
        };
        let preset = resolve_preset(library, preset_id)?;
        for (channel, value) in crate::face::presets::preset_contribution(preset, 1.0) {
            let contribution = value * scale;
            match contributions.iter_mut().find(|(c, _)| *c == channel) {
                Some(slot) => slot.1 += contribution,
                None => contributions.push((channel, contribution)),
            }
        }
        report.lanes_applied.push(lane.id);
        report.envelopes.push((lane.id, envelope));
    }

    // Sum in canonical channel order, then clamp.
    contributions.sort_by_key(|(c, _)| c.0);
    for (channel, value) in contributions {
        weights.add(channel, value);
    }
    report.clamped_channels = weights.clamp_all();
    Ok(report)
}

/// The asymmetry cap of the lane presets, if any.
fn lane_asymmetry_cap(lanes: &[ActingLane], library: &ExpressionLibrary) -> f64 {
    let mut cap = DEFAULT_ASYMMETRY_CAP;
    for lane in lanes {
        if let Some(id) = lane.preset {
            if let Ok(preset) = resolve_preset(library, id) {
                cap = cap.min(preset.asymmetry_cap.clamp(0.0, 1.0));
            }
        }
    }
    cap
}

/// The eye/gaze channel ids used by the solver.
fn gaze_channels() -> (FaceChannelId, FaceChannelId, FaceChannelId) {
    (
        channel_id("gaze_x").unwrap_or(FaceChannelId::from_u8(0)),
        channel_id("gaze_y").unwrap_or(FaceChannelId::from_u8(0)),
        channel_id("convergence").unwrap_or(FaceChannelId::from_u8(0)),
    )
}

/// The eyelid channel ids used by the blink.
fn eyelid_channels() -> (FaceChannelId, FaceChannelId, FaceChannelId, FaceChannelId) {
    (
        channel_id("eyelid_upper_l").unwrap_or(FaceChannelId::from_u8(0)),
        channel_id("eyelid_upper_r").unwrap_or(FaceChannelId::from_u8(0)),
        channel_id("eye_blink_l").unwrap_or(FaceChannelId::from_u8(0)),
        channel_id("eye_blink_r").unwrap_or(FaceChannelId::from_u8(0)),
    )
}

/// The mouth/jaw channels blocked by a hand or prop.
fn mouth_channels() -> Vec<FaceChannelId> {
    ["jaw_open", "jaw_forward", "mouth_close", "mouth_open", "mouth_wide", "mouth_round"]
        .iter()
        .filter_map(|n| channel_id(n))
        .collect()
}

/// The lip channels blocked by a hand or prop.
fn lip_channels() -> Vec<FaceChannelId> {
    ["lip_upper", "lip_lower", "lip_corner_l", "lip_corner_r", "lip_press"]
        .iter()
        .filter_map(|n| channel_id(n))
        .collect()
}

/// Apply the hand and prop blocker constraints (spec §41 Internal logic).
///
/// A blocked mouth is held closed; a blocked jaw is held shut. The channels
/// are zeroed, never scaled — a blocker is a hard constraint.
pub fn apply_blockers(
    weights: &mut ChannelWeights,
    mouth_blocked: bool,
    jaw_blocked: bool,
) -> Vec<FaceChannelId> {
    let mut blocked = Vec::new();
    if jaw_blocked {
        for c in ["jaw_open", "jaw_forward"].iter().filter_map(|n| channel_id(n)) {
            weights.set(c, 0.0);
            blocked.push(c);
        }
    }
    if mouth_blocked {
        for c in mouth_channels().into_iter().chain(lip_channels()) {
            weights.set(c, 0.0);
            blocked.push(c);
        }
    }
    blocked
}

/// The head-look request produced by a gaze evaluation.
pub struct GazeOutcome {
    pub state: GazeState,
    pub request: Option<HeadLookRequest>,
}

impl FaceContext {
    /// Build a solver context from the SAVED face data.
    ///
    /// This is the bridge between the command layer and the solver: the
    /// document is the single source of truth, so the context is derived
    /// from it rather than assembled separately.
    pub fn from_face_data(data: &anim_project::schema::face_data::FaceData) -> Self {
        // The viseme cue list is flattened from the dialogue script.
        let mut viseme_cues: Vec<anim_project::schema::dialogue::VisemeCue> = Vec::new();
        for line in &data.dialogue.lines {
            viseme_cues.extend(line.cues.iter().cloned());
        }
        Self {
            library: data.expressions.clone(),
            baseline_preset: data.baseline_preset,
            baseline_intensity: data.baseline_intensity,
            amplitude: data.amplitude,
            blink_profile: data.blink_profile,
            fixations: data.fixations.clone(),
            viseme_cues,
            cel_library: data.cels.clone(),
            ..Self::default()
        }
    }
}

/// Evaluate the face at a tick (spec §41 Interfaces).
///
/// The evaluation order is fixed:
/// baseline and key channels → expression presets → lane mixing → blink and
/// gaze → viseme/dialogue → blockers → clamp → head-look request → LOD →
/// cel override.
pub fn eval_face(
    tick: FramePos,
    timeline: &FaceTimeline,
    rig: &FaceRig,
    context: &FaceContext,
    state: &mut crate::face::FaceSolverState,
) -> FaceResult<crate::face::FaceSolution> {
    let performance = evaluate_performance(tick, timeline, rig, context, &state.blink)?;
    Ok(performance.publish(context, state))
}

/// The solved channels and shared stream before view-specific LOD and cel selection.
#[derive(Debug)]
pub(super) struct FacePerformance {
    tick: FramePos,
    weights: ChannelWeights,
    blink: BlinkState,
    blink_amount: f64,
    gaze: GazeState,
    viseme: Option<VisemeId>,
    diagnostics: crate::face::FaceDiagnostics,
}

pub(super) fn evaluate_performance(
    tick: FramePos,
    timeline: &FaceTimeline,
    rig: &FaceRig,
    context: &FaceContext,
    previous_blink: &BlinkState,
) -> FaceResult<FacePerformance> {
    validate_rig(rig)?;

    let mut weights = ChannelWeights::new(rig.len());

    // 1. Baseline and key channels.
    for channel in &rig.channels {
        if let Some(value) = evaluate_channel_keys(timeline, channel.id, tick) {
            weights.set(channel.id, value);
        }
    }

    // 2. The baseline expression preset (applied before the lanes mix).
    let mut baseline_clamped = Vec::new();
    if let Some(preset_id) = context.baseline_preset {
        let preset = resolve_preset(&context.library, preset_id)?;
        baseline_clamped = apply_preset(preset, context.baseline_intensity, &mut weights);
    }

    // 3. The acting lanes mix in the fixed lane priority order.
    let report =
        apply_lanes(&timeline.lanes, tick, &mut weights, &context.library, context.rate)?;

    // 4. Blink contribution.
    let mut blink = previous_blink.clone();
    advance_blink(&mut blink, context.character_id, &context.blink_profile, tick);
    let blink_amount = blink.active.as_ref().map(|b| b.amount_at(tick)).unwrap_or(0.0);
    let (lid_l, lid_r, blink_l, blink_r) = eyelid_channels();
    weights.add(lid_l, blink_amount);
    weights.add(lid_r, blink_amount);
    weights.add(blink_l, blink_amount);
    weights.add(blink_r, blink_amount);

    // 5. Gaze contribution.
    let (gaze_state, head_look) = eval_gaze(
        &context.fixations,
        tick,
        context.head_forward,
        context.head_angular_velocity,
        context.gaze_lead_frames,
        context.ipd_mm,
        context.head_pivot_world,
        context.gaze_target_world,
        context.head_look_threshold_rad,
    );
    let (gaze_x, gaze_y, convergence) = gaze_channels();
    if let Some(saccade) = gaze_state.saccade.as_ref() {
        let angles = saccade.angles_at(tick);
        weights.set(
            gaze_x,
            ((angles.x / crate::face::gaze::MAX_EYE_YAW) * 0.5 + 0.5).clamp(0.0, 1.0),
        );
        weights.set(
            gaze_y,
            ((angles.y / crate::face::gaze::MAX_EYE_PITCH) * 0.5 + 0.5).clamp(0.0, 1.0),
        );
    }
    if gaze_state.convergence_mm > 0.0 && gaze_state.convergence_mm.is_finite() {
        // A convergence of 0 means "no vergence"; a large value means far.
        let normalized = (1.0 - (gaze_state.convergence_mm / 1000.0)).clamp(0.0, 1.0);
        weights.set(convergence, normalized);
    }

    // 6. Viseme / dialogue channels.
    let viseme = viseme_to_channels(&context.viseme_cues, tick, &mut weights)?;

    // 7. Hand and prop blocker constraints.
    let blocked = apply_blockers(&mut weights, context.mouth_blocked, context.jaw_blocked);

    // 8. Clamp asymmetry and channel ranges.
    let cap = lane_asymmetry_cap(&timeline.lanes, &context.library);
    let asymmetry_adjusted = clamp_asymmetry(rig, &mut weights, cap);
    let mut clamped = weights.clamp_all();
    clamped.extend(blocked);
    clamped.extend(asymmetry_adjusted);
    clamped.extend(baseline_clamped);
    clamped.sort_by_key(|c| c.0);
    clamped.dedup();

    // The global amplitude scales the whole face.
    let amplitude =
        if context.amplitude.is_finite() { context.amplitude.clamp(0.0, 1.0) } else { 1.0 };
    for value in weights.values.iter_mut() {
        *value = (*value * amplitude).clamp(0.0, 1.0);
    }

    if !weights.is_finite() {
        return Err(FaceError::non_finite("face weights"));
    }

    let mut diagnostics = crate::face::FaceDiagnostics {
        clamped_channels: clamped,
        lanes_applied: report.lanes_applied,
        reactive_bounded: report.reactive_bounded,
        head_look,
        ..Default::default()
    };
    if report.reactive_bounded {
        diagnostics.warnings.push("reactive lane amplitude was bounded".into());
    }
    Ok(FacePerformance {
        tick,
        weights,
        blink,
        blink_amount,
        gaze: gaze_state,
        viseme,
        diagnostics,
    })
}

impl FacePerformance {
    pub(super) fn publish(
        &self,
        context: &FaceContext,
        state: &mut crate::face::FaceSolverState,
    ) -> crate::face::FaceSolution {
        let solution =
            self.for_view(context, context.screen_height, context.camera_side, state.lod);
        state.blink.clone_from(&solution.blink);
        state.gaze.clone_from(&solution.gaze);
        state.lod = solution.lod;
        solution
    }

    pub(super) fn for_view(
        &self,
        context: &FaceContext,
        screen_height: f64,
        camera_side: u8,
        previous_lod: crate::face::FaceLod,
    ) -> crate::face::FaceSolution {
        let lod = crate::face::select_face_lod(
            screen_height,
            &crate::face::FaceLodThresholds::default(),
            &crate::face::FaceLodHysteresis::default(),
            previous_lod,
        );
        let mut weights = self.weights.clone();
        crate::face::apply_face_lod(&mut weights, lod);

        let key = crate::face::build_cel_key(
            &weights,
            self.viseme,
            camera_side,
            self.blink_amount,
        );
        let selection = crate::face::select_face_cel(&key, &context.cel_library);
        let (override_key, cel_fallback) = match selection {
            Ok(sel) => (Some(sel.key), sel.fallback),
            Err(_) => (None, false),
        };
        let mut diagnostics = self.diagnostics.clone();
        diagnostics.cel_fallback = cel_fallback;
        if cel_fallback {
            diagnostics.warnings.push("nearest cel fallback was used".into());
        }
        crate::face::FaceSolution {
            tick: self.tick,
            weights,
            blink: self.blink.clone(),
            gaze: self.gaze.clone(),
            viseme: self.viseme,
            lod,
            override_key,
            solved_key: key,
            diagnostics,
        }
    }
}

/// The viseme of a solution (helper for tooling).
pub fn solution_viseme(solution: &crate::face::FaceSolution) -> Option<VisemeId> {
    solution.viseme
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::expression_library::ExpressionPresetId;
    use anim_project::schema::face_rig::FaceZone;
    use anim_project::schema::face_timeline::FaceKeyframe;

    fn timeline_with_keys() -> FaceTimeline {
        let mut t = FaceTimeline::new();
        for (f, v) in [(0.0, 0.0), (10.0, 1.0), (20.0, 0.0)] {
            t.insert_key(FaceKeyframe {
                tick: FramePos::from_f64(f),
                channel: channel_id("jaw_open").unwrap(),
                value: v,
                ease: Easing::Linear,
            });
        }
        t
    }

    fn rig() -> FaceRig {
        crate::face::rig::canonical_rig()
    }

    #[test]
    fn keys_interpolate_linearly() {
        let t = timeline_with_keys();
        let ch = channel_id("jaw_open").unwrap();
        assert!(
            evaluate_channel_keys(&t, ch, FramePos::from_f64(0.0)).unwrap().abs() < 1e-12
        );
        assert!(
            (evaluate_channel_keys(&t, ch, FramePos::from_f64(5.0)).unwrap() - 0.5).abs()
                < 1e-12
        );
        assert!(
            (evaluate_channel_keys(&t, ch, FramePos::from_f64(10.0)).unwrap() - 1.0).abs()
                < 1e-12
        );
        assert!(
            (evaluate_channel_keys(&t, ch, FramePos::from_f64(15.0)).unwrap() - 0.5).abs()
                < 1e-12
        );
    }

    #[test]
    fn keys_hold_before_and_after_the_range() {
        let t = timeline_with_keys();
        let ch = channel_id("jaw_open").unwrap();
        assert!(
            evaluate_channel_keys(&t, ch, FramePos::from_f64(-5.0)).unwrap().abs() < 1e-12
        );
        assert!(
            evaluate_channel_keys(&t, ch, FramePos::from_f64(30.0)).unwrap().abs() < 1e-12
        );
    }

    #[test]
    fn an_empty_channel_has_no_value() {
        let t = FaceTimeline::new();
        assert!(evaluate_channel_keys(
            &t,
            channel_id("jaw_open").unwrap(),
            FramePos::from_f64(0.0)
        )
        .is_none());
    }

    #[test]
    fn step_easing_holds_the_previous_value() {
        let mut t = FaceTimeline::new();
        for (f, v) in [(0.0, 0.0), (10.0, 1.0)] {
            t.insert_key(FaceKeyframe {
                tick: FramePos::from_f64(f),
                channel: channel_id("jaw_open").unwrap(),
                value: v,
                ease: Easing::Step,
            });
        }
        let ch = channel_id("jaw_open").unwrap();
        assert!(
            evaluate_channel_keys(&t, ch, FramePos::from_f64(5.0)).unwrap().abs() < 1e-12
        );
    }

    #[test]
    fn lanes_mix_in_priority_order() {
        let library = crate::face::presets::builtin_library();
        let mut weights = ChannelWeights::canonical();
        let lane = ActingLane {
            id: ActingLaneId::from_u64(1),
            preset: Some(ExpressionPresetId::from_u64(2)),
            weight: 1.0,
            attack: anim_core::Rational::new(0, 1).unwrap(),
            hold: anim_core::Rational::new(1, 1).unwrap(),
            decay: anim_core::Rational::new(0, 1).unwrap(),
            range: (FramePos::from_f64(0.0), FramePos::from_f64(100.0)),
            priority: LANE_PRIORITY_INTENT,
        };
        let report = apply_lanes(
            &[lane],
            FramePos::from_f64(10.0),
            &mut weights,
            &library,
            FrameRate::new(24, 1).unwrap(),
        )
        .unwrap();
        assert_eq!(report.lanes_applied.len(), 1);
        assert!(weights.get(channel_id("expression_smile").unwrap()) > 0.0);
    }

    #[test]
    fn reactive_lanes_are_bounded() {
        let library = crate::face::presets::builtin_library();
        let mut weights = ChannelWeights::canonical();
        let lane = ActingLane {
            id: ActingLaneId::from_u64(1),
            preset: Some(ExpressionPresetId::from_u64(2)),
            weight: 1.0,
            attack: anim_core::Rational::new(0, 1).unwrap(),
            hold: anim_core::Rational::new(1, 1).unwrap(),
            decay: anim_core::Rational::new(0, 1).unwrap(),
            range: (FramePos::from_f64(0.0), FramePos::from_f64(100.0)),
            priority: LANE_PRIORITY_REACTIVE,
        };
        let report = apply_lanes(
            &[lane],
            FramePos::from_f64(10.0),
            &mut weights,
            &library,
            FrameRate::new(24, 1).unwrap(),
        )
        .unwrap();
        assert!(report.reactive_bounded);
        let smile = weights.get(channel_id("expression_smile").unwrap());
        assert!(smile <= REACTIVE_MAX_AMPLITUDE + 1e-12);
    }

    #[test]
    fn a_blocked_mouth_is_held_closed() {
        let mut weights = ChannelWeights::canonical();
        weights.set(channel_id("jaw_open").unwrap(), 0.9);
        weights.set(channel_id("mouth_open").unwrap(), 0.8);
        let blocked = apply_blockers(&mut weights, true, false);
        assert!(!blocked.is_empty());
        assert!(weights.get(channel_id("jaw_open").unwrap()).abs() < 1e-12);
        assert!(weights.get(channel_id("mouth_open").unwrap()).abs() < 1e-12);
    }

    #[test]
    fn a_blocked_jaw_keeps_the_lips_free() {
        let mut weights = ChannelWeights::canonical();
        weights.set(channel_id("jaw_open").unwrap(), 0.9);
        weights.set(channel_id("lip_upper").unwrap(), 0.5);
        apply_blockers(&mut weights, false, true);
        assert!(weights.get(channel_id("jaw_open").unwrap()).abs() < 1e-12);
        assert!((weights.get(channel_id("lip_upper").unwrap()) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn eval_face_produces_a_normalized_solution() {
        let context = FaceContext {
            library: crate::face::presets::builtin_library(),
            ..FaceContext::default()
        };
        let mut state = crate::face::FaceSolverState::default();
        let solution = eval_face(
            FramePos::from_f64(10.0),
            &FaceTimeline::new(),
            &rig(),
            &context,
            &mut state,
        )
        .unwrap();
        assert!(solution.weights.is_normalized());
        assert_eq!(solution.lod, crate::face::FaceLod::L0);
    }

    #[test]
    fn a_broken_rig_aborts_the_evaluation() {
        let mut broken = rig();
        broken.channels[2].id = FaceChannelId::from_u8(42);
        let mut state = crate::face::FaceSolverState::default();
        let context = FaceContext {
            library: crate::face::presets::builtin_library(),
            ..FaceContext::default()
        };
        assert!(eval_face(
            FramePos::from_f64(0.0),
            &FaceTimeline::new(),
            &broken,
            &context,
            &mut state
        )
        .is_err());
    }

    #[test]
    fn the_zone_of_a_canonical_channel_is_resolved() {
        let r = rig();
        assert_eq!(
            crate::face::rig::zone_of(&r, channel_id("jaw_open").unwrap()),
            Some(FaceZone::Jaw)
        );
    }
}
