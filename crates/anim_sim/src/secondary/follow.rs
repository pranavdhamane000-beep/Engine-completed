//! Follow-through computation (spec §27).
//!
//! Computes secondary motion offsets for hair, cloth and accessories
//! based on resolved character world poses. Output offsets are applied
//! on top of authored bone transforms — never replace them.

use crate::secondary::{SecondaryState, SpringParams};
use anim_core::NodeId;
use glam::DVec2;
use std::collections::BTreeMap;

/// Compute follow-through offsets for a chain of bones.
///
/// Returns per-bone offset displacements to apply to authored poses.
pub fn compute_follow_through(
    state: &mut SecondaryState,
    params: &SpringParams,
    world_poses: &BTreeMap<NodeId, DVec2>,
    dt: f64,
) -> crate::error::SimResult<BTreeMap<NodeId, DVec2>> {
    params.validate()?;

    // Integrate spring nodes toward their targets
    super::integration::integrate_spring_chain(&mut state.nodes, params, dt, world_poses)?;

    // Build output map
    let mut offsets = BTreeMap::new();
    for node in &state.nodes {
        offsets.insert(node.bone, node.offset);
    }

    Ok(offsets)
}

/// Apply follow-through offsets to a set of bone world positions.
pub fn apply_follow_through_offsets(
    base_poses: &BTreeMap<NodeId, DVec2>,
    offsets: &BTreeMap<NodeId, DVec2>,
) -> BTreeMap<NodeId, DVec2> {
    let mut result = base_poses.clone();
    for (bone, offset) in offsets {
        if let Some(pos) = result.get_mut(bone) {
            *pos += *offset;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secondary::{ChainId, SpringNode, SpringParams};
    use anim_core::{FramePos, NodeId, Rational};
    use std::collections::BTreeMap;

    fn test_frame(frame: i64) -> FramePos {
        FramePos::new(frame, Rational::zero()).unwrap()
    }

    #[test]
    fn compute_follow_through_basic() {
        let mut state = SecondaryState::new(
            ChainId::from_u64(1),
            vec![SpringNode::new(NodeId::from_u128(1), 0.8, 0.2, 0.5)],
            test_frame(0),
        );
        let params = SpringParams::default();
        let mut world_poses = BTreeMap::new();
        world_poses.insert(NodeId::from_u128(1), DVec2::new(10.0, 0.0));

        let result = compute_follow_through(&mut state, &params, &world_poses, 1.0 / 60.0);
        assert!(result.is_ok());
        let offsets = result.unwrap();
        assert!(offsets.contains_key(&NodeId::from_u128(1)));
    }

    #[test]
    fn apply_follow_through_offsets_test() {
        let mut base = BTreeMap::new();
        base.insert(NodeId::from_u128(1), DVec2::new(10.0, 0.0));
        let mut offsets = BTreeMap::new();
        offsets.insert(NodeId::from_u128(1), DVec2::new(1.0, 0.0));

        let result = super::apply_follow_through_offsets(&base, &offsets);
        assert!((result[&NodeId::from_u128(1)].x - 11.0).abs() < f64::EPSILON);
    }
}
