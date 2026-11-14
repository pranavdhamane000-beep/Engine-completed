//! VFX state container for simulation (spec §27).
//!
//! Holds all VFX-related state that the simulation step owns: secondary
//! motion chains, particle emitters, and active effects.

use crate::secondary::{ChainId, SecondaryState};
use anim_core::FramePos;
use std::collections::BTreeMap;

/// Container for all VFX state during simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct VfxState {
    pub secondary_chains: BTreeMap<ChainId, SecondaryState>,
    pub last_frame: FramePos,
}

impl Default for VfxState {
    fn default() -> Self {
        Self::new()
    }
}

impl VfxState {
    pub fn new() -> Self {
        Self {
            secondary_chains: BTreeMap::new(),
            last_frame: FramePos::new(0, anim_core::Rational::zero()).unwrap(),
        }
    }

    pub fn add_chain(&mut self, chain_id: ChainId, state: SecondaryState) {
        self.secondary_chains.insert(chain_id, state);
    }

    pub fn get_chain(&self, chain_id: ChainId) -> Option<&SecondaryState> {
        self.secondary_chains.get(&chain_id)
    }

    pub fn get_chain_mut(&mut self, chain_id: ChainId) -> Option<&mut SecondaryState> {
        self.secondary_chains.get_mut(&chain_id)
    }

    pub fn chain_count(&self) -> usize {
        self.secondary_chains.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secondary::{ChainId, SecondaryState};
    use anim_core::{FramePos, NodeId, Rational};

    fn test_frame(frame: i64) -> FramePos {
        FramePos::new(frame, Rational::zero()).unwrap()
    }

    #[test]
    fn vfx_state_default() {
        let state = VfxState::default();
        assert_eq!(state.chain_count(), 0);
    }

    #[test]
    fn vfx_state_add_chain() {
        let mut state = VfxState::new();
        let chain_id = ChainId::from_u64(1);
        let secondary_state = SecondaryState::new(
            chain_id,
            vec![crate::secondary::SpringNode::new(NodeId::from_u128(1), 0.8, 0.2, 0.5)],
            test_frame(0),
        );
        state.add_chain(chain_id, secondary_state);
        assert_eq!(state.chain_count(), 1);
        assert!(state.get_chain(chain_id).is_some());
    }
}
