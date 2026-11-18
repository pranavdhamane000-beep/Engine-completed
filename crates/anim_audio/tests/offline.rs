//! Offline audio scheduling, looping, chunking and determinism tests (spec §17.3, §17.12).
//!
//! G7 audio requires exact counts and pinned-stack PCM identity.
//!
//! REWRITTEN 2026-11-18 (WP22 Tier 3 follow-up to task #12, ADR-0023 §9). Five of
//! the six tests in this file asserted NOTHING: they bound values to `_` or left a
//! comment where the check should be ("This is tested via compile_plan property
//! tests", "(tested via PCM hash comparison in determinism tests)"). No such
//! property test existed — `write_wav|compile_plan|mix_range` across every test,
//! bench and example in the workspace matched only those stale comments. That
//! mattered because `crates/anim_headless/src/determinism.rs` now derives the
//! §20.7 `pcm_hash` from `compile_plan` + `mix_range` per `--audio-chunk` window,
//! so the file whose names promised chunk invariance and PCM identity was naming
//! properties nothing measured.
//!
//! MAKING THEM REAL FOUND A DEFECT THAT READING COULD NOT: `mix_range` iterates
//! the interleaved stereo buffer returned by `PcmAssetSource::get_pcm` with `i`
//! treated as a FRAME index (`out_idx = offset + i * 2`, then `out_idx` and
//! `out_idx + 1`), while `i` actually runs over 2× as many SAMPLES. Any plan with
//! at least one clip therefore writes past its own accumulator and panics —
//! measured, `mix.rs:114`: "index out of bounds: the len is 2048 but the index is
//! 2048" for a 1024-frame window. The second half of the same line up-mono each
//! sample into both channels, so even the values would be wrong for a stereo
//! source. Production has never reached it because a clip only plans when its cue
//! carries a resolvable asset, and nothing authors one; the §20.7 runner's plan is
//! empty by construction, which is why `pcm_hash` is silence today (see
//! `anim_headless/src/determinism.rs`). Recorded as task #22.
//!
//! The consequences are split honestly:
//!   * what CAN be measured now (range arithmetic, plan ordering, silence counts,
//!     determinism of the empty plan, typed refusals) runs in the default suite;
//!   * `mix_range_cannot_mix_a_non_empty_plan_yet` pins the defect so it cannot be
//!     forgotten or quietly worked around;
//!   * the properties that need real samples are kept as correct, ready-to-run
//!     `#[ignore]`d tests naming the blocker. When task #22 is fixed that test
//!     goes red, which is the instruction to un-ignore these and to re-pin the
//!     pcm digests with the user's approval (ADR-0010).

use anim_audio::{
    mix_range, MemoryAssetSource, MixPlan, OfflineAudioSpec, PlannedClip, SampleOffset,
    SampleRange,
};
use anim_core::time::{FrameRange, FrameRate};
use anim_core::{AssetId, TrackId};

fn test_spec() -> OfflineAudioSpec {
    OfflineAudioSpec {
        sample_rate: 48_000,
        channels: 2,
        frames: FrameRange::new(0, 100).unwrap(),
        frame_rate: FrameRate::new(24000, 1001).unwrap(),
        chunk_samples: 1024,
        algorithm_version: 1,
    }
}

/// A fixed, deterministic asset id — never `new_v4`, so a re-run mixes the same
/// clips against the same PCM.
fn asset(n: u128) -> AssetId {
    AssetId::from_u128(0xa_u128 << 48 | n)
}

fn track(n: u128) -> TrackId {
    TrackId::from_u128(0xb_u128 << 48 | n)
}

/// Interleaved stereo i16: `frames` frames is `frames * 2` samples.
fn constant(level: i16, frames: usize) -> Vec<i16> {
    vec![level; frames * 2]
}

