use anim_camera::authored::sample_authored_camera;
use anim_core::{FramePos, Rational};
use anim_playback::{PlaybackError, PlaybackResult};
use anim_project::schema::camera::AuthoredCamera;
use anim_render::camera::CameraView;

pub(crate) fn sample(
    camera: &AuthoredCamera,
    at: FramePos,
    aspect: Rational,
) -> PlaybackResult<CameraView> {
    let sampled = sample_authored_camera(camera, at, aspect)
        .map_err(|error| PlaybackError::Camera(error.to_string()))?;
    Ok(CameraView {
        view_proj: sampled.view_proj,
        view: sampled.view,
        close_up: camera.close_up,
        perspective: sampled.params.projection
            == anim_camera::params::ProjectionMode::Perspective,
        optics: sampled.optics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::camera::{CameraKey, ProjectionMode};

    #[test]
    fn wrapper_preserves_shared_matrices_and_camera_metadata() {
        let camera = AuthoredCamera {
            plan: None,
            projection: ProjectionMode::Perspective,
            ortho_height: Rational::new(10, 1).unwrap(),
            near: 1.0,
            far: 30.0,
            close_up: true,
            movement: None,
            keys: vec![CameraKey {
                at: FramePos::zero(),
                position: [1.0, 0.0, -5.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                roll: 0.25,
                fov_vertical: Rational::new(90, 1).unwrap(),
                easing: anim_project::Easing::Linear,
            }],
        };
        let aspect = Rational::new(9, 16).unwrap();
        let view = sample(&camera, FramePos::zero(), aspect).unwrap();
        let shared = sample_authored_camera(&camera, FramePos::zero(), aspect).unwrap();
        assert_eq!(view.view, shared.view);
        assert_eq!(view.view_proj, shared.view_proj);
        assert!(view.close_up);
        assert!(view.perspective);
    }
}
