//! Secondary motion staging (spec §27).
//!
//! Assemble per-frame secondary motion output from evaluated character
//! state. Staging separates computation from draw packet emission.

use crate::secondary::{ChainId, SecondaryState};
use anim_core::{FramePos, NodeId};
use glam::DVec2;
use std::collections::BTreeMap;

/// Staged secondary motion output for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct SecondaryStage {
    pub chain_id: ChainId,
    pub frame: FramePos,
    pub bone_offsets: BTreeMap<NodeId, DVec2>,
    pub active: bool,
}

impl SecondaryStage {
    pub fn new(chain_id: ChainId, frame: FramePos) -> Self {
        Self { chain_id, frame, bone_offsets: BTreeMap::new(), active: true }
    }

    pub fn add_offset(&mut self, bone: NodeId, offset: DVec2) {
        self.bone_offsets.insert(bone, offset);
    }
}

/// Stage secondary motion for all chains.
pub fn stage_secondary(
    states: &mut BTreeMap<ChainId, SecondaryState>,
    params: &std::collections::BTreeMap<ChainId, crate::secondary::SpringParams>,
    world_poses: &std::collections::BTreeMap<NodeId, DVec2>,
    frame: FramePos,
    dt: f64,
) -> crate::error::SimResult<BTreeMap<ChainId, SecondaryStage>> {
    let mut stages = BTreeMap::new();

    for (chain_id, state) in states.iter_mut() {
        if !state.active {
            continue;
        }
        let chain_params =
            params.get(chain_id).cloned().unwrap_or_else(SpringParams::default);
        let offsets = crate::secondary::follow::compute_follow_through(
            state,
            &chain_params,
            world_poses,
            dt,
        )?;

        let mut stage = SecondaryStage::new(*chain_id, frame);
        for (bone, offset) in &offsets {
            stage.add_offset(*bone, *offset);
        }
        stages.insert(*chain_id, stage);
    }

    Ok(stages)
}

use crate::secondary::SpringParams;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secondary::ChainId;
    use anim_core::{FramePos, NodeId, Rational};
    use std::collections::BTreeMap;

    fn test_frame(frame: i64) -> FramePos {
        FramePos::new(frame, Rational::zero()).unwrap()
    }

    #[test]
    fn stage_secondary_basic() {
        let mut states = BTreeMap::new();
        states.insert(
            ChainId::from_u64(1),
            SecondaryState::new(
                ChainId::from_u64(1),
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
        params.insert(ChainId::from_u64(1), SpringParams::default());
        let mut world_poses = BTreeMap::new();
        world_poses.insert(NodeId::from_u128(1), DVec2::new(10.0, 0.0));

        let result =
            stage_secondary(&mut states, &params, &world_poses, test_frame(1), 1.0 / 60.0);
        assert!(result.is_ok());
        let stages = result.unwrap();
        assert!(stages.contains_key(&ChainId::from_u64(1)));
    }
}
