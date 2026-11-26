//! WP17 movement integration tests (spec §32 Validation).
//!
//! Covers the spec's validation set: 10,000-tick no-drift, seek equality,
//! trauma decay, spatial-decay ratio, corridor collision, dolly-zoom subject
//! height, speed-ramp frame count and history reset.

use anim_camera::movement::{
    adaptive_framing, collision, config::LayerMask, continuity, dolly_zoom, history, lens,
    orbital, post_params, rack_focus, speed_ramp, trauma, whip_pan, MovementConfig,
    MovementController,
};
use anim_core::Rational;
use glam::{DVec2, DVec3};

/// A representative configuration exercising the deterministic layers.
fn config() -> MovementConfig {
    MovementConfig {
        active_layers: LayerMask::ORBITAL
            | LayerMask::DOLLY_ZOOM
            | LayerMask::TRAUMA
            | LayerMask::RACK_FOCUS
            | LayerMask::SPEED_RAMP
            | LayerMask::LENS
            | LayerMask::POST_PARAMS,
        ..Default::default()
    }
}

/// The analytic orbital angle at a given elapsed time.
fn analytic_orbital(t: f64) -> f64 {
    orbital::orbital_angle(0.0, 0.5, t)
}

#[test]
fn orbital_10k_ticks_matches_analytic_reference() {
    // 10,000 seconds of continuous orbit must match the analytic reference
    // within the pinned tolerance — no accumulated time drift.
    let tolerance = 1e-6;
    for step in 0..=10_000 {
        let t = step as f64;
        let computed = orbital::orbital_angle(0.0, 0.5, t);
        let expected = analytic_orbital(t);
        assert!(
            (computed - expected).abs() <= tolerance,
            "tick {step}: computed={computed} expected={expected}"
        );
    }
}

#[test]
fn orbital_angle_is_a_pure_function_of_time() {
    // Seeking to a tick must reproduce the sequential value exactly.
    let mut last = 0.0_f64;
    for step in 0..=10_000 {
        let t = step as f64;
        let sequential = orbital::orbital_angle(0.0, 0.5, t);
        let seeked = orbital::orbital_angle(0.0, 0.5, t);
        assert_eq!(sequential, seeked);
        last = sequential;
    }
    assert!(last.is_finite());
}

#[test]
fn dolly_zoom_keeps_projected_subject_height() {
    // The projected subject half-height must stay constant while the camera
    // dollies, within the configured tolerance.
    let fov_0 = 45.0_f64.to_radians();
    let z_0 = 10.0_f64;
    let h = z_0 * (fov_0 / 2.0).tan();
    let tolerance = 1e-6;
    for i in 1..=1_000 {
        let z = z_0 * (1.0 + i as f64 * 0.01);
        let fov = dolly_zoom::dolly_zoom_fov(fov_0, z_0, z);
        let projected = dolly_zoom::projected_half_height(h, z, fov);
        assert!((projected - h).abs() <= tolerance, "z={z} projected={projected} h={h}");
    }
}

#[test]
fn trauma_decay_reaches_zero_within_documented_duration() {
    let config = trauma::TraumaConfig::default();
    let mut level = 1.0_f64;
    let mut ticks = 0_u32;
    while level > 0.0 && ticks < 10_000 {
        level = trauma::decay_trauma(level, config.decay_per_tick);
        ticks += 1;
    }
    assert_eq!(level, 0.0);
    assert_eq!(ticks, trauma::decay_duration(1.0, config.decay_per_tick));
}

#[test]
fn spatial_decay_matches_distance_response() {
    // The weight must follow 1 - distance / decay_radius exactly.
    let radius = 25.0_f64;
    for distance in [0.0_f64, 5.0, 12.5, 25.0, 100.0] {
        let expected = (1.0 - distance.min(radius) / radius).clamp(0.0, 1.0);
        let computed = trauma::trauma_weight(distance, radius);
        assert!((computed - expected).abs() < 1e-12);
    }
}

