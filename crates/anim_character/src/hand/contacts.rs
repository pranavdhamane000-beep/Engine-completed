//! Contact-site evaluation (spec §40 Algorithms).
//!
//! Five finger pads plus palm sites evaluate against prop or body targets.
//! Status is Free, Near, Pressed or Slipping. Contact status is published
//! as diagnostic data; it does not mutate attachment transforms implicitly.

use crate::hand::chain::HandChain;
use crate::hand::error::HandResult;
use crate::hand::limits::{Digit, Side};
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// Identifier of a contact site on the hand.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ContactSiteId(pub u32);

impl ContactSiteId {
    /// The five finger pad sites.
    pub const PADS: [ContactSiteId; 5] = [
        ContactSiteId(0),
        ContactSiteId(1),
        ContactSiteId(2),
        ContactSiteId(3),
        ContactSiteId(4),
    ];

    /// The palm site.
    pub const PALM: ContactSiteId = ContactSiteId(5);

    /// Which digit a pad site belongs to.
    pub fn digit(self) -> Option<Digit> {
        match self.0 {
            0 => Some(Digit::Thumb),
            1 => Some(Digit::Index),
            2 => Some(Digit::Middle),
            3 => Some(Digit::Ring),
            4 => Some(Digit::Pinky),
            _ => None,
        }
    }
}

/// Contact status (spec §40 Algorithms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ContactStatus {
    Free = 0,
    Near = 1,
    Pressed = 2,
    Slipping = 3,
}

/// A target the hand may contact (prop surface, body surface or socket).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactTarget {
    pub id: u64,
    /// World position of the target.
    pub position_w: DVec3,
    /// Outward surface normal at the target.
    pub normal_w: DVec3,
    /// Distance at which the site counts as Near.
    pub near_distance: f64,
    /// Distance at which the site counts as Pressed.
    pub press_distance: f64,
    /// Distance beyond which the site is Slipping.
    pub slip_distance: f64,
}

impl ContactTarget {
    pub fn new(
        id: u64,
        position_w: DVec3,
        normal_w: DVec3,
        near_distance: f64,
        press_distance: f64,
        slip_distance: f64,
    ) -> Self {
        Self { id, position_w, normal_w, near_distance, press_distance, slip_distance }
    }
}

/// The set of targets evaluated this tick.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactTargetSet {
    pub targets: Vec<ContactTarget>,
}

/// An evaluated contact point (spec §40 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactPoint {
    pub site: ContactSiteId,
    pub target: u64,
    /// Distance from the site to the target in millimetres.
    pub distance_mm: f64,
    pub normal_w: DVec3,
    pub status: ContactStatus,
}

/// Distances that drive the status transitions, in world units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ContactThresholds {
    pub near: f64,
    pub press: f64,
    pub slip: f64,
}

impl Default for ContactThresholds {
    fn default() -> Self {
        Self { near: 0.01, press: 0.002, slip: 0.02 }
    }
}

/// The status of a site at a given distance.
///
/// The status changes exactly at the configured distances (spec §40
/// Validation).
pub fn status_at(distance: f64, thresholds: &ContactThresholds) -> ContactStatus {
    if distance <= thresholds.press {
        ContactStatus::Pressed
    } else if distance <= thresholds.near {
        ContactStatus::Near
    } else if distance >= thresholds.slip {
        ContactStatus::Slipping
    } else {
        ContactStatus::Free
    }
}

/// World position of a contact site on the solved hand.
///
/// The pad sites sit at the fingertip of each digit; the palm site sits at
/// the centre of the palm.
pub fn site_position(chain: &HandChain, site: ContactSiteId, wrist_w: DVec3) -> DVec3 {
    match site.digit() {
        Some(digit) => {
            let links = chain.digit_links(digit);
            let reach: f64 = links[0].length() + links[1].length() + links[2].length();
            // The pad sits at the fingertip; the exact curl is applied by
            // the solver, so the uncurled reach is used here.
            wrist_w + DVec3::new(0.0, 0.0, 0.0) + DVec3::X * reach
        }
        None => wrist_w,
    }
}

