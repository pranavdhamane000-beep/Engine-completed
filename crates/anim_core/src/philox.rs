//! Philox4x32-10 random access (spec §14.7, reused by WP19 face blink).
//!
//! The engine lives in `anim_core` so that pure subsystems (WP19 face blink)
//! can draw deterministic randomness without depending on the simulation
//! crate. `anim_sim::random` re-exports these primitives — there is exactly
//! ONE Philox implementation in the workspace.
//!
//! * Cursor-free random: no mutable RNG cursor exists anywhere — every draw
//!   is derived from an explicit address (counter words + key words).
//! * The published Random123 known-answer vectors are reproduced verbatim in
//!   the unit tests below.
//! * Output conversion: upper 24 bits / 2^24 → f32 in [0,1).

/// Domain separator pinned in ADR-0009; changing it re-keys ALL streams.
pub const PHILOX_KEY_DOMAIN: &[u8] = b"anim_engine/philox/v1";

/// The pinned round count of the engine (part of the frozen configuration).
pub const PHILOX_ROUNDS: u32 = 10;

const PHILOX_M0: u32 = 0xD251_1F53;
const PHILOX_M1: u32 = 0xCD9E_8D57;
const PHILOX_W0: u32 = 0x9E37_79B9;
const PHILOX_W1: u32 = 0xBB67_AE85;

/// The PUBLISHED Random123 KAT translation: philox4x32 with `rounds`
/// applications. Counter is 4 u32 words, key 2 u32 words. The key bump
/// happens AFTER each round application.
pub fn philox4x32(counter: [u32; 4], key: [u32; 2], rounds: u32) -> [u32; 4] {
    let mut c = counter;
    let mut k = [key[0], key[1]];
    for _ in 0..rounds {
        // one 64-bit product gives both halves
        let p0 = (c[0] as u64) * (PHILOX_M0 as u64);
        let p1 = (c[2] as u64) * (PHILOX_M1 as u64);
        let hi0 = (p0 >> 32) as u32;
        let lo0 = p0 as u32;
        let hi1 = (p1 >> 32) as u32;
        let lo1 = p1 as u32;
        let out = [hi1 ^ c[1] ^ k[0], lo1, hi0 ^ c[3] ^ k[1], lo0];
        // key bump AFTER each round application
        k = [k[0].wrapping_add(PHILOX_W0), k[1].wrapping_add(PHILOX_W1)];
        c = out;
    }
    c
}

/// Split a derived u64 key into the little-endian u32 pair Philox expects.
pub fn key_words(first: u64) -> [u32; 2] {
    [first as u32, (first >> 32) as u32]
}

/// Address-based u32 draw: the lane selects the output word (0..=3).
///
/// Panics are impossible: an out-of-range lane is clamped to 3 so the caller
/// always receives a value. Callers that must reject bad lanes validate
/// before calling.
pub fn philox_u32(counter: [u32; 4], key: [u32; 2], lane: u8) -> u32 {
    let out = philox4x32(counter, key, PHILOX_ROUNDS);
    out[(lane as usize).min(3)]
}

/// Address-based f32 draw: upper 24 bits of the lane / 2^24 → [0,1).
pub fn philox_f32(counter: [u32; 4], key: [u32; 2], lane: u8) -> f32 {
    let u = philox_u32(counter, key, lane);
    (u >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_hex4(s: &str) -> [u32; 4] {
        let mut out = [0u32; 4];
        for (i, w) in s.split_whitespace().enumerate() {
            out[i] = u32::from_str_radix(w, 16).unwrap();
        }
        out
    }

    #[test]
    fn matches_published_random123_kat_vectors() {
        let vectors: &[([u32; 4], [u32; 2], [u32; 4])] = &[
            ([0, 0, 0, 0], [0, 0], parse_hex4("6627e8d5 e169c58d bc57ac4c 9b00dbd8")),
            (
                [0xffff_ffff; 4],
                [0xffff_ffff, 0xffff_ffff],
                parse_hex4("408f276d 41c83b0e a20bc7c6 6d5451fd"),
            ),
            (
                parse_hex4("243f6a88 85a308d3 13198a2e 03707344"),
                [0xa409_3822, 0x299f_31d0],
                parse_hex4("d16cfe09 94fdcceb 5001e420 24126ea1"),
            ),
        ];
        for (i, (c, k, expected)) in vectors.iter().enumerate() {
            let got = philox4x32(*c, *k, PHILOX_ROUNDS);
            assert_eq!(got, *expected, "KAT vector {} mismatch", i);
        }
    }

    #[test]
    fn lanes_select_distinct_output_words() {
        let counter = [7u32, 11, 13, 17];
        let key = [0x1234_5678, 0x9abc_def0];
        let mut seen = std::collections::BTreeSet::new();
        for lane in 0..4 {
            assert!(seen.insert(philox_u32(counter, key, lane)));
        }
    }

    #[test]
    fn f32_draws_stay_in_the_unit_interval() {
        let counter = [1u32, 2, 3, 4];
        let key = [5u32, 6];
        for lane in 0..4 {
            let v = philox_f32(counter, key, lane);
            assert!((0.0..1.0).contains(&v));
        }
    }

    #[test]
    fn the_same_address_always_draws_the_same_value() {
        let counter = [99u32, 0, 5, 0];
        let key = key_words(0xdead_beef_cafe_babe);
        assert_eq!(philox_u32(counter, key, 0), philox_u32(counter, key, 0));
    }
}