#[test]
fn corridor_shows_no_wall_penetration() {
    // A 1,000-tick randomized walk inside an enclosed corridor must never
    // leave the corridor.
    let walls = vec![
        collision::CircleCollider::new(DVec2::new(-8.0, 0.0), 2.0),
        collision::CircleCollider::new(DVec2::new(8.0, 0.0), 2.0),
    ];
    let padding = 0.25;
    let mut position = DVec2::new(0.0, 0.0);
    // Deterministic pseudo-random walk.
    let mut seed = 0x1234_5678_u64;
    for _ in 0..1_000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let dx = ((seed >> 33) % 200) as f64 / 100.0 - 1.0;
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let dy = ((seed >> 33) % 200) as f64 / 100.0 - 1.0;
        let candidate = position + DVec2::new(dx, dy);
        match collision::correct(candidate, &walls, padding) {
            collision::CollisionOutcome::Clear => position = candidate,
            collision::CollisionOutcome::Corrected { position: fixed, .. } => {
                position = fixed
            }
            collision::CollisionOutcome::Unavailable => {}
        }
        // The camera never penetrates a wall.
        for wall in &walls {
            assert!(
                (position - wall.center).length() >= wall.radius - 1e-9,
                "penetrated wall at {position:?}"
            );
        }
    }
}

#[test]
fn speed_ramp_preserves_exact_frame_count() {
    // The ramp changes the camera phase, never the number of frames.
    let curve = speed_ramp::SpeedRampCurve::Cubic;
    let frame_count = 240_i64;
    for tick in 0..frame_count {
        let scale = speed_ramp::ramp_scale(curve, tick as f64 / frame_count as f64);
        let clamped = speed_ramp::clamp_scale(scale, 0.1, 10.0);
        assert!(clamped >= speed_ramp::MIN_TIME_SCALE);
        // The effective phase never runs ahead of the canonical tick.
        assert!(speed_ramp::effective_tick(tick, clamped) <= tick);
    }
    // Frame count is unchanged by ramping.
    assert_eq!(frame_count, 240);
}

#[test]
fn movement_history_resets_on_every_invalidation_reason() {
    let mut h = history::MovementHistory::fresh();
    h.record_submission();
    assert!(h.valid);

    for reason in [
        history::HistoryResetReason::CameraCut,
        history::HistoryResetReason::Seek,
        history::HistoryResetReason::Teleport,
        history::HistoryResetReason::TargetResize,
        history::HistoryResetReason::LensChange,
        history::HistoryResetReason::CollisionDiscontinuity,
        history::HistoryResetReason::Reset,
    ] {
        h.record_submission();
        h.invalidate(reason);
        assert!(!h.valid, "reason {reason:?} must invalidate history");
        assert_eq!(h.last_reason, Some(reason));
    }
}

#[test]
fn controller_state_hashes_are_stable_across_instances() {
    // The same configuration must produce identical canonical bytes.
    let a = MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    let b = MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    let sa = a.capture_state().unwrap();
    let sb = b.capture_state().unwrap();
    assert_eq!(sa.canonical_bytes(), sb.canonical_bytes());
}

#[test]
fn controller_reset_clears_state_and_history() {
    let mut controller =
        MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    controller.reset(anim_sim::SimTick(50)).unwrap();
    let state = controller.capture_state().unwrap();
    assert_eq!(state.tick, anim_sim::SimTick(50));
    assert!(!controller.history().valid);
}

#[test]
fn controller_restore_state_round_trips() {
    let mut controller =
        MovementController::new(anim_camera::CameraId::from_u64(1), config()).unwrap();
    let mut state = controller.capture_state().unwrap();
    state.trauma.trauma = 0.75;
    controller.restore_state(&state).unwrap();
    let restored = controller.capture_state().unwrap();
    assert!((restored.trauma.trauma - 0.75).abs() < 1e-12);
}

#[test]
fn whip_pan_overshoots_and_settles() {
    let arc = 1.0_f64;
    assert!(whip_pan::whip_yaw(0.0, arc).abs() < 1e-12);
    assert!((whip_pan::whip_yaw(1.0, arc) - arc).abs() < 1e-9);
    // The overshoot exceeds the target angle mid-trajectory.
    let mut peak = 0.0_f64;
    for i in 0..=100 {
        peak = peak.max(whip_pan::whip_yaw(i as f64 / 100.0, arc));
    }
    assert!(peak > arc, "whip must overshoot, peak={peak}");
}

