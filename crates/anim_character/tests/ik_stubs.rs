//! T2 item 11 (ADR-0022): `solve_full_body` must return a typed
//! `Err(Unsupported)` — a `todo!()` in a library aborts the caller's
//! process, which for an export run means the whole run dies.

use anim_character::schema::default_humanoid_rig;
use anim_character::types::RigDefinitionId;
use anim_character::{solve_full_body, CharError, CharResult, CharacterState};
use anim_core::{FramePos, Rational};

#[test]
fn solve_full_body_returns_typed_unsupported_never_panics() {
    let rig = default_humanoid_rig(RigDefinitionId::from_u128(1));
    let skeleton = anim_character::skeleton::Skeleton::from_rig(&rig).expect("skeleton");
    let state = CharacterState::new(skeleton);
    let at = FramePos::new(0, Rational::zero()).unwrap();

    // Pre-fix: this line PANICS (todo! inside a library). The catch makes
    // the evidence explicit rather than aborting the suite mid-run.
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let r: CharResult<anim_character::ResolvedCharacter> = solve_full_body(&state, at);
        assert!(
            matches!(r, Err(CharError::Unsupported(_))),
            "solve_full_body must return Unsupported, got {r:?}"
        );
        r.is_err()
    }));
    assert!(
        caught.is_ok(),
        "solve_full_body still panics — a library must return Err, not abort the process"
    );
    assert!(caught.unwrap());
}