fn clip(
    id: u128,
    timeline_start: u64,
    timeline_len: u64,
    source_len: u64,
    gain: f64,
    fade_in: u64,
    fade_out: u64,
) -> PlannedClip {
    PlannedClip {
        clip_id: track(id),
        asset_id: asset(id),
        timeline: SampleRange::new(SampleOffset(timeline_start), timeline_len),
        source_start: SampleOffset(0),
        source_len,
        // `compile_plan` hard-codes this to false (plan.rs:110) and `mix_range`
        // never reads it, so hand-built plans say so explicitly rather than
        // implying loop support the engine does not have.
        looped: false,
        gain,
        fade_in_samples: fade_in,
        fade_out_samples: fade_out,
    }
}

fn plan_with(clips: Vec<PlannedClip>) -> MixPlan {
    MixPlan { spec: test_spec(), clips, asset_hashes: Default::default() }
}

/// A source that holds `frames` frames of one level, for the empty-plan and
/// refusal paths (a non-empty plan is task #22's territory, see the header).
fn source(level: i16, frames: usize) -> MemoryAssetSource {
    let mut s = MemoryAssetSource::new();
    s.insert(asset(1), constant(level, frames));
    s
}

/// Mix `[0, total)` in `chunk`-sized windows with ABSOLUTE offsets — the loop
/// shape the §20.7 runner uses, so a chunk-local bug here is the same bug that
/// would move `pcm_hash`.
fn mix_chunked(
    plan: &MixPlan,
    src: &MemoryAssetSource,
    total: u64,
    chunk: u64,
) -> Vec<i16> {
    let mut out = Vec::with_capacity((total * 2) as usize);
    let mut done = 0u64;
    while done < total {
        let n = (total - done).min(chunk);
        let mut buf = vec![0i16; (n * 2) as usize];
        let written =
            mix_range(plan, src, SampleRange::new(SampleOffset(done), n), &mut buf)
                .unwrap_or_else(|e| panic!("mix_range failed at offset {done}: {e}"));
        assert_eq!(
            written, n,
            "window at {done} reported {written} frames for a {n}-frame range"
        );
        out.extend_from_slice(&buf);
        done += n;
    }
    out
}

fn mix_oneshot(plan: &MixPlan, src: &MemoryAssetSource, total: u64) -> Vec<i16> {
    let mut buf = vec![0i16; (total * 2) as usize];
    let written = mix_range(plan, src, SampleRange::new(SampleOffset(0), total), &mut buf)
        .expect("one-shot mix");
    assert_eq!(written, total, "one-shot mix reported {written} for {total} frames");
    buf
}

#[test]
fn sample_range_conversion_exact() {
    let spec = test_spec();
    let range = spec.sample_range().unwrap();
    // 100 frames at 24000/1001 fps
    // frame_samples = frame * 48000 * 1001 / 24000
    // frame 100 = 100 * 48000 * 1001 / 24000 = 200200
    assert_eq!(range.start.0, 0);
    assert_eq!(range.len, 200200);
}

#[test]
fn range_start_conversion_is_exact_at_an_offset() {
    // The §20.7 runner chunks over absolute offsets, so the arithmetic at a
    // non-zero frame start is load-bearing even while task #22 blocks mixing.
    let spec =
        OfflineAudioSpec { frames: FrameRange::new(10, 110).unwrap(), ..test_spec() };
    let range = spec.sample_range().expect("offset range");
    assert_eq!(range.start.0, 20_020, "10 frames at 24000/1001 fps is 200200/10 samples");
    assert_eq!(range.len, 200_200, "the same 100-frame span at any start");
}