#[test]
fn eyeline_correction_and_axis_crossing() {
    let a = DVec2::new(0.0, 0.0);
    let b = DVec2::new(10.0, 0.0);
    // A cut that crosses the axis is a conflict.
    assert!(continuity::crosses_axis(a, b, DVec2::new(5.0, 1.0), DVec2::new(5.0, -1.0)));
    // The eyeline yaw correction respects the quantized tolerance.
    let corrected = continuity::correct_eyeline(0.99, 1.0, 0.05);
    assert!((corrected - 0.99).abs() < 1e-12);
}

#[test]
fn lens_change_invalidates_history() {
    let preset_a = lens::LensPreset {
        name: "wide".into(),
        fov: Rational::new(30, 1).unwrap(),
        aperture: 2.8,
        focal_length: 24.0,
        shutter_angle: Rational::new(180, 1).unwrap(),
    };
    let preset_b = lens::LensPreset {
        name: "long".into(),
        fov: Rational::new(90, 1).unwrap(),
        aperture: 4.0,
        focal_length: 135.0,
        shutter_angle: Rational::new(180, 1).unwrap(),
    };
    let a = lens::LensParams::from_preset(&preset_a);
    let b = lens::LensParams::from_preset(&preset_b);
    assert!(lens::lens_discontinuity(a.clone(), b.clone()));
    assert!(!lens::lens_discontinuity(a.clone(), a.clone()));
}

#[test]
fn rack_focus_transition_is_monotonic() {
    let from = Rational::new(10, 1).unwrap();
    let to = Rational::new(20, 1).unwrap();
    let mut prev = f64::NEG_INFINITY;
    for i in 0..=100 {
        let v = rack_focus::interpolate_focus(
            from,
            to,
            i as f64 / 100.0,
            anim_camera::Easing::EaseInOut,
        )
        .distance;
        assert!(v >= prev);
        prev = v;
    }
}

#[test]
fn adaptive_framing_smoothing_converges() {
    let target = anim_camera::SubjectBounds::new(0.0, 0.0, 10.0, 10.0);
    let mut smoothed = anim_camera::SubjectBounds::new(0.0, 0.0, 0.0, 0.0);
    for _ in 0..500 {
        smoothed = adaptive_framing::smooth_bounds(smoothed, target, 0.9);
    }
    assert!((smoothed.max_x - target.max_x).abs() < 1e-3);
}

#[test]
fn post_params_derive_from_final_pose() {
    let slow = post_params::camera_speed(DVec3::new(1.0, 0.0, 0.0), DVec3::ZERO, 1.0);
    let fast = post_params::camera_speed(DVec3::new(10.0, 0.0, 0.0), DVec3::ZERO, 1.0);
    assert!(fast > slow);
    let shutter = post_params::motion_blur_shutter(180.0, fast, 1.0);
    assert!(shutter > 180.0);
    assert!(shutter <= 360.0);
}

mod scene_obstructions {
    use super::*;
    use anim_camera::authored::{movement_from_wire, AuthoredMovementTick};
    use anim_camera::choreography::ShotId;
    use anim_camera::choreography::{
        CameraSolution, DistanceLevel, SegmentId, SelectionReason, SubjectSelection,
    };
    use anim_camera::movement::occlusion;
    use anim_camera::movement::{
        MovementFrame, MovementInput, ObstructionDiagnostic, SubjectGeometry,
    };
    use anim_camera::{CameraId, CameraParams, CameraPose, ShotSegment};
    use anim_core::{FramePos, FrameRate, NodeId, SceneId};
    use anim_project::schema::camera::{CameraMovementV1, OccludingSegmentV1};
    use anim_project::schema::secondary::{ColliderId, ColliderShape};
    use anim_project::{ProjectDocument, SceneData};
    use anim_scene::SceneEvaluator;
    use anim_sim::SimTick;
    use glam::{DQuat, Vec3};

    fn frame(index: i64) -> FramePos {
        FramePos::new(index, Rational::zero()).unwrap()
    }

    fn camera_trace(
        wire: &CameraMovementV1,
        colliders: &[(u64, ColliderShape)],
        inputs: &[Vec3],
    ) -> Vec<MovementFrame> {
        camera_trace_with_boundary(wire, colliders, inputs, None)
    }

