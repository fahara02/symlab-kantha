//! The diarization error rate, through the public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use kantha_core::{Der, DerSettings, Label, ScoreError, Segment, der};

fn segment(start: u64, end: u64, speaker: &str) -> Segment {
    Segment {
        start,
        end,
        speaker: Label::new(speaker).unwrap(),
    }
}

fn plain(reference: &[Segment], hypothesis: &[Segment]) -> Der {
    der(reference, hypothesis, DerSettings::default()).unwrap()
}

// covers: REQ-KANTHA-011
#[test]
fn a_perfect_hypothesis_with_other_names_scores_zero() {
    let reference = [segment(0, 100, "alice"), segment(100, 300, "bob")];
    let hypothesis = [segment(0, 100, "S2"), segment(100, 300, "S1")];
    let scored = plain(&reference, &hypothesis);
    assert_eq!(scored.permille(), Some(0));
    assert_eq!(scored.scored, 300);
    let pairs: Vec<(&str, &str)> = scored
        .mapping
        .iter()
        .map(|(left, right)| (left.as_str(), right.as_str()))
        .collect();
    assert_eq!(pairs, vec![("alice", "S2"), ("bob", "S1")]);
}

// covers: REQ-KANTHA-011
#[test]
fn missed_false_alarm_and_confusion_are_counted_apart() {
    let reference = [segment(0, 100, "a"), segment(100, 200, "b")];
    // 0..80 right, 80..100 confused with b's speaker, 100..150 right, 150..200 missed,
    // 200..230 false alarm.
    let hypothesis = [
        segment(0, 80, "x"),
        segment(80, 150, "y"),
        segment(200, 230, "y"),
    ];
    let scored = plain(&reference, &hypothesis);
    assert_eq!(
        (scored.missed, scored.false_alarm, scored.confusion),
        (50, 30, 20)
    );
    assert_eq!(scored.scored, 200);
    assert_eq!(scored.permille(), Some(500));
}

// covers: REQ-KANTHA-011
#[test]
fn the_mapping_is_the_best_one_to_one_not_the_greedy_one() {
    // x shares 60 with a and 50 with b; y shares 40 with a and nothing with b. Greedy takes
    // a-x (60) and leaves b with nobody: 60 correct. Best is a-y (40) and b-x (50): 90.
    let reference = [segment(0, 100, "a"), segment(100, 150, "b")];
    let hypothesis = [segment(0, 40, "y"), segment(40, 150, "x")];
    let scored = plain(&reference, &hypothesis);
    assert_eq!(scored.confusion, 60);
    assert_eq!(scored.errors(), 60);
}

// covers: REQ-KANTHA-012
#[test]
fn the_collar_leaves_samples_around_reference_boundaries_unscored() {
    let reference = [segment(1_000, 2_000, "a"), segment(2_000, 3_000, "b")];
    // The change is found 100 samples late.
    let hypothesis = [segment(1_000, 2_100, "x"), segment(2_100, 3_000, "y")];
    let without = plain(&reference, &hypothesis);
    assert_eq!(without.confusion, 100);
    let settings = DerSettings {
        collar_samples: 250,
        skip_overlap: false,
    };
    let with = der(&reference, &hypothesis, settings).unwrap();
    assert_eq!(with.errors(), 0);
    // 2000 samples of speech, less 250 inside each end and 500 around the change.
    assert_eq!(with.scored, 2_000 - 250 - 250 - 500);
}

// covers: REQ-KANTHA-013
#[test]
fn overlapped_reference_speech_counts_each_speaker_or_is_skipped() {
    let reference = [segment(0, 100, "a"), segment(50, 150, "b")];
    let hypothesis = [segment(0, 100, "x"), segment(100, 150, "y")];
    let counted = plain(&reference, &hypothesis);
    // 50..100 has two reference speakers and one hypothesis speaker: b is missed there.
    assert_eq!((counted.scored, counted.missed), (200, 50));
    let settings = DerSettings {
        collar_samples: 0,
        skip_overlap: true,
    };
    let skipped = der(&reference, &hypothesis, settings).unwrap();
    assert_eq!((skipped.scored, skipped.errors()), (100, 0));
}

// covers: REQ-KANTHA-014
#[test]
fn an_empty_reference_has_zero_or_no_rate_and_rates_round_once() {
    assert_eq!(plain(&[], &[]).permille(), Some(0));
    assert_eq!(plain(&[], &[segment(0, 10, "x")]).permille(), None);
    // 1 sample wrong in 2000 is half a permille: it rounds up to 1.
    let reference = [segment(0, 2_000, "a")];
    let hypothesis = [segment(1, 2_000, "x")];
    assert_eq!(plain(&reference, &hypothesis).permille(), Some(1));
    let sum = plain(&reference, &hypothesis).plus(&plain(&reference, &reference));
    assert_eq!((sum.scored, sum.errors()), (4_000, 1));
}

#[test]
fn bad_segments_and_too_many_speakers_are_refused() {
    let bad = [segment(10, 10, "a")];
    assert_eq!(
        der(&bad, &[], DerSettings::default()),
        Err(ScoreError::BadSegment {
            reference: true,
            index: 0
        })
    );
    let many: Vec<Segment> = (0..13)
        .map(|index| segment(index * 10, index * 10 + 10, &format!("s{index}")))
        .collect();
    assert_eq!(
        der(&many, &many, DerSettings::default()),
        Err(ScoreError::TooManySpeakers)
    );
}
