//! T2.d item 16 (ADR-0022): the camera math must do what its names and
//! validation say. These tests pin the unambiguous correctness bugs —
//! starting with the projection feeding AUTHORED DEGREES into a
//! radians-expecting matrix builder while params.rs validates a
//! degrees-domain quantity.

use anim_camera::params::{CameraParams, ProjectionMode};
use anim_camera::projection::projection_matrix;
use anim_core::Rational;

#[test]
fn perspective_matrix_consumes_the_authored_degrees_as_degrees() {
    // fov_vertical is a DEGREES-domain quantity (params.rs validate
    // converts with to_radians before range-checking 1..140). A 90°
    // perspective must therefore have y-scale 1/tan(45°) = 1. The
    // pre-fix line handed the raw 90.0 to perspective_rh, which reads
    // RADIANS: the matrix was the perspective of a 5156° frustum.
    let params =
        CameraParams { fov_vertical: Rational::new(90, 1).unwrap(), ..Default::default() };
    let aspect = Rational::new(1, 1).unwrap();
    let m = projection_matrix(&params, aspect).expect("valid params");
    let expected_y = 1.0 / ((90.0_f64.to_radians()) / 2.0).tan() as f32;
    assert!(
        (m.y_axis.y - expected_y).abs() < 1e-5,
        "y-scale must be cot(fov_deg/2 as RADIANS) = {expected_y}, got {}",
        m.y_axis.y
    );
    // A square aspect means x-scale equals y-scale.
    assert!(
        (m.x_axis.x - expected_y).abs() < 1e-5,
        "x-scale must match y-scale at aspect 1, got {}",
        m.x_axis.x
    );
}

#[test]
fn perspective_matrix_uses_the_supplied_aspect() {
    let params =
        CameraParams { fov_vertical: Rational::new(90, 1).unwrap(), ..Default::default() };
    let m = projection_matrix(&params, Rational::new(2, 1).unwrap()).expect("valid");
    let y = 1.0 / ((90.0_f64.to_radians()) / 2.0).tan() as f32;
    assert!(
        (m.x_axis.x - y / 2.0).abs() < 1e-5,
        "aspect 2 must halve the x-scale ({}), got {}",
        y / 2.0,
        m.x_axis.x
    );
}

#[test]
fn orthographic_size_bounds_match_the_authored_size() {
    let params = CameraParams {
        projection: ProjectionMode::Orthographic,
        ortho_size: Rational::new(10, 1).unwrap(),
        ..Default::default()
    };
    let m = projection_matrix(&params, Rational::new(2, 1).unwrap()).expect("valid");
    // half_h = 5, half_w = 10: x-scale = 1/10 * ... orthographic_rh
    // puts 2/(r-l) in x_axis.x = 2/20 = 0.1.
    assert!((m.x_axis.x - 0.1).abs() < 1e-6, "x-scale {}", m.x_axis.x);
    assert!((m.y_axis.y - 0.2).abs() < 1e-6, "y-scale {}", m.y_axis.y);
}

// ---------------------------------------------------------------------------
// Item 16 (T2.d1): track cycle wraparound, pan hold, framing epsilon
// ---------------------------------------------------------------------------

use anim_camera::component::ConstraintSet;
use anim_camera::track::{evaluate_track, CameraKeyframe, CameraTrack, ExtrapolationMode};
use anim_camera::{Easing, FramePos};
use glam::{Quat, Vec3};