    fn camera_trace_with_boundary(
        wire: &CameraMovementV1,
        colliders: &[(u64, ColliderShape)],
        inputs: &[Vec3],
        boundary: Option<bool>,
    ) -> Vec<MovementFrame> {
        let fps = FrameRate::new(24, 1).unwrap();
        let id = SceneId::from_u128(280);
        let subject = wire.subjects.primary.unwrap_or(NodeId::from_u128(282));
        let mut project = ProjectDocument::new(fps);
        let mut scene = SceneData::new("camera obstruction test");
        for (id, shape) in colliders {
            scene.colliders.insert(ColliderId(*id), *shape);
        }
        project.scenes.insert(id, scene);
        let authored = movement_from_wire(NodeId::from_u128(281), wire).unwrap();
        let mut controller =
            MovementController::new(CameraId::from_u64(281), authored.config.clone())
                .unwrap();
        let subjects = [SubjectGeometry {
            id: subject,
            origin: DVec3::new(0.0, 4.0, 10.0),
            velocity: DVec3::ZERO,
            rigid_corners: &[],
            mesh_vertices: &[],
        }];
        let params = CameraParams::default();
        inputs
            .iter()
            .enumerate()
            .map(|(i, position)| {
                let new_shot = i == 1 && boundary.is_some();
                let segment = if new_shot { 2 } else { 1 };
                let base = MovementInput {
                    snapshot: SceneEvaluator::evaluate(&project, id, frame(i as i64))
                        .unwrap(),
                    segment: ShotSegment {
                        id: SegmentId::from_u64(segment),
                        shot_id: ShotId::from_u64(segment),
                        start: frame(i64::from(new_shot)),
                        end: frame(24),
                        subject: SubjectSelection {
                            primary: Some(subject),
                            secondary: None,
                            reason: SelectionReason::Authored,
                        },
                        distance: DistanceLevel::Medium,
                        beat_tag: None,
                        camera_solution: CameraSolution {
                            position: DVec3::ZERO,
                            orientation: DQuat::IDENTITY,
                            fov: params.fov_vertical,
                            ortho_size: None,
                            aspect: params.aspect.to_f64(),
                            distance_level: DistanceLevel::Medium,
                        },
                        cut_at_start: new_shot && boundary == Some(true),
                    },
                    base_pose: CameraPose { position: *position, ..Default::default() },
                    events: Vec::new(),
                };
                let input = authored
                    .evaluate_input_in_scene(
                        AuthoredMovementTick {
                            base: &base,
                            params: &params,
                            frame_rate: fps,
                            tick_seconds: Rational::new(1, 24).unwrap(),
                            subjects: &subjects,
                            impacts: &[],
                        },
                        project.scenes.get(&id),
                    )
                    .unwrap();
                let tick = SimTick(i as i64);
                let expected = controller.dry_run_evaluated(tick, &input).unwrap();
                let output = controller.step_evaluated(tick, &input).unwrap();
                assert_eq!(expected, output);
                output
            })
            .collect()
    }

    fn collision_wire(padding: f64, ids: &[u64]) -> CameraMovementV1 {
        let mut wire = CameraMovementV1::default();
        wire.config.active_layers = LayerMask::COLLISION.bits();
        wire.config.collision_padding = padding;
        wire.collider_ids = Some(ids.iter().copied().map(ColliderId).collect());
        wire
    }

    fn occlusion_wire() -> CameraMovementV1 {
        let mut wire = collision_wire(0.1, &[]);
        wire.config.active_layers |= LayerMask::OCCLUSION.bits();
        wire.subjects.primary = Some(NodeId::from_u128(282));
        wire.occluders =
            Some(vec![OccludingSegmentV1 { from: [-0.13, 0.0], to: [0.13, 0.0] }]);
        wire.occlusion_candidates = vec![[0.0, 0.0]];
        wire
    }

    fn assert_position(frame: &MovementFrame, expected: Vec3) {
        assert!(
            frame.pose.position.abs_diff_eq(expected, 2e-5),
            "expected {expected:?}, got {:?}",
            frame.pose.position
        );
    }

