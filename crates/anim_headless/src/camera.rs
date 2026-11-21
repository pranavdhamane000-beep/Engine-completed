use anim_camera::params::ProjectionMode;
use anim_camera::track::{interpolate_camera_keys, CameraKeyframe};
use anim_camera::{CameraParams, CameraPose, Easing};
use anim_core::{FramePos, Rational};
use anim_export::{ExportError, ExportResult};
use anim_project::schema::camera::{
    AuthoredCamera, CameraKey, ProjectionMode as AuthoredProjection,
};
use anim_render::camera::CameraView;
use glam::{Mat4, Quat, Vec3};

pub(crate) fn sample(
    camera: &AuthoredCamera,
    at: FramePos,
    aspect: Rational,
) -> ExportResult<CameraView> {
    let to_key = |key: &CameraKey| CameraKeyframe {
        time: key.at,
        position: Vec3::from_array(key.position),
        rotation: Quat::from_array(key.rotation).normalize(),
        roll: f64::from(key.roll),
        fov_vertical: key.fov_vertical,
        easing: match key.easing {
            anim_project::Easing::Linear => Easing::Linear,
            anim_project::Easing::Step => Easing::Step,
            anim_project::Easing::Smooth => Easing::EaseInOut,
        },
    };
    let next = camera.keys.partition_point(|key| key.at < at);
    let key =
        match (next.checked_sub(1).and_then(|i| camera.keys.get(i)), camera.keys.get(next))
        {
            (Some(left), Some(right)) => {
                interpolate_camera_keys(&to_key(left), &to_key(right), at)
            }
            (Some(key), None) | (None, Some(key)) => to_key(key),
            (None, None) => {
                return Err(ExportError::Camera("camera track has no sample".into()))
            }
        };
    let pose = CameraPose {
        position: key.position,
        rotation: key.rotation,
        roll: key.roll,
        ..CameraPose::default()
    };
    let projection = match camera.projection {
        AuthoredProjection::Perspective => ProjectionMode::Perspective,
        AuthoredProjection::Orthographic => ProjectionMode::Orthographic,
    };
    let params = CameraParams {
        projection,
        fov_vertical: key.fov_vertical,
        ortho_size: camera.ortho_height,
        near: f64::from(camera.near),
        far: f64::from(camera.far),
        ..CameraParams::default()
    };
    let view = anim_camera::view_matrix(&pose);
    let projection = anim_camera::projection_matrix(&params, aspect)
        .map_err(|e| ExportError::Camera(e.to_string()))?;
    // Scene cameras look along local +Z. The lens helper projects -Z
    // into WGPU's [0, 1] depth range.
    let view_proj = projection * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0)) * view;
    if !view_proj.is_finite() {
        return Err(ExportError::Camera("nonfinite view projection".into()));
    }
    Ok(CameraView {
        view_proj,
        view,
        close_up: camera.close_up,
        perspective: camera.projection == AuthoredProjection::Perspective,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_sample_uses_output_aspect_and_clips_face_bounds() {
        let mut camera = AuthoredCamera {
            projection: AuthoredProjection::Perspective,
            ortho_height: Rational::new(10, 1).unwrap(),
            near: 1.0,
            far: 30.0,
            close_up: true,
            keys: vec![CameraKey {
                at: FramePos::zero(),
                position: [0.0, 0.0, -5.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.0,
                fov_vertical: Rational::new(90, 1).unwrap(),
                easing: anim_project::Easing::Linear,
            }],
        };
        for (width, height) in [(16, 9), (9, 16)] {
            let aspect = Rational::new(width, height).unwrap();
            let view = sample(&camera, FramePos::zero(), aspect).unwrap();
            let point = view.view_proj.project_point3(Vec3::new(1.0, 1.0, 0.0));
            assert!((point.x - 0.2 / aspect.to_f64() as f32).abs() < 1e-5);
            assert!((point.y - 0.2).abs() < 1e-5);
            assert!((0.0..1.0).contains(&point.z));
            assert!((view.screen_height(Mat4::IDENTITY) - 0.2).abs() < 1e-5);
            for hidden in [Vec3::new(30.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -4.5)] {
                assert_eq!(view.screen_height(Mat4::from_translation(hidden)), 0.0);
            }
            let crossing = Mat4::from_translation(Vec3::new(0.0, 0.0, -4.0))
                * Mat4::from_rotation_x(0.5);
            assert!((0.0..=1.0).contains(&view.screen_height(crossing)));
        }
        camera.keys[0].position[0] = 1.0;
        let view =
            sample(&camera, FramePos::zero(), Rational::new(16, 9).unwrap()).unwrap();
        assert_eq!(view.face_side(Mat4::IDENTITY), 1);
        assert_eq!(view.face_side(Mat4::from_rotation_z(std::f32::consts::PI)), 0);
    }
}
