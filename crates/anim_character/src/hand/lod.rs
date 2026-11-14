//! Hand level-of-detail selection (spec §40 Algorithms).
//!
//! The projected screen height selects the tier:
//! L0 full finger solve, L1 reduced glove-style bones, L2 mitten silhouette,
//! L3 hidden detail.
//!
//! LOD is a pure function of the current camera and snapshot, with
//! hysteresis, so seeking produces a stable tier selection.

use serde::{Deserialize, Serialize};

/// Hand detail tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum HandLod {
    /// Full finger solve.
    L0 = 0,
    /// Reduced glove-style bones.
    L1 = 1,
    /// Mitten silhouette.
    L2 = 2,
    /// Hidden detail.
    L3 = 3,
}

impl HandLod {
    /// Whether the tier still solves the fingers.
    pub fn solves_fingers(self) -> bool {
        matches!(self, HandLod::L0)
    }

    /// Whether the tier draws the hand at all.
    pub fn is_visible(self) -> bool {
        !matches!(self, HandLod::L3)
    }
}

/// Screen-space thresholds for each tier.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LodThresholds {
    /// At or above this screen height (in normalized units) the tier is L0.
    pub l0_min_height: f64,
    /// At or above this screen height the tier is L1.
    pub l1_min_height: f64,
    /// At or above this screen height the tier is L2.
    pub l2_min_height: f64,
    /// Below this the tier is L3.
    pub l3_min_height: f64,
}

impl Default for LodThresholds {
    fn default() -> Self {
        Self {
            l0_min_height: 0.12,
            l1_min_height: 0.05,
            l2_min_height: 0.015,
            l3_min_height: 0.0,
        }
    }
}

/// Hysteresis band used to prevent tier flapping.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LodHysteresis {
    /// Fractional band the projected height must move before the tier changes.
    pub band: f64,
}

impl Default for LodHysteresis {
    fn default() -> Self {
        Self { band: 0.08 }
    }
}

/// Screen-space rectangle of the hand.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HandRect {
    /// Normalized screen height of the hand.
    pub screen_height: f64,
}

/// Select the hand LOD for the current frame.
///
/// `previous` is the tier selected on the previous tick; hysteresis keeps
/// the selection stable when the projected height hovers at a boundary.
pub fn select_hand_lod(
    hand_rect: HandRect,
    thresholds: &LodThresholds,
    hysteresis: &LodHysteresis,
    previous: HandLod,
) -> HandLod {
    let h = hand_rect.screen_height.max(0.0);
    let band = hysteresis.band.max(0.0);

    // Demote only when the height falls below the threshold by the band.
    let drop = |_tier: HandLod, min: f64| h + band * min < min;

    match previous {
        HandLod::L0 => {
            if drop(HandLod::L0, thresholds.l0_min_height) {
                if h >= thresholds.l1_min_height {
                    HandLod::L1
                } else if h >= thresholds.l2_min_height {
                    HandLod::L2
                } else {
                    HandLod::L3
                }
            } else {
                HandLod::L0
            }
        }
        HandLod::L1 => {
            if h >= thresholds.l0_min_height {
                HandLod::L0
            } else if drop(HandLod::L1, thresholds.l1_min_height) {
                if h >= thresholds.l2_min_height {
                    HandLod::L2
                } else {
                    HandLod::L3
                }
            } else {
                HandLod::L1
            }
        }
        HandLod::L2 => {
            if h >= thresholds.l1_min_height {
                HandLod::L1
            } else if h >= thresholds.l0_min_height {
                HandLod::L0
            } else if drop(HandLod::L2, thresholds.l2_min_height) {
                HandLod::L3
            } else {
                HandLod::L2
            }
        }
        HandLod::L3 => {
            if h >= thresholds.l2_min_height {
                HandLod::L2
            } else {
                HandLod::L3
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_hands_select_l0() {
        let lod = select_hand_lod(
            HandRect { screen_height: 0.5 },
            &LodThresholds::default(),
            &LodHysteresis::default(),
            HandLod::L0,
        );
        assert_eq!(lod, HandLod::L0);
    }

    #[test]
    fn tiny_hands_select_l3() {
        let lod = select_hand_lod(
            HandRect { screen_height: 0.001 },
            &LodThresholds::default(),
            &LodHysteresis::default(),
            HandLod::L0,
        );
        assert_eq!(lod, HandLod::L3);
    }

    #[test]
    fn selection_is_stable_under_repeated_seek() {
        let t = LodThresholds::default();
        let h = LodHysteresis::default();
        // The same inputs always produce the same tier.
        let a = select_hand_lod(HandRect { screen_height: 0.07 }, &t, &h, HandLod::L1);
        let b = select_hand_lod(HandRect { screen_height: 0.07 }, &t, &h, HandLod::L1);
        assert_eq!(a, b);
    }

    #[test]
    fn hysteresis_prevents_flapping() {
        let t = LodThresholds::default();
        let h = LodHysteresis::default();
        // Just below the L0 threshold the tier stays L0 because of the band.
        let lod = select_hand_lod(
            HandRect { screen_height: t.l0_min_height - 0.001 },
            &t,
            &h,
            HandLod::L0,
        );
        assert_eq!(lod, HandLod::L0);
    }

    #[test]
    fn tier_capabilities() {
        assert!(HandLod::L0.solves_fingers());
        assert!(!HandLod::L2.solves_fingers());
        assert!(HandLod::L2.is_visible());
        assert!(!HandLod::L3.is_visible());
    }
}