fn key_at(frame: i64) -> CameraKeyframe {
    CameraKeyframe {
        time: FramePos::new(frame, Rational::zero()).unwrap(),
        position: Vec3::new(frame as f32, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        roll: 0.0,
        fov_vertical: Rational::new(45, 1).unwrap(),
        easing: Easing::Linear,
    }
}

/// Item 16: Cycle pre-extrapolation used Rust's sign-keeping `%` on a
/// NEGATIVE f64 offset: `target_time` landed BEFORE keys[0], interp_at
/// found no bracketing segment and returned None — the camera simply
/// vanished before its first key. A cycle must wrap into the key span.
#[test]
fn cycle_pre_extrapolation_wraps_into_the_span_instead_of_vanishing() {
    let track = CameraTrack {
        keys: vec![key_at(10), key_at(20)],
        pre_extrapolation: ExtrapolationMode::Cycle,
        post_extrapolation: ExtrapolationMode::Hold,
    };
    // Frame 5 is five frames BEFORE the first key; a cycle of length 10
    // must land the evaluation at the same content as frame 15
    // (position x = 15), not None.
    let at = FramePos::new(5, Rational::zero()).unwrap();
    let got = evaluate_track(&track, at);
    let wrapped = got.expect("a cycled track must NEVER vanish before its first key");
    let reference = evaluate_track(&track, FramePos::new(15, Rational::zero()).unwrap())
        .expect("frame 15 is inside the span");
    assert!(
        (wrapped.position.x - reference.position.x).abs() < 1e-5,
        "cycle at frame 5 must equal frame 15 content ({}), got {}",
        reference.position.x,
        wrapped.position.x
    );
}

/// Item 16: pan deltas must HOLD past the span end instead of snapping
/// back to zero (returning None outside the span made the composed
/// camera jump the full pan delta backwards at the last frame).
#[test]
fn pan_holds_its_delta_past_the_span_end() {
    let layer = {
        use anim_camera::motion::pan::pan_layer;
        use anim_camera::motion::MotionLayerId;
        pan_layer(
            MotionLayerId::from_u64(1),
            FramePos::new(0, Rational::zero()).unwrap(),
            FramePos::new(100, Rational::zero()).unwrap(),
            90.0,
            0,
        )
    };
    let after = anim_camera::motion::pan::pan_at(
        &layer,
        FramePos::new(200, Rational::zero()).unwrap(),
    );
    assert!(after.is_some(), "a finished pan must hold its delta, not return None");
    assert!(
        (after.unwrap().to_f64() - 90.0).abs() < 1e-6,
        "the held delta must be the full authored pan, got {:?}",
        after.map(|r| r.to_f64())
    );
    let before = anim_camera::motion::pan::pan_at(
        &layer,
        FramePos::new(-50, Rational::zero()).unwrap(),
    );
    assert!(before.is_some(), "a not-yet-started pan must evaluate as zero, not vanish");
    assert!(before.unwrap().to_f64().abs() < 1e-6);
}

/// Item 16: the framing solver must not decide feasibility with exact
/// float equality: a required distance that differs from the clamp
/// boundary by 1e-13 is FEASIBLE, not a hard-constraint failure with a
/// sub-ULP residual.
#[test]
fn framing_feasibility_uses_a_tolerance_not_float_equality() {
    let subject =
        anim_camera::SubjectBounds { min_x: 0.0, max_x: 2.0, min_y: 0.0, max_y: 1.0 };
    let target = anim_camera::FramingSpec {
        target_screen_size: 1.0,
        enabled: true,
        ..Default::default()
    };
    // The exact required distance for this geometry at fov pi/4:
    let required = (2.0_f64 / 2.0) / ((std::f64::consts::PI / 4.0) / 2.0).tan();
    let constraints = ConstraintSet {
        min_distance: required * (1.0 + 1e-13),
        max_distance: 1e9,
        min_pitch: -1.0,
        max_pitch: 1.0,
        hard_constraints: true,
    };
    let solution = anim_camera::framing::solve_framing(
        &subject,
        &target,
        &constraints,
        &anim_camera::params::CameraParams::default(),
    );
    assert!(
        solution.feasible,
        "a {} relative shortfall past the clamp is float noise, not infeasibility \
         (residual {})",
        1e-13, solution.residual
    );
    assert!(
        solution.residual < 1e-9,
        "residual must be ~0 at noise level, got {}",
        solution.residual
    );
}

/// Item 16: the ramp must follow the AUTHORED easing on layer.amount.
/// Midway through an EaseIn layer, the amount is u² = 0.25, not the
/// fabricated linear 0.5 the pre-fix loop emitted regardless of the
/// authored curve.
#[test]
fn motion_amount_respects_the_authored_easing() {
    use anim_camera::motion::{
        evaluate_motion_layers, MotionKind, MotionLayer, MotionLayerId,
    };
    let fp = |f: i64| FramePos::new(f, Rational::zero()).unwrap();
    let mut layer = MotionLayer::default();
    layer.id = MotionLayerId::from_u64(7);
    layer.kind = MotionKind::Pan { delta: Rational::new(90, 1).unwrap() };
    layer.span = (fp(0), fp(100));
    layer.amount = CameraKeyframe {
        time: fp(0),
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        roll: 0.0,
        fov_vertical: Rational::new(45, 1).unwrap(),
        easing: Easing::EaseIn,
    };
    let out = evaluate_motion_layers(std::slice::from_ref(&layer), fp(50));
    let (_, _, amount) = &out[0];
    assert!(
        (amount.to_f64() - 0.25).abs() < 1e-6,
        "EaseIn at the halfway point must yield 0.25, got {} \
         (the pre-fix ramp ignored the authored easing and said 0.5)",
        amount.to_f64()
    );
}

/// Item 16: equal priorities must tie-break by layer id, so insertion
/// order cannot leak into the evaluation order.
#[test]
fn motion_layers_tie_break_by_id_not_insertion_order() {
    use anim_camera::component::CameraComponent;
    use anim_camera::motion::{add_motion_layer, MotionKind, MotionLayer, MotionLayerId};
    let fp = |f: i64| FramePos::new(f, Rational::zero()).unwrap();
    let mk = |id: u64| {
        let mut layer = MotionLayer::default();
        layer.id = MotionLayerId::from_u64(id);
        layer.kind = MotionKind::Pan { delta: Rational::new(10, 1).unwrap() };
        layer.span = (fp(0), fp(10));
        layer.priority = 5;
        layer
    };
    let mut component = CameraComponent::default();
    // Insert in DESCENDING id order at EQUAL priority.
    add_motion_layer(&mut component, mk(3)).unwrap();
    add_motion_layer(&mut component, mk(1)).unwrap();
    let order: Vec<u64> = component.motion.iter().map(|l| l.id.as_u64()).collect();
    assert_eq!(
        order,
        vec![1, 3],
        "equal priorities must canonicalize to id order (stable-insertion \
         order made this [3, 1] pre-fix)"
    );
}

// ---------------------------------------------------------------------------
// T2.d2: movement controller purity + compose-ignored channels
// ---------------------------------------------------------------------------

use anim_camera::choreography::{
    CameraSolution, DistanceLevel, SegmentId, SelectionReason, ShotId, ShotSegment,
    SubjectSelection,
};
use anim_camera::movement::config::{LayerMask, MovementConfig};
use anim_camera::movement::types::{MovementInput, MovementState};
use anim_camera::movement::MovementController;
use anim_camera::FramePos as CamFramePos;
use anim_camera::{CameraId, CameraPose};
use anim_core::FrameRate;
use anim_project::{ProjectDocument, SceneData};
use anim_scene::SceneEvaluator;
use anim_sim::clock::SimTick;

fn fp(frame: i64) -> CamFramePos {
    CamFramePos::new(frame, Rational::zero()).expect("valid frame pos")
}

fn fixture_doc(name: &str, id: u128) -> (ProjectDocument, anim_core::SceneId) {
    let mut doc = ProjectDocument::new(FrameRate::new(24, 1).expect("rate"));
    let scene_id = anim_core::SceneId::from_u128(id);
    doc.scenes.insert(scene_id, SceneData::new(name));
    (doc, scene_id)
}

fn input_at(
    doc: &ProjectDocument,
    scene_id: anim_core::SceneId,
    frame: i64,
) -> MovementInput {
    let snapshot = SceneEvaluator::evaluate(doc, scene_id, fp(frame)).expect("evaluate");
    MovementInput {
        snapshot,
        segment: ShotSegment {
            id: SegmentId::from_u64(1),
            shot_id: ShotId::from_u64(1),
            start: fp(0),
            end: fp(1000),
            subject: SubjectSelection {
                primary: None,
                secondary: None,
                reason: SelectionReason::Authored,
            },
            distance: DistanceLevel::Medium,
            beat_tag: None,
            camera_solution: CameraSolution {
                position: glam::DVec3::ZERO,
                orientation: glam::DQuat::IDENTITY,
                fov: Rational::new(45, 1).unwrap(),
                ortho_size: None,
                aspect: 16.0 / 9.0,
                distance_level: DistanceLevel::Medium,
            },
            cut_at_start: false,
        },
        base_pose: CameraPose::default(),
        events: Vec::new(),
    }
}

/// Item 16: the orbital layer must be a PURE function of canonical time.
/// Sequentially stepping frames 1..48 and jumping straight to frame 48
/// must land on the same pose; the pre-fix controller re-fed
/// state.angle as angle_0 every tick, so the orbit grew quadratically
/// with the number of calls. The existing 10k no-drift test never
/// called the controller at all - it compared the pure free function
/// to itself.
#[test]
fn orbital_sequential_steps_equal_a_single_seek() {
    let (doc, scene_id) =
        fixture_doc("cam_orbital", 0xD051_0000_0000_0000_0000_0000_0000_0001);
    let mut config = MovementConfig::default();
    config.active_layers = LayerMask::ORBITAL;
    let cam = CameraId::from_u64(7);

    let mut seq = MovementController::new(cam, config.clone()).expect("controller");
    let mut last_seq = None;
    for f in 1..=48 {
        let frame = seq.step(SimTick(f), &input_at(&doc, scene_id, f)).expect("step");
        last_seq = Some(frame);
    }
    let mut jumped = MovementController::new(cam, config).expect("controller");
    let jumped_frame =
        jumped.step(SimTick(48), &input_at(&doc, scene_id, 48)).expect("step");

    let seq_pose = last_seq.expect("stepped").pose;
    let jump_pose = jumped_frame.pose;
    let drift = (seq_pose.position - jump_pose.position).length();
    assert!(
        drift < 1e-9,
        "sequential and seeked orbital poses must match, drift {drift}: sequential {:?} vs \
         seeked {:?} (the pre-fix re-feed made drift grow with CALL COUNT, quadratic in time)",
        seq_pose.position,
        jump_pose.position
    );
}

/// Item 16: an active ARC_PAN layer must actually MOVE the camera.
/// compose_final_pose applied only ORBITAL/HANDHELD/TRAUMA; arc-pan,
/// whip, crane, lead-follow and adaptive framing computed state and
/// were then ignored - exists in code, absent in output.
#[test]
fn arc_pan_layer_moves_the_composed_pose() {
    let (doc, scene_id) = fixture_doc("cam_arc", 0xD052_0000_0000_0000_0000_0000_0000_0001);
    let mut config = MovementConfig::default();
    config.active_layers = LayerMask::ARC_PAN;
    config.arc_pan.start_angle = 0.0;
    config.arc_pan.end_angle = 1.0;
    config.arc_pan.duration = Rational::new(2, 1).expect("2s");
    config.arc_pan.easing = Easing::Linear;
    let mut controller =
        MovementController::new(CameraId::from_u64(8), config).expect("controller");
    // Elapsed 1s = frame 24 at 24fps => progress 0.5 => yaw 0.5 rad.
    let frame = controller.step(SimTick(24), &input_at(&doc, scene_id, 24)).expect("step");
    let (axis, angle) = frame.pose.rotation.to_axis_angle();
    let signed = if axis.z >= 0.0 { angle as f64 } else { -(angle as f64) };
    assert!(
        (signed - 0.5).abs() < 1e-5,
        "an active ARC_PAN layer at half progress must rotate the pose ~0.5 rad, got {signed} \
         (pre-fix compose ignored the channel entirely)"
    );
}

/// Item 16: whip and crane channels must also reach the pose; asserted
/// at full progress where the answers are exact.
#[test]
fn whip_and_crane_channels_reach_the_pose() {
    let (doc, scene_id) =
        fixture_doc("cam_whip", 0xD053_0000_0000_0000_0000_0000_0000_0001);
    let mut config = MovementConfig::default();
    config.active_layers = LayerMask::WHIP_PAN;
    let mut controller =
        MovementController::new(CameraId::from_u64(9), config).expect("controller");
    let frame =
        controller.step(SimTick(400), &input_at(&doc, scene_id, 400)).expect("step");
    let (axis, angle) = frame.pose.rotation.to_axis_angle();
    let signed = if axis.z >= 0.0 { angle as f64 } else { -(angle as f64) };
    let expected = 90.0_f64.to_radians(); // authored default arc, DEGREES
    assert!(
        (signed - expected).abs() < 1e-2,
        "a finished whip must hold its authored 90-degree arc: got yaw {signed}, expected {expected}"
    );

    let mut config = MovementConfig::default();
    config.active_layers = LayerMask::CRANE;
    let mut controller =
        MovementController::new(CameraId::from_u64(10), config).expect("controller");
    // Crane default duration 120 => progress exactly 1 at elapsed 120s (frame 2880).
    let frame =
        controller.step(SimTick(2880), &input_at(&doc, scene_id, 2880)).expect("step");
    let boom_rad = 30.0_f64.to_radians();
    assert!(
        (frame.pose.position.y - boom_rad.sin() as f32).abs() < 1e-5,
        "a finished crane must rise sin(boom) = {}, got {}",
        boom_rad.sin(),
        frame.pose.position.y
    );
}

/// Item 16: rack focus progress must be a function of canonical time,
/// not of how many step calls happened. Pre-fix each call added
/// 1/duration, so one long seek and ten short steps disagreed.
#[test]
fn rack_focus_progress_is_time_driven_not_call_driven() {
    let (doc, scene_id) =
        fixture_doc("cam_rack", 0xD054_0000_0000_0000_0000_0000_0000_0001);
    let mut config = MovementConfig::default();
    config.active_layers = LayerMask::RACK_FOCUS;
    config.rack_focus.interpolation_duration = Rational::new(4, 1).expect("4s");
    config.rack_focus.easing = Easing::Linear;

    let seek = |calls: Vec<i64>| -> Rational {
        let mut controller =
            MovementController::new(CameraId::from_u64(11), config.clone())
                .expect("controller");
        let mut state = controller.capture_state().expect("capture");
        state.rack_focus.target_distance = Rational::new(20, 1).expect("20");
        controller.restore_state(&state).expect("restore");
        let mut last = None;
        for f in calls {
            last = Some(
                controller.step(SimTick(f), &input_at(&doc, scene_id, f)).expect("step"),
            );
        }
        last.expect("stepped").focus_distance
    };

    let one_jump = seek(vec![120]); // elapsed 5s > duration 4s => finished
    assert!(
        (one_jump.to_f64() - 20.0).abs() < 1e-3,
        "a rack must REACH its target once elapsed passes the duration, got {} (pre-fix \
         progress advanced one-duration-step per CALL: one call = one tick of progress)",
        one_jump.to_f64()
    );
}

#[allow(dead_code)]
fn state_marker(_s: MovementState) {}

// ---------------------------------------------------------------------------
// T2.d3a: collision/occlusion Unsupported, trauma and CameraCut from
// authored data instead of UUID bits (user decisions, ADR-0022 T2.d)
// ---------------------------------------------------------------------------

use anim_camera::CameraError;
use anim_core::EventOccurrenceId;
use anim_core::NodeId;

fn input_at_events(
    doc: &ProjectDocument,
    scene_id: anim_core::SceneId,
    frame: i64,
    events: Vec<anim_camera::SceneEvent>,
    cut_at_start: bool,
) -> MovementInput {
    let snapshot = SceneEvaluator::evaluate(doc, scene_id, fp(frame)).expect("evaluate");
    MovementInput {
        snapshot,
        segment: ShotSegment {
            id: SegmentId::from_u64(1),
            shot_id: ShotId::from_u64(1),
            start: fp(frame),
            end: fp(1000),
            subject: SubjectSelection {
                primary: None,
                secondary: None,
                reason: SelectionReason::Authored,
            },
            distance: DistanceLevel::Medium,
            beat_tag: None,
            camera_solution: CameraSolution {
                position: glam::DVec3::ZERO,
                orientation: glam::DQuat::IDENTITY,
                fov: Rational::new(45, 1).unwrap(),
                ortho_size: None,
                aspect: 16.0 / 9.0,
                distance_level: DistanceLevel::Medium,
            },
            cut_at_start,
        },
        base_pose: CameraPose::default(),
        events,
    }
}

fn note_event(occur: u128, source: NodeId) -> anim_camera::SceneEvent {
    anim_camera::SceneEvent {
        occurrence_id: EventOccurrenceId::from_u128(occur),
        time: fp(1),
        priority: 0,
        source_id: source,
        local_sequence: 0,
        kind: anim_project::EventKind::Note,
    }
}

fn doc_with_node(
    name: &str,
    id: u128,
    node: u128,
) -> (ProjectDocument, anim_core::SceneId) {
    let (mut doc, scene_id) = fixture_doc(name, id);
    let scene = doc.scenes.get_mut(&scene_id).expect("scene");
    scene.nodes.insert(
        NodeId::from_u128(node),
        anim_project::NodeData {
            name: "subject".into(),
            parent: None,
            asset: None,
            properties: Default::default(),
        },
    );
    (doc, scene_id)
}

/// Decision (1): collision/occlusion have no collider source in
/// MovementInput; the layers must refuse with a typed Unsupported
/// instead of bumping a counter every tick while claiming to resolve.
#[test]
fn collision_and_occlusion_layers_refuse_with_typed_unsupported() {
    let (doc, scene_id) = doc_with_node(
        "cam_col",
        0xD060_0000_0000_0000_0000_0000_0000_0001,
        0xD060_0000_0000_0000_0000_0000_0000_00AA,
    );
    for layer in [LayerMask::COLLISION, LayerMask::OCCLUSION] {
        let mut config = MovementConfig::default();
        config.active_layers = layer;
        let mut controller =
            MovementController::new(CameraId::from_u64(21), config).expect("controller");
        let result =
            controller.step(SimTick(1), &input_at_events(&doc, scene_id, 1, vec![], false));
        assert!(
            matches!(result, Err(CameraError::Unsupported(_))),
            "an active {:?} layer must refuse with Unsupported, got {:?}",
            layer,
            result.as_ref().map(|_| ())
        );
    }
}

/// Decision (2): trauma impact is the AUTHORED config scale applied at
/// the event source node's REAL world position. Pre-fix, intensity and
/// origin were fabricated from the occurrence UUID (seed % 1000 and
/// bits >>10 / >>20), so two events at the same node produced
/// different trauma purely from their id bits.
#[test]
fn trauma_impact_follows_authored_scale_not_event_id_bits() {
    let (doc, scene_id) = doc_with_node(
        "cam_trauma",
        0xD061_0000_0000_0000_0000_0000_0000_0001,
        0xD061_0000_0000_0000_0000_0000_0000_00BB,
    );
    let node = NodeId::from_u128(0xD061_0000_0000_0000_0000_0000_0000_00BB);

    let trauma_for = |occur: u128| -> f64 {
        let mut config = MovementConfig::default();
        config.active_layers = LayerMask::TRAUMA;
        let mut controller =
            MovementController::new(CameraId::from_u64(22), config).expect("controller");
        let input =
            input_at_events(&doc, scene_id, 1, vec![note_event(occur, node)], false);
        controller.step(SimTick(1), &input).expect("step");
        controller.capture_state().expect("state").trauma.trauma
    };

    let a = trauma_for(1);
    let b = trauma_for(50007); // different seed % 1000 bits, same authored event shape
    assert!(a > 0.0 && b > 0.0, "an authored impact must register (a {a}, b {b})");
    assert!(
        (a - b).abs() < 1e-12,
        "two identical authored events must produce IDENTICAL trauma (authored scale, real \
         position); got {a} vs {b} - id-dependent values are the pre-fix UUID-bit fabrication"
    );
}

/// Decision (2) continued: CameraCut history invalidation follows the
/// AUTHORED segment.cut_at_start flag at the segment boundary, not
/// `seed % 97 == 0` on the event UUID.
#[test]
fn camera_cut_invalidation_reads_the_authored_flag() {
    let (doc, scene_id) = doc_with_node(
        "cam_cut",
        0xD062_0000_0000_0000_0000_0000_0000_0001,
        0xD062_0000_0000_0000_0000_0000_0000_00CC,
    );
    let node = NodeId::from_u128(0xD062_0000_0000_0000_0000_0000_0000_00CC);
    let mut config = MovementConfig::default();
    config.active_layers = LayerMask::TRAUMA;
    let mut controller =
        MovementController::new(CameraId::from_u64(23), config).expect("controller");
    // occurrence id 1 => seed % 97 != 0; pre-fix this NEVER invalidated.
    // cut_at_start true at the segment start => post-fix it MUST.
    let input = input_at_events(&doc, scene_id, 1, vec![note_event(1, node)], true);
    let frame = controller.step(SimTick(1), &input).expect("step");
    assert!(
        frame.history_invalidated,
        "an authored cut_at_start at the segment boundary must invalidate the history \
         regardless of the event id bits (pre-fix the flag was ignored entirely)"
    );
}

// ---------------------------------------------------------------------------
// T2.d4: shake noise is real Philox-addressed octaves, not a % 1000 hash
// ---------------------------------------------------------------------------

use anim_camera::shake::{shake_offset, ShakeSpec};

/// The pre-fix shake was ONE hash taken % 1000 (x = key, y = key*7,
/// z = key*13 of the SAME key: three views of one 1000-level value,
/// no octaves, no decorrelation). Its output therefore always lands
/// exactly on the 1/1000 grid of the amplitude. A real octave-summed
/// Philox sample cannot.
#[test]
fn shake_output_is_not_the_1000_level_hash_grid() {
    let mut off_grid = 0;
    let mut total = 0;
    for tick in 0..64u64 {
        let v = shake_offset(1.0, 7, tick, 0, 0);
        for axis in [v.x as f64, v.y as f64, v.z as f64] {
            if axis.abs() < 1e-9 {
                continue;
            }
            total += 1;
            let scaled = axis * 10_000.0; // grid values are exact multiples
            if (scaled - scaled.round()).abs() > 1e-6 {
                off_grid += 1;
            }
        }
    }
    assert!(total > 100, "sanity: expected nonzero samples, got {total}");
    assert!(
        off_grid == total,
        "octave-summed Philox noise must NOT live on the old 1/1000 hash grid; \
         {off_grid}/{total} samples off-grid (old code: 0 off-grid by construction)"
    );
}

/// Amplitude is the documented trauma^2 envelope, exactly.
#[test]
fn shake_amplitude_is_exactly_trauma_squared() {
    let a = shake_offset(0.5, 7, 40, 0, 0);
    let b = shake_offset(1.0, 7, 40, 0, 0);
    // trauma 0.5 -> factor 0.25; trauma 1.0 -> factor 1.0 => ratio 4.
    let la = (a.x as f64 * a.x as f64 + a.y as f64 * a.y as f64 + a.z as f64 * a.z as f64)
        .sqrt();
    let lb = (b.x as f64 * b.x as f64 + b.y as f64 * b.y as f64 + b.z as f64 * b.z as f64)
        .sqrt();
    assert!(la > 0.0 && lb > 0.0, "both must shake (a {la}, b {lb})");
    assert!(
        (lb - 4.0 * la).abs() < 1e-6,
        "trauma^2 scaling: b must equal 4a, got {la} -> {lb}"
    );
    // And the per-axis bound: |x|,|y| <= 0.1*trauma^2 for the unit spec.
    assert!(
        b.x.abs() as f64 <= 0.1 + 1e-6 && b.y.abs() as f64 <= 0.1 + 1e-6,
        "axis bound 0.1 violated: {:?}",
        b
    );
}

/// ShakeSpec (pre-fix entirely unused by the shake path) must drive
/// amplitude through intensity and octave density through frequency.
#[test]
fn shake_spec_drives_amplitude_and_octave_density() {
    let base = ShakeSpec { trauma: 1.0, decay_radius: 5.0, intensity: 1.0, frequency: 4.0 };
    let doubled = ShakeSpec { intensity: 2.0, ..base };
    let a = base.offset_at(7, 40, 0);
    let b = doubled.offset_at(7, 40, 0);
    let la = a.length_squared() as f64;
    let lb = b.length_squared() as f64;
    assert!(la.sqrt() > 0.0, "authored trauma must actually shake");
    assert!(
        (lb.sqrt() - 2.0 * la.sqrt()).abs() < 1e-6,
        "intensity 2 must double the amplitude exactly: {} -> {}",
        la.sqrt(),
        lb.sqrt()
    );
    // frequency scales the octave period ladder, so changing it must
    // change the phase of the sampled noise at the same tick.
    let fast = ShakeSpec { frequency: 8.0, ..base };
    let c = fast.offset_at(7, 40, 0);
    assert!(
        (c - a).length() as f64 > 1e-9,
        "frequency must be live in the octave table, not a decorative field"
    );
}

// ---------------------------------------------------------------------------
// T2.d4 (decision 4): framing/lens consume authored CameraParams
// ---------------------------------------------------------------------------

/// T2.d4: solve_framing must consume CameraParams. The pre-fix solver
/// hardcoded aspect 16/9 and FOV pi/4 (45 degrees) regardless of
/// params, so a 140-degree wide-angle camera could never frame a tight
/// shot that its real optics allow, and portrait output was solved
/// with landscape numbers.
#[test]
fn framing_distance_follows_the_authored_fov_and_aspect() {
    use anim_camera::params::CameraParams;
    let subject =
        anim_camera::SubjectBounds { min_x: -2.0, max_x: 2.0, min_y: -0.05, max_y: 0.05 };
    let target = anim_camera::FramingSpec {
        target_screen_size: 1.0,
        enabled: true,
        ..Default::default()
    };
    let constraints = anim_camera::component::ConstraintSet {
        min_distance: 1.0,
        max_distance: 2.0,
        min_pitch: -1.0,
        max_pitch: 1.0,
        hard_constraints: true,
    };
    // Wide-angle 120 deg (inside the OPEN (1,140) validation domain):
    // half-angle 60, tan 1.732, so a 4-unit-wide subject at full
    // screen needs distance 2/1.732 = 1.155 - INSIDE the constraint
    // window. The hardcoded 45 deg demanded 2/tan(22.5) = 4.83 and
    // refused for EVERY params whatsoever.
    let wide =
        CameraParams { fov_vertical: Rational::new(120, 1).unwrap(), ..Default::default() };
    let solution =
        anim_camera::framing::solve_framing(&subject, &target, &constraints, &wide);
    assert!(
        solution.feasible,
        "a 120-degree wide-angle must frame the subject inside [1,2]: distance {} \
         (pre-fix hardcoded pi/4 demanded the 45-degree distance and refused everything)",
        solution.distance
    );
    // Aspect must also be live: a tall subject on a portrait sensor is
    // a DIFFERENT distance than the same subject on landscape.
    let tall_subject =
        anim_camera::SubjectBounds { min_x: -0.05, max_x: 0.05, min_y: -4.0, max_y: 4.0 };
    let landscape =
        CameraParams { aspect: Rational::new(16, 9).unwrap(), ..Default::default() };
    let portrait =
        CameraParams { aspect: Rational::new(9, 16).unwrap(), ..Default::default() };
    // Window wide enough for BOTH solves to be feasible: their
    // difference is the point, not a shared clamp.
    let constraints =
        anim_camera::component::ConstraintSet { max_distance: 100.0, ..constraints };
    let d_land = anim_camera::framing::solve_framing(
        &tall_subject,
        &target,
        &constraints,
        &landscape,
    )
    .distance;
    let d_port = anim_camera::framing::solve_framing(
        &tall_subject,
        &target,
        &constraints,
        &portrait,
    )
    .distance;
    assert!(
        (d_land - d_port).abs() > 1e-3,
        "16/9 and 9/16 must solve DIFFERENT distances for a tall subject ({} vs {}); \
         the hardcoded 16/9 made them equal",
        d_land,
        d_port
    );
}

/// T2.d4: get_current_fov / focus must report the AUTHORED base from
/// the config, not the literal 45/10.
#[test]
fn lens_defaults_come_from_the_authored_config() {
    let (doc, scene_id) = doc_with_node(
        "cam_lens",
        0xD070_0000_0000_0000_0000_0000_0000_0001,
        0xD070_0000_0000_0000_0000_0000_0000_00AA,
    );
    let mut config = MovementConfig::default();
    config.base_fov = Rational::new(60, 1).expect("60");
    config.base_focus_distance = Rational::new(25, 1).expect("25");
    // No DOLLY_ZOOM / RACK_FOCUS layers: the frame must carry the
    // authored bases (pre-fix it carried the literals 45 and 10).
    let mut controller =
        MovementController::new(CameraId::from_u64(31), config).expect("controller");
    let frame = controller.step(SimTick(1), &input_at(&doc, scene_id, 1)).expect("step");
    assert_eq!(
        frame.fov,
        Rational::new(60, 1).unwrap(),
        "authored base FOV must be reported"
    );
    assert_eq!(
        frame.focus_distance,
        Rational::new(25, 1).unwrap(),
        "authored base focus must be reported"
    );
}

mod evaluated {
    use super::*;
    use anim_camera::authored::{
        movement_from_wire, AuthoredMovement, AuthoredMovementTick,
    };
    use anim_camera::movement::{EvaluatedMovementInput, MovementImpact, SubjectGeometry};
    use anim_project::schema::camera::{
        CameraChannelOverrideV1, CameraDistanceKeyV1, CameraMovementV1,
        CameraOverrideKeyV1, CameraOverrideValueV1, FollowSpecV1,
    };
    use glam::{DVec2, DVec3, Quat, Vec3};

    fn exact(value: i128) -> Rational {
        Rational::new(value, 1).unwrap()
    }

    fn adapter(layers: LayerMask) -> (AuthoredMovement, NodeId) {
        let subject = NodeId::from_u128(500);
        let mut wire = CameraMovementV1::default();
        wire.config.active_layers = layers.bits();
        wire.subjects.primary = Some(subject);
        wire.follow = Some(FollowSpecV1 {
            subject,
            lead_seconds: exact(1),
            offset: [0.0; 3],
            enabled: true,
        });
        wire.focal_target = Some(subject);
        wire.distance_keys = vec![
            CameraDistanceKeyV1 { at: fp(48), distance: exact(10) },
            CameraDistanceKeyV1 { at: fp(72), distance: exact(5) },
        ];
        (movement_from_wire(NodeId::from_u128(1), &wire).unwrap(), subject)
    }

    fn sample<'a>(
        adapter: &AuthoredMovement,
        base: &'a MovementInput,
        params: &'a CameraParams,
        subjects: &'a [SubjectGeometry<'a>],
        impacts: &'a [MovementImpact],
    ) -> EvaluatedMovementInput<'a> {
        adapter
            .evaluate_input(AuthoredMovementTick {
                base,
                params,
                frame_rate: FrameRate::new(24, 1).unwrap(),
                tick_seconds: Rational::new(1, 24).unwrap(),
                subjects,
                impacts,
            })
            .unwrap()
    }

    fn at(doc: &ProjectDocument, scene: anim_core::SceneId, frame: i64) -> MovementInput {
        let mut base = input_at(doc, scene, frame);
        base.segment.start = fp(48);
        base.segment.end = fp(96);
        base
    }

    fn subject(id: NodeId, origin: DVec3) -> SubjectGeometry<'static> {
        SubjectGeometry {
            id,
            origin,
            velocity: DVec3::ZERO,
            rigid_corners: &[],
            mesh_vertices: &[],
        }
    }

    #[test]
    fn orbit_uses_solved_non_origin_subject_and_fades_when_missing() {
        let (doc, scene) = fixture_doc("evaluated", 845);
        let (mut adapter, id) = adapter(LayerMask::ORBITAL);
        adapter.config.orbital.angular_velocity_rad_per_sec = 0.0;
        adapter.config.orbital.fallback_duration = exact(2);
        let params = CameraParams::default();
        let mut controller =
            MovementController::new(CameraId::from_u64(1), adapter.config.clone()).unwrap();
        let subjects = [subject(id, DVec3::new(8.0, 2.0, 4.0))];
        for (i, expected) in
            [Vec3::new(18.0, 2.0, 4.0), Vec3::new(9.0, 1.0, 2.0), Vec3::ZERO]
                .into_iter()
                .enumerate()
        {
            let base = at(&doc, scene, 48 + i as i64);
            let input =
                sample(&adapter, &base, &params, if i == 0 { &subjects } else { &[] }, &[]);
            let frame = controller.step_evaluated(SimTick(i as i64), &input).unwrap();
            assert!(frame.pose.position.abs_diff_eq(expected, 1e-6));
            assert_eq!(frame.history_invalidated, i == 0);
            if i == 0 {
                assert!((frame.pose.rotation * Vec3::Z).abs_diff_eq(-Vec3::X, 1e-6));
            }
        }
    }

    #[test]
    fn adaptive_fit_includes_mesh_extremes_and_lead_uses_world_velocity() {
        let (doc, scene) = fixture_doc("evaluated", 846);
        let (mut movement, id) = adapter(LayerMask::ADAPTIVE_FRAME);
        movement.config.adaptive_framing.margin = 0.25;
        let base = at(&doc, scene, 48);
        let params = CameraParams {
            projection: ProjectionMode::Orthographic,
            aspect: exact(2),
            ..Default::default()
        };
        let rigid = [DVec3::new(-2.0, -1.0, 10.0), DVec3::new(2.0, 1.0, 10.0)];
        let mesh = [DVec3::new(6.0, 0.0, 10.0)];
        let shapes = [SubjectGeometry {
            velocity: DVec3::new(2.0, 0.0, 0.0),
            rigid_corners: &rigid,
            mesh_vertices: &mesh,
            ..subject(id, DVec3::Z * 10.0)
        }];
        let input = sample(&movement, &base, &params, &shapes, &[]);
        let frame = MovementController::new(CameraId::from_u64(1), movement.config.clone())
            .unwrap()
            .step_evaluated(SimTick(0), &input)
            .unwrap();
        assert_eq!(frame.ortho_size, exact(5));
        assert_eq!(frame.pose.position, Vec3::new(2.0, 0.0, 0.0));
        let perspective = CameraParams {
            projection: ProjectionMode::Perspective,
            fov_vertical: exact(90),
            ..params
        };
        let input = sample(&movement, &base, &perspective, &shapes, &[]);
        let frame = MovementController::new(CameraId::from_u64(1), movement.config)
            .unwrap()
            .step_evaluated(SimTick(0), &input)
            .unwrap();
        assert!(frame.pose.position.abs_diff_eq(Vec3::new(2.0, 0.0, 7.5), 1e-6));

        let (mut movement, _) = adapter(LayerMask::LEAD_FOLLOW);
        movement.config.lead_follow.lead_weight = 1.0;
        let input = sample(&movement, &base, &params, &shapes, &[]);
        let mut controller =
            MovementController::new(CameraId::from_u64(1), movement.config).unwrap();
        let enabled = controller.dry_run_evaluated(SimTick(0), &input).unwrap();
        controller.set_layer_mask(LayerMask::empty()).unwrap();
        let disabled = controller.step_evaluated(SimTick(0), &input).unwrap();
        assert_eq!(enabled.pose.position, 2.0 * Vec3::X);
        assert_eq!(disabled.pose.position, Vec3::ZERO);
        assert_eq!(disabled.ortho_size, params.ortho_size);
    }

    #[test]
    fn dolly_rack_and_arc_start_at_frame_48_and_consume_saved_values() {
        let (doc, scene) = fixture_doc("evaluated", 847);
        let (mut movement, id) =
            adapter(LayerMask::DOLLY_ZOOM | LayerMask::RACK_FOCUS | LayerMask::ARC_PAN);
        movement.config.arc_pan.duration = exact(24);
        movement.config.arc_pan.easing = Easing::Linear;
        movement.config.rack_focus.interpolation_duration = exact(24);
        movement.config.rack_focus.easing = Easing::Linear;
        let params = CameraParams {
            focus_distance: exact(2),
            fov_vertical: exact(60),
            ..Default::default()
        };
        let mut controller =
            MovementController::new(CameraId::from_u64(1), movement.config.clone())
                .unwrap();
        let shapes = [subject(id, DVec3::Z * 10.0)];
        for i in 0_i64..=24 {
            let base = at(&doc, scene, 48 + i);
            let input = sample(&movement, &base, &params, &shapes, &[]);
            let frame = controller.step_evaluated(SimTick(i), &input).unwrap();
            if i == 0 {
                assert_eq!(frame.pose.rotation, Quat::IDENTITY);
                assert_eq!(frame.focus_distance, exact(2));
                assert_eq!(frame.fov, exact(60));
            } else if i == 24 {
                assert!((frame.pose.position.z - 5.0).abs() < 1e-6);
                let expected =
                    (2.0 * (30_f64.to_radians().tan() * 2.0).atan()).to_degrees();
                assert!((frame.fov.to_f64() - expected).abs() < 1e-8);
                assert!((frame.focus_distance.to_f64() - 5.0).abs() < 1e-8);
                assert!((frame.pose.rotation * Vec3::X).abs_diff_eq(Vec3::Y, 1e-6));
            }
        }
    }

    #[test]
    fn canonical_impact_replays_and_shortest_arc_is_sign_invariant() {
        let (doc, scene) = fixture_doc("evaluated", 848);
        let (mut movement, id) =
            adapter(LayerMask::TRAUMA | LayerMask::ARC_PAN | LayerMask::SPEED_RAMP);
        movement.config.arc_pan.duration = exact(2);
        movement.config.arc_pan.easing = Easing::Linear;
        movement.config.speed_ramp.min_scale = 2.0;
        movement.config.speed_ramp.max_scale = 2.0;
        movement.config.trauma.intensity_scale = 1.0;
        let params = CameraParams::default();
        let mut controller =
            MovementController::new(CameraId::from_u64(1), movement.config.clone())
                .unwrap();
        let first = at(&doc, scene, 48);
        let second = at(&doc, scene, 49);
        let third = at(&doc, scene, 50);
        let impact = [MovementImpact {
            occurrence: anim_core::EventOccurrenceId::from_u128(1),
            origin: DVec2::ZERO,
            intensity: 1.0,
        }];
        let shape = [subject(id, DVec3::Z * 10.0)];
        let a = controller
            .step_evaluated(SimTick(0), &sample(&movement, &first, &params, &shape, &[]))
            .unwrap();
        let saved = controller.capture_evaluated();
        let b = controller
            .step_evaluated(SimTick(1), &sample(&movement, &second, &params, &shape, &[]))
            .unwrap();
        let c = controller
            .step_evaluated(
                SimTick(2),
                &sample(&movement, &third, &params, &shape, &impact),
            )
            .unwrap();
        assert_eq!(a.pose.position, Vec3::ZERO);
        assert_eq!(b.pose.position, Vec3::ZERO);
        assert_ne!(c.pose.position, Vec3::ZERO);

        let mut normal = movement.clone();
        normal.config.active_layers.remove(LayerMask::SPEED_RAMP);
        let mut non_ramped =
            MovementController::new(CameraId::from_u64(1), normal.config.clone()).unwrap();
        let positions: Vec<Vec3> = [&first, &second, &third]
            .into_iter()
            .enumerate()
            .map(|(i, base)| {
                let impacts = if i == 2 { &impact[..] } else { &[] };
                non_ramped
                    .step_evaluated(
                        SimTick(i as i64),
                        &sample(&normal, base, &params, &shape, impacts),
                    )
                    .unwrap()
                    .pose
                    .position
            })
            .collect();
        assert_eq!(positions, vec![a.pose.position, b.pose.position, c.pose.position]);
        assert!((b.pose.rotation * Vec3::X).abs_diff_eq(Vec3::Y, 1e-6));
        assert!(!b.history_invalidated);
        controller.restore_evaluated(&saved);
        assert_eq!(
            b,
            controller
                .step_evaluated(
                    SimTick(1),
                    &sample(&movement, &second, &params, &shape, &[])
                )
                .unwrap()
        );
        assert_eq!(
            c,
            controller
                .step_evaluated(
                    SimTick(2),
                    &sample(&movement, &third, &params, &shape, &impact)
                )
                .unwrap()
        );
        assert!(c.velocity.abs_diff_eq(c.pose.position.as_dvec3() * 24.0, 1e-6));

        let (movement, _) = adapter(LayerMask::empty());
        let mut first = first;
        let mut second = second;
        first.base_pose.rotation = Quat::from_rotation_z(179_f32.to_radians());
        second.base_pose.rotation = Quat::from_rotation_z(-179_f32.to_radians());
        let mut controller =
            MovementController::new(CameraId::from_u64(1), movement.config.clone())
                .unwrap();
        controller
            .step_evaluated(SimTick(0), &sample(&movement, &first, &params, &[], &[]))
            .unwrap();
        let v = controller
            .dry_run_evaluated(SimTick(1), &sample(&movement, &second, &params, &[], &[]))
            .unwrap()
            .angular_velocity;
        second.base_pose.rotation = -second.base_pose.rotation;
        let other = controller
            .step_evaluated(SimTick(1), &sample(&movement, &second, &params, &[], &[]))
            .unwrap()
            .angular_velocity;
        assert!(v.abs_diff_eq(DVec3::Z * 2_f64.to_radians() * 24.0, 1e-5));
        assert_eq!(v, other);
    }

    #[test]
    fn protection_applies_after_motion_and_preserves_state_on_nonfinite_input() {
        let (doc, scene) = fixture_doc("evaluated", 849);
        let mut wire = CameraMovementV1::default();
        wire.config.active_layers = (LayerMask::LENS | LayerMask::POST_PARAMS).bits();
        wire.config.lens.transition_duration = exact(1);
        wire.config.lens.presets[0].focal_length = 75.0;
        wire.config.post_params.dof_focal_distance = 7.0;
        wire.channel_overrides.insert(
            "position".into(),
            CameraChannelOverrideV1 {
                keys: vec![
                    CameraOverrideKeyV1 {
                        at: fp(48),
                        value: CameraOverrideValueV1::Position([0.0, 1.0, 0.0]),
                    },
                    CameraOverrideKeyV1 {
                        at: fp(50),
                        value: CameraOverrideValueV1::Position([4.0, 1.0, 0.0]),
                    },
                ],
            },
        );
        for (channel, value) in [
            ("orientation", CameraOverrideValueV1::Orientation([0.0, 0.0, 1.0, 0.0])),
            ("fov", CameraOverrideValueV1::Fov(exact(58))),
            ("ortho", CameraOverrideValueV1::OrthoSize(exact(13))),
        ] {
            wire.channel_overrides.insert(
                channel.into(),
                CameraChannelOverrideV1 {
                    keys: vec![CameraOverrideKeyV1 { at: fp(48), value }],
                },
            );
        }
        let movement = movement_from_wire(NodeId::from_u128(99), &wire).unwrap();
        let mut controller =
            MovementController::new(CameraId::from_u64(1), movement.config.clone())
                .unwrap();
        let first = at(&doc, scene, 48);
        let next = at(&doc, scene, 49);
        let params = CameraParams::default();
        let first_frame = controller
            .step_evaluated(SimTick(0), &sample(&movement, &first, &params, &[], &[]))
            .unwrap();
        assert_eq!(first_frame.pose.position, Vec3::Y);
        let mut bad = sample(&movement, &next, &params, &[], &[]);
        bad.protected.position = Some(DVec3::NAN);
        assert!(controller.step_evaluated(SimTick(1), &bad).is_err());
        let frame = controller
            .step_evaluated(SimTick(1), &sample(&movement, &next, &params, &[], &[]))
            .unwrap();
        assert_eq!(frame.pose.position, Vec3::new(2.0, 1.0, 0.0));
        assert_eq!(frame.pose.rotation * Vec3::X, -Vec3::X);
        assert_eq!(frame.fov, exact(58));
        assert_eq!(frame.ortho_size, exact(13));
        assert_eq!(frame.focal_length, 75.0);
        assert_eq!(frame.dof_focal_distance, 7.0);
        let published =
            frame.camera_optics(LayerMask::LENS | LayerMask::POST_PARAMS).unwrap();
        assert_eq!(published.focus.unwrap().distance, 7.0);
        assert!(published.focus.unwrap().aperture_gain > 0.0);
        assert_eq!(published.shutter_degrees, Some(frame.motion_blur_shutter_deg));
        assert!(published.motion_history_valid);
        assert!(frame.camera_optics(LayerMask::empty()).is_none());
        let sample = anim_camera::authored::sample_movement_camera(
            &frame,
            &params,
            LayerMask::LENS | LayerMask::POST_PARAMS,
        )
        .unwrap();
        assert_eq!(sample.optics, Some(published));
        assert_eq!(sample.params.fov_vertical, frame.fov);
        assert_eq!(sample.params.ortho_size, frame.ortho_size);
        assert_eq!(sample.pose, frame.pose);
        assert_eq!(sample.view.inverse().w_axis.truncate(), frame.pose.position);

        assert_eq!(frame.velocity, DVec3::X * 48.0);
    }
    #[test]
    fn timed_pose_layers_start_at_the_cut_and_use_shot_elapsed() {
        let (doc, scene) = fixture_doc("evaluated", 850);
        let params = CameraParams::default();
        for layer in [
            LayerMask::WHIP_PAN,
            LayerMask::CRANE,
            LayerMask::HANDHELD,
            LayerMask::CONTINUITY,
        ] {
            let (mut movement, id) = adapter(layer);
            let secondary = NodeId::from_u128(501);
            movement.subjects.secondary = Some(secondary);
            movement.config.whip_pan.duration = exact(2);
            movement.config.crane.duration = exact(2);
            movement.config.handheld.intensity = 1.0;
            movement.config.handheld.frequency = 1.0;
            movement.config.handheld.breathing = 1.0;
            let shapes = [subject(id, DVec3::ZERO), subject(secondary, DVec3::Y)];
            let mut first = at(&doc, scene, 48);
            first.segment.cut_at_start = true;
            let next = at(&doc, scene, 49);
            let a = sample(&movement, &first, &params, &shapes, &[]);
            let b = sample(&movement, &next, &params, &shapes, &[]);
            let mut camera =
                MovementController::new(CameraId::from_u64(1), movement.config.clone())
                    .unwrap();
            let at_cut = camera.step_evaluated(SimTick(0), &a).unwrap();
            let enabled = camera.step_evaluated(SimTick(1), &b).unwrap();
            camera.reset(SimTick(0)).unwrap();
            camera.set_layer_mask(LayerMask::empty()).unwrap();
            let disabled = camera.step_evaluated(SimTick(1), &b).unwrap();
            assert_ne!(enabled.pose, disabled.pose, "{layer:?}");
            assert!(at_cut.history_invalidated);
            assert_eq!(at_cut.angular_velocity, DVec3::ZERO);
            assert!(!enabled.history_invalidated);
            if layer == LayerMask::WHIP_PAN {
                assert!(enabled.shutter_angle > params.shutter_angle);
            }
        }
    }
    #[test]
    fn supported_layers_have_independent_effects_and_disabled_controls() {
        let (doc, scene) = fixture_doc("layer controls", 851);
        let params = CameraParams::default();
        let base_layers = [
            LayerMask::ORBITAL,
            LayerMask::ARC_PAN,
            LayerMask::WHIP_PAN,
            LayerMask::DOLLY_ZOOM,
            LayerMask::CRANE,
            LayerMask::HANDHELD,
            LayerMask::TRAUMA,
            LayerMask::RACK_FOCUS,
            LayerMask::ADAPTIVE_FRAME,
            LayerMask::LEAD_FOLLOW,
            LayerMask::CONTINUITY,
            LayerMask::SPEED_RAMP,
            LayerMask::LENS,
            LayerMask::POST_PARAMS,
        ];
        for layer in base_layers {
            // A ramp needs a movement curve to drive. Both traces get the same arc.
            let carrier = if layer == LayerMask::SPEED_RAMP {
                LayerMask::ARC_PAN
            } else {
                LayerMask::empty()
            };
            let (mut authored, id) = adapter(layer | carrier);
            let other = NodeId::from_u128(501);
            authored.subjects.secondary = Some(other);
            authored.config.arc_pan.duration = exact(6);
            authored.config.arc_pan.easing = Easing::Linear;
            authored.config.whip_pan.duration = exact(6);
            authored.config.crane.duration = exact(6);
            authored.config.handheld.intensity = 1.0;
            authored.config.handheld.frequency = 1.0;
            authored.config.handheld.breathing = 1.0;
            authored.config.rack_focus.interpolation_duration = exact(2);
            authored.config.speed_ramp.min_scale = 2.0;
            authored.config.speed_ramp.max_scale = 2.0;
            authored.config.lens.transition_duration = exact(2);
            authored.config.lens.presets[0].focal_length = 75.0;
            authored.config.post_params.dof_focal_distance = 7.0;
            let corners = [DVec3::new(-3.0, -1.0, 10.0), DVec3::new(3.0, 1.0, 10.0)];
            let shapes = [
                SubjectGeometry {
                    velocity: DVec3::X * 2.0,
                    rigid_corners: &corners,
                    ..subject(id, DVec3::Z * 10.0)
                },
                subject(other, DVec3::new(0.0, 5.0, 10.0)),
            ];
            let params = CameraParams { focus_distance: exact(2), ..params.clone() };
            let impact = [MovementImpact {
                occurrence: anim_core::EventOccurrenceId::from_u128(2),
                origin: DVec2::ZERO,
                intensity: 1.0,
            }];
            let evaluate = |mask: LayerMask| {
                let mut authored = authored.clone();
                authored.config.active_layers = mask;
                let mut camera =
                    MovementController::new(CameraId::from_u64(1), authored.config.clone())
                        .unwrap();
                (0_i64..=2)
                    .map(|i| {
                        let base = at(&doc, scene, 48 + i);
                        let events = if i == 2 { &impact[..] } else { &[] };
                        camera
                            .step_evaluated(
                                SimTick(i),
                                &sample(&authored, &base, &params, &shapes, events),
                            )
                            .unwrap()
                    })
                    .collect::<Vec<_>>()
            };
            let enabled = evaluate(layer | carrier);
            let disabled = evaluate(carrier);
            let a = &enabled[2];
            let b = &disabled[2];
            let changed = match layer {
                LayerMask::ORBITAL
                | LayerMask::CRANE
                | LayerMask::HANDHELD
                | LayerMask::TRAUMA
                | LayerMask::ADAPTIVE_FRAME
                | LayerMask::LEAD_FOLLOW => a.pose.position != b.pose.position,
                LayerMask::ARC_PAN
                | LayerMask::WHIP_PAN
                | LayerMask::CONTINUITY
                | LayerMask::SPEED_RAMP => a.pose.rotation != b.pose.rotation,
                LayerMask::DOLLY_ZOOM => {
                    a.pose.position != b.pose.position && a.fov != b.fov
                }
                LayerMask::RACK_FOCUS => a.focus_distance != b.focus_distance,
                LayerMask::LENS => a.focal_length != b.focal_length,
                LayerMask::POST_PARAMS => a.dof_focal_distance != b.dof_focal_distance,
                _ => unreachable!(),
            };
            assert!(changed, "{layer:?} had no effect on its output");
            assert!(!a.history_invalidated, "{layer:?} introduced a cut");
            if carrier.is_empty() {
                assert_eq!(b.pose, CameraPose::default());
                assert_eq!(b.fov, params.fov_vertical);
                assert_eq!(b.focus_distance, params.focus_distance);
                assert_eq!(b.shutter_angle, params.shutter_angle);
            }
            if layer == LayerMask::TRAUMA {
                assert_eq!(enabled[1].pose.position, Vec3::ZERO);
            }
        }
    }

    #[test]
    fn rack_focus_uses_the_selected_authored_target() {
        let (doc, scene) = fixture_doc("focus selection", 852);
        let (mut authored, near) = adapter(LayerMask::RACK_FOCUS);
        let far = NodeId::from_u128(501);
        authored.config.rack_focus.easing = Easing::Linear;
        authored.config.rack_focus.interpolation_duration = exact(2);
        let shapes = [subject(near, DVec3::Z * 4.0), subject(far, DVec3::Z * 12.0)];
        let params = CameraParams { focus_distance: exact(2), ..Default::default() };
        for (id, midpoint, end) in [(near, 3, 4), (far, 7, 12)] {
            authored.focal_target = Some(id);
            let mut camera =
                MovementController::new(CameraId::from_u64(1), authored.config.clone())
                    .unwrap();
            for (i, expected) in [2, midpoint, end].into_iter().enumerate() {
                let base = at(&doc, scene, 48 + i as i64);
                let frame = camera
                    .step_evaluated(
                        SimTick(i as i64),
                        &sample(&authored, &base, &params, &shapes, &[]),
                    )
                    .unwrap();
                assert_eq!(frame.focus_distance, exact(expected));
            }
        }
    }

    #[test]
    fn actual_lens_values_survive_both_transition_endpoints() {
        let (doc, scene) = fixture_doc("lens endpoints", 853);
        let (mut authored, _) = adapter(LayerMask::LENS);
        authored.config.lens.transition_duration = exact(1);
        let params = CameraParams {
            fov_vertical: Rational::new(451, 7).unwrap(),
            shutter_angle: Rational::new(450, 7).unwrap(),
            ..Default::default()
        };
        let preset = &mut authored.config.lens.presets[0];
        preset.fov = Rational::new(401, 7).unwrap();
        preset.shutter_angle = Rational::new(480, 7).unwrap();
        let expected = [
            (params.fov_vertical, params.shutter_angle),
            (preset.fov, preset.shutter_angle),
        ];
        let mut camera =
            MovementController::new(CameraId::from_u64(1), authored.config.clone())
                .unwrap();
        for (i, (fov, shutter)) in expected.into_iter().enumerate() {
            let base = at(&doc, scene, 48 + i as i64);
            let frame = camera
                .step_evaluated(
                    SimTick(i as i64),
                    &sample(&authored, &base, &params, &[], &[]),
                )
                .unwrap();
            assert_eq!((frame.fov, frame.shutter_angle), (fov, shutter));
        }
    }

    #[test]
    fn a_same_camera_cut_clears_linear_and_angular_velocity_after_motion() {
        let (doc, scene) = fixture_doc("same camera cut", 854);
        let (authored, _) = adapter(LayerMask::empty());
        let params = CameraParams::default();
        let mut camera =
            MovementController::new(CameraId::from_u64(1), authored.config.clone())
                .unwrap();
        for i in 0_i64..=2 {
            let mut base = at(&doc, scene, 48 + i);
            base.base_pose.position.x = i as f32;
            base.base_pose.roll = i as f64 * 0.125;
            if i == 2 {
                base.segment.start = fp(50);
                base.segment.cut_at_start = true;
            }
            let frame = camera
                .step_evaluated(SimTick(i), &sample(&authored, &base, &params, &[], &[]))
                .unwrap();
            assert_eq!(frame.history_invalidated, i != 1);
            if i == 1 {
                assert_eq!(frame.velocity, DVec3::X * 24.0);
                assert!(frame.angular_velocity.abs_diff_eq(DVec3::Z * 3.0, 1e-8));
            } else {
                assert_eq!(frame.velocity, DVec3::ZERO);
                assert_eq!(frame.angular_velocity, DVec3::ZERO);
            }
        }
    }
}