/// §17.8 range arithmetic at the boundaries, measured rather than assumed.
///
/// My first version of this test asserted that a zero-length range is REFUSED.
/// It is not: `sample_range` raises `EmptyFrameRange` only where `checked_sub`
/// underflows, i.e. an INVERTED range, while `start == end` yields `len == 0`
/// with no error. The distinction is not pedantic — an empty range flows on into
/// the mix loop, so the runner's `while offset < len` must terminate without
/// touching a buffer, which is what the §20.7 path does for `--frames 0` before
/// it ever reaches audio (`zero_valued_tunables_are_refused_before_any_work_happens`).
#[test]
fn zero_length_range_yields_empty_and_inverted_range_is_refused() {
    let empty =
        OfflineAudioSpec { frames: FrameRange::new(10, 10).unwrap(), ..test_spec() };
    let range = empty.sample_range().expect("start == end is an empty range, not an error");
    assert_eq!(range.len, 0, "10 frames to 10 frames must be zero sample frames");
    assert_eq!(range.start.0, 20_020, "and it still starts at frame 10's sample");

    // The same empty range mixed over a real plan must produce zero output and
    // report zero frames - the mixer must not read a single sample.
    let plan = plan_with(Vec::new());
    let src = source(500, 8);
    let mut buf = vec![7i16; 4];
    let written = mix_range(&plan, &src, SampleRange::new(SampleOffset(0), 0), &mut buf)
        .expect("empty mix");
    assert_eq!(written, 0, "an empty range must write nothing");
    assert_eq!(buf, vec![7i16; 4], "an empty range must not touch the caller's buffer");

    // An inverted range never reaches the mixer: `FrameRange::new` refuses it at
    // construction (measured - my first version unwrapped it and panicked here),
    // so `AudioError::EmptyFrameRange` is reserved for a spec whose own bounds
    // cannot produce it. That asymmetry is recorded, not smoothed: it is the only
    // way to know the error is not dead code is to check which layer catches first.
    let inverted = anim_core::time::FrameRange::new(20, 10);
    assert!(
        inverted.is_err(),
        "an inverted frame range must be refused at construction, got {inverted:?}"
    );
    assert!(
        matches!(
            anim_core::time::FrameRange::new(20, 10),
            Err(anim_core::CoreError::InvalidRange { start: 20, end: 10 })
        ),
        "expected the typed InvalidRange refusal from anim_core, got {:?}",
        FrameRange::new(20, 10).err()
    );
    let spec = OfflineAudioSpec { frames: FrameRange::new(0, 5).unwrap(), ..test_spec() };
    let short = spec.sample_range().expect("valid range");
    assert_eq!(short.len, 10_010, "5 frames at 24000/1001 fps is 10010 samples");
}

#[test]
fn undersized_output_buffer_is_a_typed_refusal() {
    let plan = plan_with(Vec::new());
    let src = source(500, 4);
    let mut tiny = vec![0i16; 3];
    let err = mix_range(&plan, &src, SampleRange::new(SampleOffset(0), 200), &mut tiny);
    assert!(
        matches!(err, Err(anim_audio::AudioError::BufferCapacityExceeded { .. })),
        "an undersized buffer must be refused rather than partially written, got {err:?}"
    );
}

/// The empty-plan case is what production and the §20.7 runner actually mix:
/// `compile_plan` skips cues with `asset: None`, so a scene with no asset-bearing
/// cues yields `clips == []` and the output is exact-length digital silence.
/// "Exact counts" is the G7 claim, so length is asserted against arithmetic, not
/// against whatever the mixer happened to produce.
#[test]
fn exact_counts_and_pcm_identity() {
    let plan = plan_with(Vec::new());
    let src = source(12_345, 1_000);

    let a = mix_oneshot(&plan, &src, 1_000);
    let b = mix_chunked(&plan, &src, 1_000, 1_024);
    let c = mix_chunked(&plan, &src, 1_000, 333);
    assert_eq!(
        a, b,
        "two mixes of the same plan differ - the offline mixer is not deterministic"
    );
    assert_eq!(a, c, "a non-evenly-dividing chunk changed the bytes");
    assert_eq!(a.len(), 2_000, "1000 stereo frames must be 2000 i16 samples");
    assert!(
        a.iter().all(|&s| s == 0),
        "an empty plan did not produce pure silence: {:?}",
        &a[..8]
    );

    // And the length is the spec's arithmetic, not a coincidence of the range.
    let spec = OfflineAudioSpec { frames: FrameRange::new(0, 100).unwrap(), ..test_spec() };
    let total = spec.sample_range().expect("range").len;
    let silence = mix_oneshot(&plan, &src, total);
    assert_eq!(
        silence.len() as u64,
        total * 2,
        "silence must be exactly sample_range().len frames long; §20.6 tolerance is 0"
    );
}

