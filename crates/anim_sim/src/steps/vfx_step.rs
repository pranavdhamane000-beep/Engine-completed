//! VFX simulation step (spec §27).
//!
//! Runs after character evaluation for the same tick. Produces secondary
//! motion offsets and VFX draw packets. Does not mutate project data.

use crate::secondary::{ChainId, SpringParams};
use anim_core::{FramePos, NodeId};
use glam::DVec2;
use std::collections::BTreeMap;

/// VFX step output — all data produced for this tick.
#[derive(Debug, Clone, PartialEq)]
pub struct VfxStepOutput {
    pub secondary_offsets: BTreeMap<ChainId, BTreeMap<NodeId, DVec2>>,
    pub frame: FramePos,
}

impl Default for VfxStepOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl VfxStepOutput {
    pub fn new() -> Self {
        Self {
            secondary_offsets: BTreeMap::new(),
            frame: FramePos::new(0, anim_core::Rational::zero()).unwrap(),
        }
    }
}

/// Run the VFX step for one tick.
pub fn vfx_step(
    state: &mut crate::vfx_state::VfxState,
    params: &std::collections::BTreeMap<ChainId, SpringParams>,
    world_poses: &std::collections::BTreeMap<NodeId, DVec2>,
    frame: FramePos,
    dt: f64,
) -> crate::error::SimResult<VfxStepOutput> {
    let mut output = VfxStepOutput::new();
    output.frame = frame;

    for (chain_id, secondary_state) in state.secondary_chains.iter_mut() {
        if !secondary_state.active {
            continue;
        }
        let chain_params =
            params.get(chain_id).cloned().unwrap_or_else(SpringParams::default);
        let offsets = crate::secondary::follow::compute_follow_through(
            secondary_state,
            &chain_params,
            world_poses,
            dt,
        )?;
        output.secondary_offsets.insert(*chain_id, offsets);
    }

    state.last_frame = frame;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secondary::{ChainId, SecondaryState};
    use anim_core::{FramePos, NodeId, Rational};
    use std::collections::BTreeMap;

    fn test_frame(frame: i64) -> FramePos {
        FramePos::new(frame, Rational::zero()).unwrap()
    }

    #[test]
    fn vfx_step_basic() {
        let mut state = crate::vfx_state::VfxState::new();
        let chain_id = ChainId::from_u64(1);
        state.add_chain(
            chain_id,
            SecondaryState::new(
                chain_id,
                vec![crate::secondary::SpringNode::new(
                    NodeId::from_u128(1),
                    0.8,
                    0.2,
                    0.5,
                )],
                test_frame(0),
            ),
        );
        let mut params = BTreeMap::new();
        params.insert(chain_id, SpringParams::default());
        let mut world_poses = BTreeMap::new();
        world_poses.insert(NodeId::from_u128(1), DVec2::new(10.0, 0.0));

        let frame1 = test_frame(1);
        let result = vfx_step(&mut state, &params, &world_poses, frame1, 1.0 / 60.0);
        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(output.secondary_offsets.contains_key(&chain_id));
    }
}
