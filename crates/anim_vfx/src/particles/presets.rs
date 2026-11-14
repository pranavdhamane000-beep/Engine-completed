//! Particle preset parameters (spec §29).
//!
//! A preset is AUTHORED data: the emission rate, the lifetime, the shape of
//! the spawn distribution and the visual gradient.

use serde::{Deserialize, Serialize};

/// Particle emission preset parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParticlePreset {
    /// The emission rate in particles per second.
    pub emission_rate: f64,
    /// The particle lifetime in seconds.
    pub life_seconds: f64,
    /// The spawn speed in world units per second.
    pub speed: f64,
    /// The spawn spread in radians.
    pub spread: f64,
    /// The gravity acceleration.
    pub gravity: [f32; 2],
    /// The velocity retention per second.
    pub drag: f64,
    /// The wind acceleration.
    pub wind: [f32; 2],
    /// The size at spawn.
    pub start_size: f64,
    /// The size at death.
    pub end_size: f64,
    /// The colour at spawn (straight alpha).
    pub start_color: [f32; 4],
    /// The colour at death (straight alpha).
    pub end_color: [f32; 4],
    /// The maximum number of live particles.
    pub max_particles: usize,
}

impl Default for ParticlePreset {
    fn default() -> Self {
        Self {
            emission_rate: 60.0,
            life_seconds: 1.0,
            speed: 50.0,
            spread: 0.5,
            gravity: [0.0, 98.0],
            drag: 0.98,
            wind: [0.0, 0.0],
            start_size: 4.0,
            end_size: 0.0,
            start_color: [1.0, 1.0, 1.0, 1.0],
            end_color: [1.0, 1.0, 1.0, 0.0],
            max_particles: 1024,
        }
    }
}

impl ParticlePreset {
    /// Validate the authored preset.
    pub fn validate(&self) -> Result<(), String> {
        if self.emission_rate <= 0.0 {
            return Err(format!("emission rate must be positive: {}", self.emission_rate));
        }
        if self.life_seconds <= 0.0 {
            return Err(format!("life must be positive: {}", self.life_seconds));
        }
        if !(0.0..=1.0).contains(&self.drag) {
            return Err(format!("drag must be in [0,1]: {}", self.drag));
        }
        if self.max_particles == 0 {
            return Err("max_particles must be positive".into());
        }
        if self.start_color.iter().chain(self.end_color.iter()).any(|c| !c.is_finite()) {
            return Err("particle colours must be finite".into());
        }
        Ok(())
    }
}

/// The built-in particle presets (spec §29: a versioned JSON preset library
/// and registry).
pub fn builtin_presets() -> Vec<(&'static str, ParticlePreset)> {
    vec![
        ("default", ParticlePreset::default()),
        (
            "spark",
            ParticlePreset {
                emission_rate: 120.0,
                life_seconds: 0.4,
                speed: 120.0,
                spread: 0.9,
                start_size: 3.0,
                end_size: 0.0,
                start_color: [1.0, 0.85, 0.4, 1.0],
                end_color: [1.0, 0.3, 0.0, 0.0],
                ..ParticlePreset::default()
            },
        ),
        (
            "smoke",
            ParticlePreset {
                emission_rate: 20.0,
                life_seconds: 2.0,
                speed: 12.0,
                spread: 0.3,
                drag: 0.86,
                start_size: 8.0,
                end_size: 24.0,
                start_color: [0.6, 0.6, 0.65, 0.8],
                end_color: [0.4, 0.4, 0.45, 0.0],
                ..ParticlePreset::default()
            },
        ),
        (
            "dust",
            ParticlePreset {
                emission_rate: 30.0,
                life_seconds: 1.5,
                speed: 8.0,
                spread: 1.2,
                gravity: [0.0, 12.0],
                start_size: 2.0,
                end_size: 1.0,
                start_color: [0.8, 0.75, 0.65, 0.9],
                end_color: [0.7, 0.68, 0.6, 0.0],
                ..ParticlePreset::default()
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_preset_is_valid() {
        assert!(ParticlePreset::default().validate().is_ok());
    }

    #[test]
    fn an_invalid_preset_is_rejected() {
        let zero_rate = ParticlePreset { emission_rate: 0.0, ..ParticlePreset::default() };
        assert!(zero_rate.validate().is_err());
        let bad_drag = ParticlePreset { drag: 2.0, ..ParticlePreset::default() };
        assert!(bad_drag.validate().is_err());
        let zero_capacity =
            ParticlePreset { max_particles: 0, ..ParticlePreset::default() };
        assert!(zero_capacity.validate().is_err());
    }

    #[test]
    fn the_builtin_presets_are_valid_and_unique() {
        let presets = builtin_presets();
        let mut names = std::collections::BTreeSet::new();
        for (name, preset) in &presets {
            assert!(names.insert(*name), "duplicate preset {name}");
            assert!(preset.validate().is_ok(), "preset {name} is invalid");
        }
        assert!(names.contains("spark"));
        assert!(names.contains("smoke"));
    }
}