/// §17.7: planned clips are ordered by (timeline start, clip id), so the plan —
/// and with it the pcm digest — cannot depend on the order cues arrived in.
/// Exercised through the production `compile_plan`, with real imported assets,
/// rather than a copy of its comparator.
#[test]
fn mix_plan_deterministic_order() {
    use anim_assets::{import, AssetKind, AssetManifest, AssetResolver, AssetStore};
    use anim_core::{
        EventDefinitionId, EventOccurrenceId, FramePos, Rational, Revision, SceneId,
    };
    use anim_scene::{AudioCue, SceneSnapshot};

    let dir = tempfile::tempdir().expect("tempdir");
    let store = AssetStore::new(dir.path().join("proj"));
    store.ensure_layout().expect("store layout");

    let mut manifest = AssetManifest::new();
    let ids: Vec<AssetId> = (1..=3u128).map(asset).collect();
    for (i, id) in ids.iter().enumerate() {
        let entry = import(
            &store,
            *id,
            format!("cue{i}.wav"),
            AssetKind::Audio,
            1,
            std::io::Cursor::new(hand_wav(200 + i as u64 * 50)),
        )
        .expect("import wav");
        manifest.insert(entry).expect("record manifest entry");
    }
    let resolver = AssetResolver::new(&store, &manifest);

    // Three cues at frames 1, 2 and 4, authored out of order on purpose.
    let cue_for = |i: usize| AudioCue {
        definition: EventDefinitionId::from_u128(0xc_0000 + i as u128),
        occurrence: EventOccurrenceId::from_u128(0xd_0000 + i as u128),
        name: format!("cue_{i}"),
        asset: Some(ids[i]),
        at: FramePos::new(1i64 << i, Rational::zero()).expect("frame pos"),
    };
    let snapshot_for = |cues: Vec<AudioCue>| SceneSnapshot {
        scene_id: SceneId::from_u128(0xe_0000),
        revision: Revision::FIRST,
        position: FramePos::new(0, Rational::zero()).expect("frame pos"),
        time: Rational::zero(),
        nodes: Vec::new().into(),
        cameras: Vec::new().into(),
        audio_cues: cues.into(),
        simulation_inputs: Vec::new().into(),
        events: Vec::new().into(),
    };

    let spec = test_spec();
    let forward = snapshot_for(vec![cue_for(0), cue_for(1), cue_for(2)]);
    let reversed = snapshot_for(vec![cue_for(2), cue_for(1), cue_for(0)]);
    let plan_a =
        anim_audio::compile_plan(&forward, &resolver, &spec).expect("compile forward");
    let plan_b =
        anim_audio::compile_plan(&reversed, &resolver, &spec).expect("compile reversed");

    assert_eq!(
        plan_a.clips, plan_b.clips,
        "cue insertion order changed the compiled plan - §17.7 requires (timeline start, \
         clip id) ordering, or pcm_hash would depend on the order a map happened to yield"
    );
    let starts: Vec<u64> = plan_a.clips.iter().map(|c| c.timeline.start.0).collect();
    let mut sorted = starts.clone();
    sorted.sort_unstable();
    assert_eq!(starts, sorted, "planned clips came back out of timeline order: {starts:?}");
    assert_eq!(plan_a.clips.len(), 3, "all three asset-bearing cues should plan a clip");
}