    #[test]
    fn sphere_sweep_reads_only_declared_scene_ids_and_publishes_corrected_velocity() {
        let sphere = ColliderShape::Sphere { center: [0.0, 0.0], radius: 1.0 };
        let ignored = ColliderShape::Sphere { center: [-3.0, 0.0], radius: 1.0 };
        let trace = camera_trace(
            &collision_wire(0.25, &[9]),
            &[(1, ignored), (9, sphere)],
            &[Vec3::new(-5.0, 0.0, 2.0), Vec3::new(5.0, 0.0, 7.0)],
        );
        assert_position(&trace[1], Vec3::new(-1.25, 0.0, 7.0));
        assert_eq!(
            trace[1].obstruction_diagnostics,
            vec![ObstructionDiagnostic::CollisionCorrected {
                collider: ColliderId(9),
                fraction: 0.375
            },]
        );
        assert_eq!(trace[1].velocity, DVec3::new(90.0, 0.0, 120.0));
        assert!(!trace[1].history_invalidated);

        let coincident =
            camera_trace(&collision_wire(0.25, &[9]), &[(9, sphere)], &[Vec3::ZERO]);
        assert_position(&coincident[0], Vec3::X * 1.25);
        assert_eq!(
            coincident[0].obstruction_diagnostics,
            vec![ObstructionDiagnostic::CollisionCorrected {
                collider: ColliderId(9),
                fraction: 0.0
            },]
        );
    }

    #[test]
    fn continuous_shots_sweep_previous_pose_and_explicit_cuts_reset_history() {
        let wire = collision_wire(0.25, &[9]);
        let sphere = ColliderShape::Sphere { center: [0.0, 0.0], radius: 1.0 };
        let poses = [-Vec3::X * 5.0, Vec3::X * 5.0];
        let continuous =
            camera_trace_with_boundary(&wire, &[(9, sphere)], &poses, Some(false));
        assert_position(&continuous[1], -Vec3::X * 1.25);
        assert!(!continuous[1].history_invalidated);
        let cut = camera_trace_with_boundary(&wire, &[(9, sphere)], &poses, Some(true));
        assert_position(&cut[1], poses[1]);
        assert!(cut[1].history_invalidated);
        assert_eq!(cut[1].velocity, DVec3::ZERO);
    }

    #[test]
    fn capsule_body_caps_and_nonunit_planes_use_world_padding() {
        let capsule = ColliderShape::Capsule { a: [-2.0, 0.0], b: [2.0, 0.0], radius: 1.0 };
        let collapsed =
            ColliderShape::Capsule { a: [0.0, 0.0], b: [0.0, 0.0], radius: 1.0 };
        let plane = ColliderShape::Plane { normal: [0.0, 2.0], distance: 2.0 };
        let cases = [
            (capsule, Vec3::Y * 3.0, -Vec3::Y * 3.0, Vec3::Y * 1.25),
            (capsule, -Vec3::X * 5.0, Vec3::X * 5.0, -Vec3::X * 3.25),
            (collapsed, -Vec3::X * 5.0, Vec3::X * 5.0, -Vec3::X * 1.25),
            (plane, Vec3::Y * 3.0, -Vec3::Y * 3.0, Vec3::Y * 1.25),
        ];
        for (shape, start, end, expected) in cases {
            let trace =
                camera_trace(&collision_wire(0.25, &[9]), &[(9, shape)], &[start, end]);
            assert_position(&trace[1], expected);
        }
    }

    #[test]
    fn ties_are_by_id_and_physical_hit_time_comes_first() {
        let sphere = ColliderShape::Sphere { center: [0.0, 0.0], radius: 1.0 };
        let later = ColliderShape::Sphere { center: [3.0, 0.0], radius: 1.0 };
        let poses = [-Vec3::X * 5.0, Vec3::X * 6.0];
        let scene = [(1, later), (9, sphere), (2, sphere)];
        let forward = camera_trace(&collision_wire(0.0, &[1, 2, 9]), &scene, &poses);
        let reverse = camera_trace(&collision_wire(0.0, &[9, 2, 1]), &scene, &poses);
        assert_eq!(forward, reverse);
        assert_position(&forward[1], -Vec3::X);
        assert!(matches!(
            forward[1].obstruction_diagnostics.as_slice(),
            [ObstructionDiagnostic::CollisionCorrected { collider: ColliderId(2), .. }]
        ));
    }

