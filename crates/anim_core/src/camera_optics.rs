//! Typed camera optics passed from movement evaluation to pixel consumers.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraFocus {
    /// Positive distance from the camera eye, in world units.
    pub distance: f64,
    /// Coefficient in pixels for the relative focus error. Zero bypasses DoF.
    pub aperture_gain: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraOptics {
    /// None preserves the renderer's pinned motion profile; zero is sharp.
    pub shutter_degrees: Option<f64>,
    pub focus: Option<CameraFocus>,
    pub motion_history_valid: bool,
}

/// Camera effects available at the current interactive preview budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraPostQuality {
    Full,
    MotionOnly,
    Disabled,
}

impl CameraPostQuality {
    pub fn from_preview_effect_level(level: u8) -> Self {
        match level {
            0 => Self::Disabled,
            1 => Self::MotionOnly,
            _ => Self::Full,
        }
    }
}