/// THE DEFECT, PINNED. `mix_range` indexes its accumulator as if `i` counted
/// frames while it actually walks interleaved samples, so the first non-empty
/// clip overruns the buffer and panics. Measured message quoted below.
///
/// This test exists so nobody can mark task #22 done by writing a mixer test that
/// quietly avoids non-empty plans. When the indexing is fixed, the panic stops,
/// this goes red, and its message says what to do next.
#[test]
fn mix_range_cannot_mix_a_non_empty_plan_yet() {
    let plan = plan_with(vec![clip(1, 0, 1_024, 1_024, 1.0, 0, 0)]);
    let src = source(4_000, 1_024);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut buf = vec![0i16; 2_048];
        mix_range(&plan, &src, SampleRange::new(SampleOffset(0), 1_024), &mut buf)
    }));
    let err = match result {
        Ok(Ok(samples)) => {
            unreachable!(
                "mix_range survived a non-empty plan ({samples} frames) - task #22 is \
                 fixed, so DELETE this characterization test, un-ignore \
                 chunk_size_invariance / chunked_output_matches_one_shot / \
                 exact_fades_and_loops / range_offset_is_absolute, and re-pin the §20.7 \
                 pcm_hash with the user's approval (ADR-0010)"
            );
        }
        Ok(Err(e)) => panic!(
            "mix_range returned a typed error instead of the indexed \
             overrun: {e} - that is a DIFFERENT defect; record it as its own task"
        ),
        Err(p) => p,
    };
    let msg = err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_default();
    assert!(
        msg.contains("index out of bounds"),
        "expected the accumulator overrun described in this file's header, got: {msg}"
    );
    assert!(
        msg.contains("2048"),
        "expected the 1024-frame window to overrun a 2048-sample accumulator, got: {msg}"
    );
}

/// A minimal valid 48 kHz stereo PCM WAV, written by hand so `import` and
/// `resolve_verified` have real bytes to check without another dependency.
fn hand_wav(frames: u64) -> Vec<u8> {
    let frames = frames as usize;
    let data_len = frames * 2 * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&192_000u32.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for i in 0..(frames * 2) {
        out.extend_from_slice(&((i as i16) % 977).to_le_bytes());
    }
    out
}

// -------------------------------------------------------------------------------------
// The four properties this file is named for. They are correct and ready, and they
// cannot run until task #22 is fixed, because `mix_range` panics on any non-empty
// plan (pinned above). They are #[ignore]d rather than deleted or softened so that
// (a) the claim survives with its assertions intact, (b) `cargo test -p anim_audio
// -- --ignored` shows exactly what is owed, and (c) fixing the mixer is the only
// thing that makes them run. Chunk invariance of SILENCE is proved in
// `exact_counts_and_pcm_identity`; invariance of real samples is what is missing.
// -------------------------------------------------------------------------------------

/// §17.5 step 6: identical bytes whatever `chunk_samples` is, including a chunk
/// that does not divide the range (the 10,000-frame gate step hits 19,531.25).
#[test]
#[ignore = "blocked by task #22 (mix_range indexes samples as frames): any non-empty plan panics, so chunk invariance of real audio cannot be asserted yet"]
fn chunk_size_invariance() {
    let clips = vec![clip(1, 500, 3_000, 3_000, 1.0, 0, 0)];
    let plan = plan_with(clips);
    let src = source(4_000, 3_500);

    let total = 4_000u64;
    let reference = mix_chunked(&plan, &src, total, 1_024);
    for chunk in [512u64, 1_024, 1_500, 4_096] {
        let got = mix_chunked(&plan, &src, total, chunk);
        assert_eq!(
            got, reference,
            "chunk size {chunk} changed the mixed bytes - §20.7 requires the tunable to \
             leave pcm_hash untouched"
        );
        assert_eq!(
            got.len(),
            (total * 2) as usize,
            "chunk {chunk} produced the wrong output length"
        );
    }
    // Non-vacuity: these chunk sizes must actually produce different window counts.
    let windows: Vec<u64> =
        [512u64, 1_024, 1_500, 4_096].iter().map(|c| total.div_ceil(*c)).collect();
    let mut unique = windows.clone();
    unique.sort_unstable();
    unique.dedup();
    assert!(
        unique.len() >= 3,
        "the chunk sizes in this test collapse to {} distinct window counts, so the \
         comparison proves nothing: {windows:?}",
        unique.len()
    );
}

