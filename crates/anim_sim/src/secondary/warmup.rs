//! Chain warmup (spec §27).
//!
//! Initialize spring chain state from rest pose before simulation begins.
//! Ensures deterministic first-frame evaluation.

use crate::secondary::{ChainId, SecondaryState, SpringNode};
use anim_core::{FramePos, NodeId};

/// Warmup a secondary chain from rest pose.
pub fn warmup_chain(
    chain_id: ChainId,
    bones: &[NodeId],
    params: &crate::secondary::SpringParams,
    start_frame: FramePos,
) -> SecondaryState {
    let nodes: Vec<SpringNode> = bones
        .iter()
        .map(|&bone| SpringNode::new(bone, params.stiffness, params.damping, params.mass))
        .collect();

    SecondaryState::new(chain_id, nodes, start_frame)
}

/// Validate warmup produced sensible initial state.
pub fn validate_warmup(state: &SecondaryState) -> crate::error::SimResult<()> {
    if state.nodes.is_empty() {
        return Err(crate::error::SimError::InvalidDrawPacket(
            "secondary chain has no nodes".into(),
        ));
    }
    for node in &state.nodes {
        if !node.offset.x.is_finite() || !node.offset.y.is_finite() {
            return Err(crate::error::SimError::InvalidDrawPacket(format!(
                "node {} has non-finite offset",
                node.bone
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secondary::SpringParams;
    use anim_core::{FramePos, NodeId, Rational};

    fn test_frame(frame: i64) -> FramePos {
        FramePos::new(frame, Rational::zero()).unwrap()
    }

    #[test]
    fn warmup_chain_creates_state() {
        let chain_id = ChainId::from_u64(1);
        let bones = vec![NodeId::from_u128(1), NodeId::from_u128(2)];
        let params = SpringParams::default();
        let state = warmup_chain(chain_id, &bones, &params, test_frame(0));
        assert_eq!(state.node_count(), 2);
        assert!(state.is_active());
        assert!(validate_warmup(&state).is_ok());
    }

    #[test]
    fn warmup_chain_empty_is_invalid() {
        let chain_id = ChainId::from_u64(1);
        let params = SpringParams::default();
        let state = warmup_chain(chain_id, &[], &params, test_frame(0));
        assert!(validate_warmup(&state).is_err());
    }
}
