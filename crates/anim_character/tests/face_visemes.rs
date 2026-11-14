//! WP19 viseme and dialogue integration tests (spec §41 Validation).
//!
//! Covers the spec's validation set: every viseme importer produces an
//! identical ordered cue list from identical bytes, dialogue cues stay
//! within ±1 authored frame after a seek, and the face cel override culling
//! matches the expected layer visibility.

use anim_character::face::{
    channel_id, select_face_cel, select_face_cel_with_fallback, viseme_channel_map,
    viseme_to_channels, ChannelWeights, COARTICULATION_NEXT_WEIGHT,
    COARTICULATION_PREV_WEIGHT,
};
use anim_core::FramePos;
use anim_project::import::{
    envelope_from_pcm, import_animvis, visemes_from_csv, visemes_from_phonetic_text,
};
use anim_project::schema::dialogue::{CueSource, StableId, VisemeCue, VisemeId};
use anim_project::schema::face_override::{
    CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelLibrary, FaceCelOverride,
    FaceKey, OverrideId,
};

fn cue(viseme: u8, start: f64, end: f64) -> VisemeCue {
    VisemeCue {
        id: StableId::from_u64(start as u64 * 100 + end as u64),
        viseme: VisemeId::from_u8(viseme),
        start: FramePos::from_f64(start),
        end: FramePos::from_f64(end),
        strength: 1.0,
        source: CueSource::Manual,
    }
}

#[test]
fn every_importer_produces_an_identical_ordered_cue_list() {
    let table = b"# dialogue\nAH,0,6\nEE,6,12\nMM,12,18\n";

    let a = import_animvis(table).unwrap();
    let b = import_animvis(table).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.len(), 3);
    for w in a.windows(2) {
        assert!(w[0].start.to_f64() <= w[1].start.to_f64());
    }

    let csv = visemes_from_csv(table).unwrap();
    assert_eq!(csv.len(), a.len());
    for (x, y) in a.iter().zip(csv.iter()) {
        assert_eq!(x.viseme, y.viseme);
        assert_eq!(x.start, y.start);
        assert_eq!(x.end, y.end);
    }

    let phonetic = visemes_from_phonetic_text("AH EE MM", 6).unwrap();
    assert_eq!(phonetic.len(), 3);
    let phonetic_again = visemes_from_phonetic_text("AH EE MM", 6).unwrap();
    assert_eq!(phonetic, phonetic_again);

    let samples: Vec<i16> = (0..120).map(|i| ((i * 211) % 4000 - 2000) as i16).collect();
    let pcm = envelope_from_pcm(&samples, 12, 0.1).unwrap();
    let pcm_again = envelope_from_pcm(&samples, 12, 0.1).unwrap();
    assert_eq!(pcm, pcm_again);
}

#[test]
fn bad_viseme_timing_is_rejected_before_any_mutation() {
    // A zero duration is rejected.
    assert!(import_animvis(b"AH,6,6\n").is_err());
    // Out-of-order timecodes are rejected.
    assert!(import_animvis(b"AH,10,12\nEE,2,4\n").is_err());
    assert!(visemes_from_csv(b"AH,10,12\nEE,2,4\n").is_err());
}

#[test]
fn a_flat_pcm_envelope_produces_silence_and_never_invents_mouth_movement() {
    let samples = vec![0_i16; 256];
    let cues = envelope_from_pcm(&samples, 12, 0.1).unwrap();
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].viseme, VisemeId::from_u8(0));
    assert!(cues[0].strength.abs() < 1e-12);

    // The face solver applies no mouth movement for a silence cue.
    let mut weights = ChannelWeights::canonical();
    let out = viseme_to_channels(&cues, FramePos::from_f64(5.0), &mut weights).unwrap();
    assert_eq!(out, Some(VisemeId::from_u8(0)));
    assert!(weights.get(channel_id("jaw_open").unwrap()).abs() < 1e-12);
}

#[test]
fn every_canonical_viseme_maps_to_channels() {
    for v in 0..=12u8 {
        let map = viseme_channel_map(VisemeId::from_u8(v));
        if v == 0 {
            assert!(map.is_empty());
        } else {
            assert!(!map.is_empty(), "viseme {v} has no channel mapping");
            for (channel, value) in map {
                assert!(channel.index() < anim_character::face::CHANNEL_COUNT);
                assert!((0.0..=1.0).contains(&value));
            }
        }
    }
}

#[test]
fn dialogue_cues_stay_within_one_authored_frame_after_a_seek() {
    let cues = import_animvis(b"AH,0,12\nEE,12,24\nMM,24,36\n").unwrap();

    // Seek to arbitrary frames: the cue the solver reports must be the
    // authored cue, or the neighbour when the frame is within one authored
    // frame of a boundary.
    for frame in [0.0_f64, 6.0, 11.5, 12.0, 17.0, 23.5, 24.0, 35.0] {
        let mut weights = ChannelWeights::canonical();
        let active =
            viseme_to_channels(&cues, FramePos::from_f64(frame), &mut weights).unwrap();
        let index = cues
            .iter()
            .position(|c| frame >= c.start.to_f64() && frame < c.end.to_f64())
            .expect("the frame is covered by a cue");
        let authored = cues[index].viseme;

        let mut acceptable = vec![authored];
        if (frame - cues[index].start.to_f64()).abs() <= 1.0 && index > 0 {
            acceptable.push(cues[index - 1].viseme);
        }
        if (frame - cues[index].end.to_f64()).abs() <= 1.0 && index + 1 < cues.len() {
            acceptable.push(cues[index + 1].viseme);
        }
        let active = active.expect("a covered frame must resolve a cue");
        assert!(
            acceptable.contains(&active),
            "frame {frame} resolved {active:?}, expected one of {acceptable:?}"
        );
    }
}