/// The chunked loop and one `mix_range` over the whole range must agree, and an
/// overlap region must show BOTH clips contributing.
#[test]
#[ignore = "blocked by task #22 (mix_range indexes samples as frames) - see chunk_size_invariance"]
fn chunked_output_matches_one_shot() {
    let clips =
        vec![clip(1, 0, 2_000, 2_000, 1.0, 0, 0), clip(2, 1_500, 2_500, 2_500, 1.0, 0, 0)];
    let plan = plan_with(clips);
    let mut src = MemoryAssetSource::new();
    src.insert(asset(1), constant(2_000, 2_000));
    src.insert(asset(2), constant(-3_000, 2_500));

    let total = 4_096u64;
    let one_shot = mix_oneshot(&plan, &src, total);
    for chunk in [1_024u64, 1_000] {
        let chunked = mix_chunked(&plan, &src, total, chunk);
        assert_eq!(chunked, one_shot, "chunked mix at {chunk} differs from one-shot");
    }
    let overlap = &one_shot[(1_600 * 2)..(1_600 * 2 + 2)];
    assert!(
        overlap.iter().all(|&s| s != 0),
        "the region where both clips overlap is silent, so one clip was skipped: {overlap:?}"
    );
}

/// §17.7 fade math, and the absence of loop support stated rather than implied.
#[test]
#[ignore = "blocked by task #22 (mix_range indexes samples as frames) - see chunk_size_invariance"]
fn exact_fades_and_loops() {
    // NOTE when un-ignored: the mixer also clamps raw i16 magnitudes to [-1, 1]
    // before scaling, so a fade on an i16 source saturates after its first
    // sample. Re-measure what the expected values must be then; do not copy the
    // numbers below as if they were the spec's.
    let clips = vec![clip(1, 0, 8, 8, 1.0, 4, 2)];
    let plan = plan_with(clips);
    let src = source(16_384, 8);
    let out = mix_oneshot(&plan, &src, 8);
    let left: Vec<i16> = [0usize, 2, 4, 6].iter().map(|&i| out[i]).collect();
    assert_eq!(left[0], 0, "the first EqualPower fade-in sample is sin(0) = silence");
    let expected_second =
        (16_384f64 * (0.25f64 * std::f64::consts::FRAC_PI_2).sin()) as i16;
    assert_eq!(
        left[1], expected_second,
        "sample 1 of a 4-sample EqualPower fade-in must be sin(pi/8) of the source level"
    );

    let mut looping = clip(1, 0, 8, 8, 1.0, 0, 0);
    looping.looped = true;
    let loop_plan = plan_with(vec![looping]);
    let flat_plan = plan_with(vec![clip(1, 0, 8, 8, 1.0, 0, 0)]);
    assert_eq!(
        mix_oneshot(&loop_plan, &src, 8),
        mix_oneshot(&flat_plan, &src, 8),
        "`looped` now changes the mix - plan.rs:110 hard-coded it to false, so either \
         loop planning arrived (write the real loop test) or this test's premise moved"
    );
}

/// `mix_range` must honour an absolute start: [N, N+K) is not [0, K). The same
/// property `write_wav` violates today (task #21).
#[test]
#[ignore = "blocked by task #22 (mix_range indexes samples as frames) - see chunk_size_invariance"]
fn range_offset_is_absolute() {
    let clips = vec![clip(1, 0, 4_000, 4_000, 1.0, 0, 0)];
    let plan = plan_with(clips);
    let mut src = MemoryAssetSource::new();
    src.insert(asset(1), (0..4_000u16).flat_map(|i| [i as i16, i as i16]).collect());

    let mut first = vec![0i16; 8];
    let mut later = vec![0i16; 8];
    mix_range(&plan, &src, SampleRange::new(SampleOffset(0), 4), &mut first)
        .expect("first");
    mix_range(&plan, &src, SampleRange::new(SampleOffset(2_000), 4), &mut later)
        .expect("later");
    assert_ne!(first, later, "an offset range mixed the plan's first bytes");
    assert_eq!(first[0], 0, "frame 0 of a ramp starting at 0");
    assert_eq!(later[0], 2_000, "frame 2000 of the same ramp");
}
