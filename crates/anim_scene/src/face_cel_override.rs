//! Range/priority resolution for authored close-up cel overrides (spec §41
//! "Cel override key … Ambiguous override resolves by priority and stable ID,
//! then reports"; the `anim_scene` half of the cel layer ADR-0017 deferred).
//!
//! This module deliberately does NOT call the face solver. ADR-0017 D2 moved the
//! authored face data into `anim_project` precisely so downstream layers do not
//! import `anim_character`, spec §18.4 lists `anim_export`'s dependencies and
//! `anim_character` is not among them, and `anim_commands` can never depend on it
//! at all (the crate cycle is forbidden). So everything reachable here is a
//! function of saved project data: which records cover a frame, and which one
//! wins.
//!
//! The half that is NOT here is the cel-KEY match (`FaceKey` comes from the solved
//! channel weights), which waits for the `anim_sim` face-solve stage. Selection
//! therefore resolves by range and priority only, and a priority tie is REFUSED
//! rather than broken by storage order — see [`CelOverrideError::Ambiguous`].

use anim_assets::AssetKind;
use anim_core::{AssetId, FramePos};
use anim_project::schema::face_override::{CelRef, FaceCelOverride, OverrideId};
use thiserror::Error;

/// Every way an authored cel override can fail to become a drawable.
///
/// Each variant names the thing an author would need in order to fix the
/// document: the record, the cel name, the colliding assets, the kind found.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CelOverrideError {
    /// Several records cover this frame with the same top priority. Priority is
    /// the only discriminator available without the solver, so this is reported
    /// rather than resolved: picking the lowest id would draw one artist's
    /// close-up and tell nobody that another's was dropped.
    #[error(
        "{} face cel overrides cover frame {at:?} at priority-top and cannot be separated \
         without the solved face key: {ids:?}",
        ids.len()
    )]
    Ambiguous { at: FramePos, ids: Vec<OverrideId> },
    /// A record covers this frame but the project names no node to draw it on.
    #[error(
        "face cel override {record:?} covers this frame but the face has no target node"
    )]
    NoTargetNode { record: OverrideId },
    /// The `CelRef` string matches no asset in the manifest.
    #[error("face cel override {record:?} names {cel:?}, which no asset in the manifest carries")]
    CelUnresolved { record: OverrideId, cel: CelRef },
    /// Two or more assets carry the same display name, so the cel is ambiguous.
    /// `AssetManifestEntry::display_name` is documented as display metadata with
    /// no uniqueness guarantee, which is exactly why resolving a `CelRef` through
    /// it has to refuse on a collision instead of choosing.
    #[error("face cel {cel:?} matches {ids:?} - several assets share that display name")]
    CelNameCollision { cel: CelRef, ids: Vec<AssetId> },
    /// The name resolved, but not to artwork. The atlas packs `Image` assets only,
    /// so anything else would resolve, upload nothing and draw the fallback texel.
    #[error("face cel {cel:?} resolves to asset {asset} of kind {kind:?}, which is not an image")]
    CelNotImage { cel: CelRef, asset: AssetId, kind: AssetKind },
}

/// Select the override that applies at `at`.
///
/// Highest `priority` wins; the range is inclusive at both ends
/// (`FaceCelOverride::covers`). Inputs are stored ascending by `OverrideId`
/// (`FaceData::insert_override`), so the scan order and therefore the reported
/// tie list are deterministic without sorting at use time.
///
/// Returns `Ok(None)` when nothing covers the frame — the ordinary case for every
/// project written so far, and for every frame outside an authored close-up.
pub fn select_covering(
    overrides: &[FaceCelOverride],
    at: FramePos,
) -> Result<Option<&FaceCelOverride>, CelOverrideError> {
    select_matching(overrides, at, |_| true)
}

pub(crate) fn select_matching(
    overrides: &[FaceCelOverride],
    at: FramePos,
    matches: impl Fn(&FaceCelOverride) -> bool,
) -> Result<Option<&FaceCelOverride>, CelOverrideError> {
    let mut best: Option<&FaceCelOverride> = None;
    let mut tied: Vec<OverrideId> = Vec::new();
    for candidate in overrides.iter().filter(|record| record.covers(at) && matches(record))
    {
        match best {
            None => {
                tied.push(candidate.id);
                best = Some(candidate);
            }
            Some(current) => match candidate.priority.cmp(&current.priority) {
                std::cmp::Ordering::Greater => {
                    tied.clear();
                    tied.push(candidate.id);
                    best = Some(candidate);
                }
                std::cmp::Ordering::Equal => tied.push(candidate.id),
                std::cmp::Ordering::Less => {}
            },
        }
    }
    if tied.len() > 1 {
        return Err(CelOverrideError::Ambiguous { at, ids: tied });
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_project::schema::face_override::{
        DeformMask, FaceCelBlend, FaceCelLayer, FaceKey,
    };

    fn rec(id: u64, from: f64, to: f64, priority: i16) -> FaceCelOverride {
        FaceCelOverride {
            id: OverrideId::from_u64(id),
            range: (FramePos::from_f64(from), FramePos::from_f64(to)),
            key: FaceKey::simple(0, 0, 0),
            cel: CelRef(format!("cel_{id}")),
            layer: FaceCelLayer::Mouth,
            blend: FaceCelBlend::Replace,
            cull_mask: DeformMask::NONE,
            priority,
        }
    }

    #[test]
    fn a_single_covering_record_is_returned_by_reference() {
        let records = vec![rec(1, 4.0, 8.0, 0)];
        let picked = select_covering(&records, FramePos::from_f64(6.0))
            .expect("one record cannot tie")
            .expect("frame 6 is inside 4..=8");
        assert_eq!(picked.id, OverrideId::from_u64(1));
        assert_eq!(picked.cel, CelRef("cel_1".into()));
    }
}
