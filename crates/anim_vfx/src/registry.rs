//! VFX preset registry (spec §29).
//!
//! Extensible, versioned JSON preset library for particles and stylized
//! effects. Presets are authored data — read-only at runtime. An unknown
//! registry version aborts load/export (spec §29 Error handling: "Unknown
//! shader/preset version aborts load/export").
//!
//! The preset FILES live in `presets/particles/` and `presets/stylized/`;
//! [`load_registry`] parses the JSON document and validates its version.

use crate::error::VfxError;
use crate::error::VfxResult;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The current registry schema version.
pub const REGISTRY_VERSION: u32 = 1;

/// VFX registry — maps preset names to preset data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VfxRegistry {
    /// The registry schema version. Unknown versions abort the load.
    #[serde(default = "default_registry_version")]
    pub registry_version: u32,
    pub particle_presets: BTreeMap<String, crate::particles::ParticlePreset>,
    pub stylized_presets: BTreeMap<String, serde_json::Value>,
}

fn default_registry_version() -> u32 {
    REGISTRY_VERSION
}

impl Default for VfxRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl VfxRegistry {
    pub fn new() -> Self {
        Self {
            registry_version: REGISTRY_VERSION,
            particle_presets: BTreeMap::new(),
            stylized_presets: BTreeMap::new(),
        }
    }

    /// Validate the registry (version check, spec §29 Error handling).
    pub fn validate(&self) -> VfxResult<()> {
        if self.registry_version != REGISTRY_VERSION {
            return Err(VfxError::UnknownPresetVersion {
                found: self.registry_version,
                supported: REGISTRY_VERSION,
            });
        }
        for (name, preset) in &self.particle_presets {
            preset.validate().map_err(|e| VfxError::InvalidPresetParams {
                preset: name.clone(),
                reason: e,
            })?;
        }
        Ok(())
    }

    /// Populate the registry with the built-in presets.
    pub fn with_builtins() -> Self {
        let mut registry = Self::new();
        for (name, preset) in crate::particles::builtin_presets() {
            registry.register_particle_preset(name.into(), preset);
        }
        registry
    }

    pub fn register_particle_preset(
        &mut self,
        name: String,
        preset: crate::particles::ParticlePreset,
    ) {
        self.particle_presets.insert(name, preset);
    }

    pub fn get_particle_preset(
        &self,
        name: &str,
    ) -> Option<&crate::particles::ParticlePreset> {
        self.particle_presets.get(name)
    }

    pub fn register_stylized_preset(&mut self, name: String, preset: serde_json::Value) {
        self.stylized_presets.insert(name, preset);
    }

    pub fn get_stylized_preset(&self, name: &str) -> Option<&serde_json::Value> {
        self.stylized_presets.get(name)
    }
}

/// Load a registry from its JSON document.
///
/// An unknown version aborts the load (spec §29 Error handling).
pub fn load_registry(json: &str) -> VfxResult<VfxRegistry> {
    let registry: VfxRegistry = serde_json::from_str(json).map_err(|e| {
        VfxError::MigrationFailed(format!("preset registry is not valid JSON: {e}"))
    })?;
    registry.validate()?;
    Ok(registry)
}

/// Load the registry from the bundled preset library.
///
/// The library is snapshotted into the export bundle (spec §29
/// Integration), so later cache or file changes do not alter a stored
/// project.
pub fn bundled_registry() -> VfxResult<VfxRegistry> {
    load_registry(include_str!("../presets/particles/presets.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_register_and_get() {
        let mut registry = VfxRegistry::new();
        let preset = crate::particles::ParticlePreset::default();
        registry.register_particle_preset("spark".into(), preset.clone());
        assert!(registry.get_particle_preset("spark").is_some());
        assert!(registry.get_particle_preset("nonexistent").is_none());
    }

    #[test]
    fn registry_stylized_preset() {
        let mut registry = VfxRegistry::new();
        let value = serde_json::json!({"radius": 20.0, "intensity": 1.0});
        registry.register_stylized_preset("impact_flash".into(), value.clone());
        assert_eq!(registry.get_stylized_preset("impact_flash"), Some(&value));
    }

    #[test]
    fn the_bundled_registry_loads_and_validates() {
        let registry = bundled_registry().unwrap();
        assert!(registry.get_particle_preset("spark").is_some());
        assert!(registry.get_particle_preset("smoke").is_some());
        assert!(registry.get_particle_preset("dust").is_some());
        assert!(registry.get_particle_preset("default").is_some());
    }

    #[test]
    fn an_unknown_registry_version_aborts_the_load() {
        let json =
            r#"{"registry_version": 99, "particle_presets": {}, "stylized_presets": {}}"#;
        let err = load_registry(json).unwrap_err();
        assert!(err.to_string().contains("99"));
        assert!(err.to_string().contains("1"));
    }

    #[test]
    fn the_registry_survives_a_json_round_trip() {
        let registry = VfxRegistry::with_builtins();
        let json = serde_json::to_string(&registry).unwrap();
        let back = load_registry(&json).unwrap();
        assert_eq!(registry, back);
    }
}
