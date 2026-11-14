//! Secondary motion state (spec §27).
//!
//! Persistent per-chain state across simulation ticks. Immutable after
//! construction — evaluation produces new state rather than mutating.

use crate::secondary::{ChainId, SpringNode};
use anim_core::FramePos;

/// Persistent state for a secondary motion chain.
#[derive(Debug, Clone, PartialEq)]
pub struct SecondaryState {
    pub chain_id: ChainId,
    pub nodes: Vec<SpringNode>,
    pub last_frame: FramePos,
    pub active: bool,
}

impl SecondaryState {
    pub fn new(chain_id: ChainId, nodes: Vec<SpringNode>, last_frame: FramePos) -> Self {
        Self { chain_id, nodes, last_frame, active: true }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secondary::SpringNode;
    use anim_core::{FramePos, NodeId, Rational};

    fn test_frame(frame: i64) -> FramePos {
        FramePos::new(frame, Rational::zero()).unwrap()
    }

    #[test]
    fn secondary_state_creation() {
        let chain_id = ChainId::from_u64(1);
        let nodes = vec![SpringNode::new(NodeId::from_u128(1), 0.8, 0.2, 0.5)];
        let state = SecondaryState::new(chain_id, nodes, test_frame(0));
        assert_eq!(state.node_count(), 1);
        assert!(state.is_active());
    }

    #[test]
    fn secondary_state_inactive() {
        let mut state =
            SecondaryState::new(ChainId::from_u64(1), Vec::new(), test_frame(0));
        state.active = false;
        assert!(!state.is_active());
    }
}
