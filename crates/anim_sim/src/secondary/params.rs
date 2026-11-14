//! Spring chain parameters module (spec §27).
//!
//! Parameters for secondary motion simulation.

use serde::{Deserialize, Serialize};

/// Parameters for secondary motion simulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpringParams {
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
    pub gravity: glam::DVec2,
    pub wind: glam::DVec2,
    pub max_iterations: usize,
    pub substeps: usize,
}

impl Default for SpringParams {
    fn default() -> Self {
        Self {
            stiffness: 0.85,
            damping: 0.15,
            mass: 1.0,
            gravity: glam::DVec2::new(0.0, 98.0),
            wind: Default::default(),
            max_iterations: 8,
            substeps: 4,
        }
    }
}

impl SpringParams {
    pub fn validate(&self) -> crate::error::SimResult<()> {
        if self.stiffness <= 0.0 || self.stiffness > 1.0 {
            return Err(crate::error::SimError::InvalidStiffness(self.stiffness));
        }
        if self.damping < 0.0 || self.damping > 1.0 {
            return Err(crate::error::SimError::InvalidDamping(self.damping));
        }
        Ok(())
    }
}
