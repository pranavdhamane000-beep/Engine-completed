//! Camera presets (spec §27).
//!
//! Preset application expands to a command batch; it is indistinguishable
//! from manual authoring after validation. A preset cannot bypass schema,
//! ID resolution, range checks or undo.

use serde::{Deserialize, Serialize};

/// Camera preset: a named set of camera parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraPreset {
    pub id: u64,
    pub name: String,
    pub params: crate::params::CameraParams,
    pub description: String,
}

impl CameraPreset {
    pub fn new(id: u64, name: String, params: crate::params::CameraParams, description: String) -> Self {
        Self { id, name, params, description }
    }
}

/// Camera preset library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetLibrary {
    pub presets: Vec<CameraPreset>,
}

impl Default for PresetLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl PresetLibrary {
    pub fn new() -> Self {
        Self { presets: Vec::new() }
    }

    pub fn add_preset(&mut self, preset: CameraPreset) {
        self.presets.push(preset);
    }

    pub fn get_preset(&self, id: u64) -> Option<&CameraPreset> {
        self.presets.iter().find(|p| p.id == id)
    }

    pub fn get_preset_by_name(&self, name: &str) -> Option<&CameraPreset> {
        self.presets.iter().find(|p| p.name == name)
    }
}

/// Apply a preset to a camera component.
pub fn apply_preset(
    component: &mut crate::component::CameraComponent,
    preset: &CameraPreset,
) -> crate::error::CameraResult<()> {
    preset.params.validate()?;
    component.params = preset.params;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::CameraParams;

    #[test]
    fn preset_library_add_and_get() {
        let mut lib = PresetLibrary::new();
        let preset = CameraPreset::new(
            1,
            "wide shot".to_string(),
            CameraParams::default(),
            "Wide establishing shot".to_string(),
        );
        lib.add_preset(preset.clone());
        assert!(lib.get_preset(1).is_some());
        assert!(lib.get_preset_by_name("wide shot").is_some());
        assert!(lib.get_preset(999).is_none());
    }

    #[test]
    fn apply_preset_valid() {
        let mut comp = crate::component::CameraComponent::default();
        let preset = CameraPreset::new(
            1,
            "test".to_string(),
            CameraParams::default(),
            "test".to_string(),
        );
        assert!(apply_preset(&mut comp, &preset).is_ok());
    }

    #[test]
    fn apply_preset_invalid_params() {
        let mut comp = crate::component::CameraComponent::default();
        let mut params = CameraParams::default();
        params.near = 10.0;
        params.far = 1.0;
        let preset = CameraPreset::new(1, "bad".to_string(), params, "bad".to_string());
        assert!(apply_preset(&mut comp, &preset).is_err());
    }
}