#[test]
fn a_seek_to_a_frame_resolves_the_same_cue_as_a_forward_run() {
    let cues = import_animvis(b"AH,0,12\nEE,12,24\nMM,24,36\n").unwrap();
    // Forward run.
    let mut forward: Vec<Option<VisemeId>> = Vec::new();
    for f in 0..36 {
        let mut weights = ChannelWeights::canonical();
        forward.push(
            viseme_to_channels(&cues, FramePos::from_f64(f as f64), &mut weights).unwrap(),
        );
    }
    // Random-access seeks resolve the same cues.
    for f in [0_usize, 5, 11, 12, 17, 23, 24, 30, 35] {
        let mut weights = ChannelWeights::canonical();
        let seeked =
            viseme_to_channels(&cues, FramePos::from_f64(f as f64), &mut weights).unwrap();
        assert_eq!(seeked, forward[f], "frame {f} disagrees after a seek");
    }
}

#[test]
fn coarticulation_uses_the_neighbouring_cues_with_fixed_weights() {
    let cues = vec![cue(2, 0.0, 10.0), cue(1, 10.0, 20.0), cue(5, 20.0, 30.0)];

    // The active cue alone.
    let mut solo = ChannelWeights::canonical();
    viseme_to_channels(&[cue(1, 0.0, 20.0)], FramePos::from_f64(15.0), &mut solo).unwrap();

    // The active cue with its neighbours.
    let mut blended = ChannelWeights::canonical();
    viseme_to_channels(&cues, FramePos::from_f64(15.0), &mut blended).unwrap();

    let jaw = channel_id("jaw_open").unwrap();
    let round = channel_id("mouth_round").unwrap();
    // The neighbouring OO bleeds into the AH.
    assert!(blended.get(round) > solo.get(round) + 1e-9);
    // And the bleed is bounded by the fixed coarticulation weight.
    assert!(blended.get(round) <= COARTICULATION_NEXT_WEIGHT + 1e-9);
    assert!(blended.get(jaw) > 0.0);
}

#[test]
fn a_missing_cel_key_blocks_the_strict_export() {
    let library = FaceCelLibrary::new();
    let key = FaceKey::simple(0, 0, 0);
    assert!(select_face_cel(&key, &library).is_err());
    // The fallback must be explicitly allowed.
    assert!(select_face_cel_with_fallback(&key, &library, false).is_err());
}

#[test]
fn the_cel_override_culling_matches_the_expected_layer_visibility() {
    let mut library = FaceCelLibrary::new();
    let key = FaceKey {
        expression: 1,
        intensity: 3,
        viseme: Some(VisemeId::from_u8(1)),
        camera_side: 0,
        lid: 0,
        jaw: 2,
        effects: 0,
    };
    library.insert(key, CelRef("closeup_ah".into()));

    let selection = select_face_cel(&key, &library).unwrap();
    assert!(!selection.fallback);
    assert_eq!(selection.cel, CelRef("closeup_ah".into()));

    // The override publishes the cull mask of the layer it replaces.
    let override_record = FaceCelOverride {
        id: OverrideId::from_u64(1),
        range: (FramePos::from_f64(0.0), FramePos::from_f64(24.0)),
        key,
        cel: CelRef("closeup_ah".into()),
        layer: FaceCelLayer::Mouth,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask(0b0011),
        priority: 4,
    };
    assert!(override_record.covers(FramePos::from_f64(12.0)));
    // Bit 0 (the jaw) and bit 1 (the mouth) are culled; bit 2 is not.
    assert!(override_record.cull_mask.contains(0));
    assert!(override_record.cull_mask.contains(1));
    assert!(!override_record.cull_mask.contains(2));
}

#[test]
fn the_nearest_cel_fallback_is_reported() {
    let mut library = FaceCelLibrary::new();
    library.insert(FaceKey::simple(9, 9, 9), CelRef("fallback".into()));
    let key = FaceKey::simple(0, 0, 0);
    let selection = select_face_cel_with_fallback(&key, &library, true).unwrap();
    assert!(selection.fallback);
    assert_eq!(selection.cel, CelRef("fallback".into()));
}

#[test]
fn the_cel_key_is_built_from_the_solved_weights() {
    let mut weights = ChannelWeights::canonical();
    weights.set(channel_id("expression_smile").unwrap(), 0.9);
    weights.set(channel_id("jaw_open").unwrap(), 0.5);
    let key =
        anim_character::face::build_cel_key(&weights, Some(VisemeId::from_u8(2)), 1, 0.5);
    assert_eq!(key.expression, 0);
    assert_eq!(key.viseme, Some(VisemeId::from_u8(2)));
    assert_eq!(key.camera_side, 1);
    assert_eq!(key.lid, 2);
    assert_eq!(key.jaw, 2);
}