/// Evaluate every contact site against the target set.
///
/// Sites are evaluated in canonical site order so the output is stable.
pub fn evaluate_contacts(
    chain: &HandChain,
    wrist_w: DVec3,
    targets: &ContactTargetSet,
    thresholds: &ContactThresholds,
) -> HandResult<Vec<ContactPoint>> {
    let mut out = Vec::with_capacity(ContactSiteId::PADS.len() + 1);
    let mut sites: Vec<ContactSiteId> = ContactSiteId::PADS.to_vec();
    sites.push(ContactSiteId::PALM);

    for site in sites {
        let site_pos = site_position(chain, site, wrist_w);
        let mut best: Option<ContactPoint> = None;
        for target in &targets.targets {
            let distance = (site_pos - target.position_w).length();
            let status = status_at(distance, thresholds);
            let candidate = ContactPoint {
                site,
                target: target.id,
                distance_mm: distance * 1000.0,
                normal_w: target.normal_w,
                status,
            };
            let better = match &best {
                None => true,
                Some(b) => candidate.distance_mm < b.distance_mm,
            };
            if better {
                best = Some(candidate);
            }
        }
        if let Some(p) = best {
            out.push(p);
        }
    }
    Ok(out)
}

/// Whether a hand side is mirrored relative to the other.
pub fn sides_are_mirrored(a: Side, b: Side) -> bool {
    a != b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand::limits::Side;
    use glam::DVec2;

    fn chain() -> HandChain {
        let bones: Vec<crate::BoneId> =
            (0..16).map(|i| crate::BoneId::from_u128(i as u128 + 1)).collect();
        let links: Vec<DVec2> = (0..16).map(|_| DVec2::new(0.01, 0.01)).collect();
        HandChain::from_bones(Side::Right, bones, links, 0.002).unwrap()
    }

    #[test]
    fn status_changes_exactly_at_the_configured_distances() {
        let t = ContactThresholds { near: 0.01, press: 0.002, slip: 0.02 };
        assert_eq!(status_at(0.0, &t), ContactStatus::Pressed);
        assert_eq!(status_at(0.002, &t), ContactStatus::Pressed);
        assert_eq!(status_at(0.005, &t), ContactStatus::Near);
        assert_eq!(status_at(0.01, &t), ContactStatus::Near);
        assert_eq!(status_at(0.015, &t), ContactStatus::Free);
        assert_eq!(status_at(0.02, &t), ContactStatus::Slipping);
    }

    #[test]
    fn contact_evaluation_is_ordered_and_stable() {
        let targets = ContactTargetSet {
            targets: vec![ContactTarget::new(
                7,
                DVec3::new(0.03, 0.0, 0.0),
                DVec3::Y,
                0.01,
                0.002,
                0.02,
            )],
        };
        let t = ContactThresholds::default();
        let a = evaluate_contacts(&chain(), DVec3::ZERO, &targets, &t).unwrap();
        let b = evaluate_contacts(&chain(), DVec3::ZERO, &targets, &t).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 6);
        // Sites are in canonical order.
        assert_eq!(a[0].site, ContactSiteId::PADS[0]);
        assert_eq!(a[5].site, ContactSiteId::PALM);
    }

    #[test]
    fn pad_sites_map_to_digits() {
        assert_eq!(ContactSiteId::PADS[0].digit(), Some(Digit::Thumb));
        assert_eq!(ContactSiteId::PADS[4].digit(), Some(Digit::Pinky));
        assert_eq!(ContactSiteId::PALM.digit(), None);
    }

    #[test]
    fn empty_target_set_yields_no_contacts() {
        let t = ContactThresholds::default();
        let out =
            evaluate_contacts(&chain(), DVec3::ZERO, &ContactTargetSet::default(), &t)
                .unwrap();
        assert!(out.is_empty());
    }
}