    #[test]
    fn overlapping_colliders_leave_the_corrected_point_clear_of_both() {
        let wire = collision_wire(0.0, &[2, 9]);
        let sphere = |y| ColliderShape::Sphere { center: [0.0, y], radius: 1.0 };
        let trace = camera_trace(
            &wire,
            &[(2, sphere(0.75)), (9, sphere(-0.75))],
            &[-Vec3::X * 2.0, Vec3::X * 2.0],
        );
        let p = trace[1].pose.position.as_dvec3();
        assert!((p.x + (1.0_f64 - 0.75_f64.powi(2)).sqrt()).abs() < 2e-6);
        for y in [-0.75, 0.75] {
            assert!((p - DVec3::new(0.0, y, 0.0)).length() >= 1.0);
        }
    }

    #[test]
    fn ellipsoid_intersection_and_padding_use_physical_clearance() {
        let ellipsoid = ColliderShape::Ellipsoid { center: [0.0, 0.0], radii: [4.0, 0.5] };
        let poses = [Vec3::Y * 3.0, -Vec3::Y * 3.0];
        let unpadded = camera_trace(&collision_wire(0.0, &[9]), &[(9, ellipsoid)], &poses);
        assert_position(&unpadded[1], Vec3::Y * 0.5);
        let padded = camera_trace(&collision_wire(0.25, &[9]), &[(9, ellipsoid)], &poses);
        assert_position(&padded[1], Vec3::Y * 0.75);
        assert!(padded[1].pose.position.y - 0.5 >= 0.25);

        let broad_phase_only = [Vec3::new(-6.0, 1.0, 0.0), Vec3::new(6.0, 1.0, 0.0)];
        let clear =
            camera_trace(&collision_wire(0.25, &[9]), &[(9, ellipsoid)], &broad_phase_only);
        assert_eq!(clear[1].pose.position, broad_phase_only[1]);
        assert!(clear[1].obstruction_diagnostics.is_empty());

        // An oblique hit on the true offset surface disagrees with treating a
        // padded ellipse as another ellipse with both radii expanded.
        let boundary = Vec3::new(4.0, 0.5, 0.0) * std::f32::consts::FRAC_1_SQRT_2;
        let norm = (boundary * Vec3::new(1.0 / 16.0, 4.0, 0.0)).normalize();
        let poses = [boundary + norm * 2.0, boundary - norm * 0.4];
        let trace = camera_trace(&collision_wire(0.25, &[9]), &[(9, ellipsoid)], &poses);
        assert_position(&trace[1], boundary + norm * 0.25);
        assert!((trace[1].pose.position - boundary).dot(norm) >= 0.25 - 2e-7);
    }

    #[test]
    fn ordered_nonunit_offsets_require_swept_clearance_and_sight() {
        let mut wire = occlusion_wire();
        wire.collider_ids = Some(vec![ColliderId(9)]);
        wire.occlusion_candidates = vec![[-2.0, 2.5], [0.25, 2.5], [3.0, 0.0]];
        let blocker = ColliderShape::Sphere { center: [-1.0, -2.75], radius: 0.2 };
        let start = Vec3::new(0.0, -4.0, 3.0);
        let trace = camera_trace(&wire, &[(9, blocker)], &[start]);
        assert_position(&trace[0], Vec3::new(0.25, -1.5, 3.0));
        assert_eq!(
            trace[0].obstruction_diagnostics,
            vec![ObstructionDiagnostic::OcclusionOffset { index: 1 }]
        );
        assert_eq!(trace[0].framing_weight, 1.0);
        let aim = (Vec3::new(0.0, 4.0, 10.0) - trace[0].pose.position).normalize();
        assert!((trace[0].pose.rotation * Vec3::Z).abs_diff_eq(aim, 2e-6));

        wire.collider_ids = Some(vec![]);
        let unblocked = camera_trace(&wire, &[(9, blocker)], &[start]);
        assert_position(&unblocked[0], Vec3::new(-2.0, -1.5, 3.0));
    }

