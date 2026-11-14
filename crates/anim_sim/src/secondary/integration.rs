//! Spring chain integration (spec §27 Algorithms).
//!
//! Integrates spring chains using semi-implicit Euler with substepping.
//! Deterministic from authored parameters and evaluated bone poses.

use crate::secondary::{SpringNode, SpringParams};
use anim_core::NodeId;
use glam::DVec2;
use std::collections::BTreeMap;

/// Integrate a spring chain for one timestep.
///
/// Uses semi-implicit Euler: velocity updated from forces, then position
/// from velocity. Substepping for stability at high stiffness.
pub fn integrate_spring_chain(
    nodes: &mut [SpringNode],
    params: &SpringParams,
    dt: f64,
    target_positions: &BTreeMap<NodeId, DVec2>,
) -> crate::error::SimResult<()> {
    params.validate()?;

    let substep_dt = dt / params.substeps as f64;

    for _ in 0..params.substeps {
        for node in nodes.iter_mut() {
            // Spring force toward target (parent world position + rest offset)
            let target = target_positions.get(&node.bone).copied().unwrap_or(DVec2::ZERO)
                + node.rest_offset;
            let displacement = target - node.offset;
            let spring_force = displacement * node.stiffness;

            // Damping
            let damping_force = -node.velocity * node.damping;

            // External forces
            let external = params.gravity + params.wind;

            // Total acceleration
            let acceleration = (spring_force + damping_force + external) / node.mass;

            // Semi-implicit Euler
            node.velocity += acceleration * substep_dt;
            node.offset += node.velocity * substep_dt;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::NodeId;
    use glam::DVec2;
    use std::collections::BTreeMap;

    #[test]
    fn integrate_spring_chain_basic() {
        let mut nodes = vec![SpringNode::new(NodeId::from_u128(1), 0.8, 0.2, 0.5)];
        let params = SpringParams::default();
        let mut targets = BTreeMap::new();
        targets.insert(NodeId::from_u128(1), DVec2::new(10.0, 0.0));

        let result = integrate_spring_chain(&mut nodes, &params, 1.0 / 60.0, &targets);
        assert!(result.is_ok());
        // Node should move toward target
        assert!(nodes[0].offset.x > 0.0);
    }

    #[test]
    fn integrate_rejects_bad_params() {
        let mut nodes = vec![SpringNode::new(NodeId::from_u128(1), 1.5, 0.2, 0.5)];
        let params = SpringParams { stiffness: 1.5, ..Default::default() };
        let targets = BTreeMap::new();
        assert!(integrate_spring_chain(&mut nodes, &params, 1.0 / 60.0, &targets).is_err());
    }
}