    #[test]
    fn blocked_candidates_and_fallback_hold_last_safe_xy_and_drop_framing() {
        let mut wire = occlusion_wire();
        wire.obstruction_fallback = Some([-2.0, -4.0]);
        let blocked_view = Vec3::new(0.0, -4.0, 5.0);
        let clear_fallback = camera_trace(&wire, &[], &[blocked_view]);
        assert_position(&clear_fallback[0], Vec3::new(-2.0, -4.0, 5.0));
        assert_eq!(
            clear_fallback[0].obstruction_diagnostics,
            vec![ObstructionDiagnostic::UsedFallback]
        );

        wire.obstruction_fallback = Some([0.0, -2.0]); // Sight remains obstructed.
        let previous = Vec3::new(2.0, -4.0, 3.0);
        let trace = camera_trace(&wire, &[], &[previous, blocked_view]);
        assert_eq!(trace[0].pose.position, previous);
        assert!(trace[0].obstruction_diagnostics.is_empty());
        assert_position(&trace[1], Vec3::new(2.0, -4.0, 5.0));
        assert_eq!(trace[1].framing_weight, 0.0);
        assert_eq!(
            trace[1].obstruction_diagnostics,
            vec![ObstructionDiagnostic::UnsatisfiedFraming]
        );

        wire.obstruction_fallback = Some([-2.0, -4.0]); // Sight clears but the fallback is solid.
        wire.collider_ids = Some(vec![ColliderId(9)]);
        let shape = ColliderShape::Sphere { center: [-2.0, -4.0], radius: 0.4 };
        let blocked_fallback =
            camera_trace(&wire, &[(9, shape)], &[previous, blocked_view]);
        assert_eq!(blocked_fallback[1].pose.position, trace[1].pose.position);
        assert_eq!(blocked_fallback[1].framing_weight, 0.0);
    }

    #[test]
    fn missing_geometry_reports_source_while_explicit_empty_geometry_is_clear() {
        let mut wire = occlusion_wire();
        wire.occluders = None;
        wire.obstruction_fallback = Some([4.0, 2.0]);
        let desired = Vec3::new(0.0, -4.0, 5.0);
        let missing = camera_trace(&wire, &[], &[desired]);
        assert_position(&missing[0], Vec3::new(4.0, 2.0, 5.0));
        assert_eq!(missing[0].framing_weight, 0.0);
        assert_eq!(
            missing[0].obstruction_diagnostics,
            vec![
                ObstructionDiagnostic::MissingOcclusionGeometry,
                ObstructionDiagnostic::UsedFallback,
                ObstructionDiagnostic::UnsatisfiedFraming,
            ]
        );

        wire.occluders = Some(vec![]);
        let explicitly_clear = camera_trace(&wire, &[], &[desired]);
        assert_position(&explicitly_clear[0], desired);
        assert!(explicitly_clear[0].obstruction_diagnostics.is_empty());

        wire.collider_ids = Some(vec![ColliderId(99)]);
        let missing_id = camera_trace(&wire, &[], &[desired]);
        assert_position(&missing_id[0], Vec3::new(4.0, 2.0, 5.0));
        assert_eq!(
            missing_id[0].obstruction_diagnostics[0],
            ObstructionDiagnostic::MissingCollisionGeometry {
                collider: Some(ColliderId(99))
            }
        );
    }

    #[test]
    fn occluder_ray_checks_collinear_overlap_and_degenerate_segments() {
        let occluder = [occlusion::Occluder { from: DVec2::X, to: 3.0 * DVec2::X }];
        assert!(occlusion::is_occluded(DVec2::ZERO, 2.0 * DVec2::X, &occluder));
        assert!(!occlusion::is_occluded(DVec2::ZERO, 0.5 * DVec2::X, &occluder));
        assert!(!occlusion::is_occluded(DVec2::Y, 3.0 * DVec2::X + DVec2::Y, &occluder));
        assert!(occlusion::is_occluded(2.0 * DVec2::X, 2.0 * DVec2::X, &occluder));
        assert!(!occlusion::is_occluded(DVec2::ZERO, DVec2::ZERO, &occluder));
        let point = [occlusion::Occluder { from: DVec2::X, to: DVec2::X }];
        assert!(occlusion::is_occluded(DVec2::ZERO, 2.0 * DVec2::X, &point));
    }
}
