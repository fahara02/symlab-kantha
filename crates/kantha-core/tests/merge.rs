//! The resolver and the attribution to parts and words, through the public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use kantha_core::{
    Evidence, Label, MergeError, MergeSettings, Part, Permille, RawTurn, Resolver,
    SPEAKER_KEYS_MAX, ScopedTurns, SpeakerId, Turn, VoiceMatch, WordSpan, attribute_parts,
    attribute_words,
};

fn label(text: &str) -> Label {
    Label::new(text).unwrap()
}

fn raw(start: u64, end: u64, name: &str, confidence: Option<u16>) -> RawTurn {
    RawTurn {
        start,
        end,
        label: label(name),
        confidence: confidence.map(|value| Permille::new(value).unwrap()),
    }
}

fn scoped(scope: u64, turns: Vec<RawTurn>) -> Vec<ScopedTurns> {
    vec![ScopedTurns { scope, turns }]
}

fn part(number: u32, start: u64, length: u64, role: Option<&str>) -> Part {
    Part {
        number,
        start,
        length,
        role: role.map(label),
    }
}

fn voice(start: u64, end: u64, enrolled: &str, score: u16) -> VoiceMatch {
    VoiceMatch {
        start,
        end,
        enrolled: label(enrolled),
        score: Permille::new(score).unwrap(),
    }
}

/// The turns as (start, end, speaker number).
fn shape(turns: &[Turn]) -> Vec<(u64, u64, u32)> {
    turns
        .iter()
        .map(|turn| (turn.start, turn.end, turn.speaker.0))
        .collect()
}

fn resolve(resolver: &mut Resolver, evidence: &Evidence<'_>) -> Vec<(u64, u64, u32)> {
    shape(&resolver.resolve(evidence).unwrap().turns)
}

// covers: REQ-KANTHA-001
#[test]
fn empty_backwards_and_overflowing_evidence_is_left_out_and_counted() {
    let provider = scoped(0, vec![raw(10, 10, "A", None), raw(20, 5, "A", None)]);
    let clusters = scoped(1, vec![raw(0, 100, "s1", None)]);
    let parts = [part(0, u64::MAX, 10, Some("host"))];
    let matches = [voice(7, 3, "alice", 900)];
    let evidence = Evidence::new()
        .with_parts(&parts)
        .with_provider(&provider)
        .with_clusters(&clusters)
        .with_matches(&matches);
    let resolution = Resolver::default().resolve(&evidence).unwrap();
    assert_eq!(resolution.dropped, 4);
    assert_eq!(shape(&resolution.turns), vec![(0, 100, 1)]);
}

// covers: REQ-KANTHA-001
#[test]
fn seeded_random_evidence_never_panics_and_never_overlaps() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move |bound: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % bound
    };
    for _ in 0..300 {
        let mut turns = Vec::new();
        for _ in 0..next(12) {
            let start = next(1_000);
            let name = ["A", "B", "C"][next(3) as usize];
            turns.push(raw(start, start + next(400), name, Some(next(1001) as u16)));
        }
        let provider = scoped(next(3), turns);
        let parts = [part(0, next(500), next(500), Some("guest"))];
        let matches = [voice(next(900), next(900), "alice", next(1001) as u16)];
        let evidence = Evidence::new()
            .with_parts(&parts)
            .with_provider(&provider)
            .with_matches(&matches);
        let turns = Resolver::default().resolve(&evidence).unwrap().turns;
        for pair in turns.windows(2) {
            assert!(pair[0].end <= pair[1].start, "turns overlap: {pair:?}");
        }
    }
}

// covers: REQ-KANTHA-002
#[test]
fn overlapping_turns_give_each_sample_one_speaker_by_confidence_then_canonical_order() {
    let provider = scoped(
        0,
        vec![
            raw(0, 100, "A", Some(600)),
            raw(50, 150, "B", Some(900)),
            raw(140, 200, "C", Some(900)),
        ],
    );
    let evidence = Evidence::new().with_provider(&provider);
    let turns = resolve(&mut Resolver::default(), &evidence);
    // B outranks A where both speak; B and C tie on confidence, and B comes first in the
    // canonical order (it starts earlier), so B keeps 140..150.
    assert_eq!(turns, vec![(0, 50, 1), (50, 150, 2), (150, 200, 3)]);
}

// covers: REQ-KANTHA-003
#[test]
fn host_label_beats_voiceprint_beats_provider_beats_cluster() {
    let clusters = scoped(9, vec![raw(0, 400, "s1", Some(1000))]);
    let provider = scoped(0, vec![raw(100, 400, "A", Some(1000))]);
    let matches = [voice(200, 400, "alice", 700)];
    let parts = [part(0, 300, 100, Some("chair"))];
    let evidence = Evidence::new()
        .with_parts(&parts)
        .with_provider(&provider)
        .with_clusters(&clusters)
        .with_matches(&matches);
    let mut resolver = Resolver::default();
    let turns = resolve(&mut resolver, &evidence);
    assert_eq!(
        turns,
        vec![(0, 100, 1), (100, 200, 2), (200, 300, 3), (300, 400, 4)]
    );
    assert_eq!(
        resolver.speaker(SpeakerId(3)).unwrap().enrolled,
        Some(label("alice"))
    );
    assert_eq!(
        resolver.speaker(SpeakerId(4)).unwrap().role,
        Some(label("chair"))
    );
}

// covers: REQ-KANTHA-004
#[test]
fn a_labelled_part_covers_its_speech_or_the_whole_part_when_nothing_else_is_known() {
    let parts = [
        part(0, 0, 1_000, Some("guest")),
        part(1, 1_000, 500, Some("host")),
    ];
    let provider = scoped(0, vec![raw(100, 300, "A", None), raw(500, 700, "B", None)]);
    let evidence = Evidence::new().with_parts(&parts).with_provider(&provider);
    let turns = resolve(&mut Resolver::default(), &evidence);
    assert_eq!(turns, vec![(100, 300, 1), (500, 700, 1), (1_000, 1_500, 2)]);
}

// covers: REQ-KANTHA-005
#[test]
fn speaker_numbers_follow_first_appearance_and_never_change_across_calls() {
    let mut resolver = Resolver::default();
    let first = scoped(77, vec![raw(0, 100, "s2", None), raw(100, 200, "s1", None)]);
    let evidence = Evidence::new().with_clusters(&first);
    assert_eq!(
        resolve(&mut resolver, &evidence),
        vec![(0, 100, 1), (100, 200, 2)]
    );
    let second = scoped(
        77,
        vec![raw(300, 400, "s3", None), raw(400, 500, "s1", None)],
    );
    let evidence = Evidence::new().with_clusters(&second);
    assert_eq!(
        resolve(&mut resolver, &evidence),
        vec![(300, 400, 3), (400, 500, 2)]
    );
    assert_eq!(resolver.speakers().len(), 3);
}

// covers: REQ-KANTHA-006
#[test]
fn an_anonymous_label_mostly_under_a_role_becomes_that_speaker_in_later_parts() {
    let mut resolver = Resolver::default();
    let parts = [part(0, 0, 1_000, Some("interviewer"))];
    let clusters = scoped(
        5,
        vec![raw(0, 900, "s1", None), raw(900, 1_000, "s2", None)],
    );
    let evidence = Evidence::new().with_parts(&parts).with_clusters(&clusters);
    assert_eq!(resolve(&mut resolver, &evidence), vec![(0, 1_000, 1)]);
    // The later part has no label: s1 was linked to the interviewer, so it is still speaker 1;
    // s3 was never heard before and is new.
    let later = scoped(
        5,
        vec![raw(2_000, 2_500, "s1", None), raw(2_500, 3_000, "s3", None)],
    );
    let evidence = Evidence::new().with_clusters(&later);
    assert_eq!(
        resolve(&mut resolver, &evidence),
        vec![(2_000, 2_500, 1), (2_500, 3_000, 2)]
    );
    assert_eq!(
        resolver.speaker(SpeakerId(1)).unwrap().role,
        Some(label("interviewer"))
    );
}

// covers: REQ-KANTHA-006
#[test]
fn a_label_only_partly_under_a_named_speaker_is_not_linked() {
    let mut resolver = Resolver::default();
    let clusters = scoped(5, vec![raw(0, 1_000, "s1", None)]);
    let matches = [voice(0, 400, "alice", 900)];
    let evidence = Evidence::new()
        .with_clusters(&clusters)
        .with_matches(&matches);
    assert_eq!(
        resolve(&mut resolver, &evidence),
        vec![(0, 400, 1), (400, 1_000, 2)]
    );
}

// covers: REQ-KANTHA-007
#[test]
fn provider_labels_mean_the_same_speaker_only_within_their_scope() {
    let mut resolver = Resolver::default();
    let mut provider = scoped(0, vec![raw(0, 100, "A", None)]);
    provider.extend(scoped(1, vec![raw(200, 300, "A", None)]));
    let evidence = Evidence::new().with_provider(&provider);
    assert_eq!(
        resolve(&mut resolver, &evidence),
        vec![(0, 100, 1), (200, 300, 2)]
    );
}

// covers: REQ-KANTHA-008
#[test]
fn parts_get_their_turns_cut_to_their_samples_and_their_main_speaker() {
    let turns = [
        Turn {
            start: 0,
            end: 150,
            speaker: SpeakerId(2),
            confidence: None,
        },
        Turn {
            start: 150,
            end: 400,
            speaker: SpeakerId(1),
            confidence: None,
        },
    ];
    let parts = [
        part(3, 100, 100, None),
        part(4, 200, 100, None),
        part(5, 900, 10, None),
    ];
    let attributed = attribute_parts(&turns, &parts);
    assert_eq!(attributed[0].part, 3);
    // 50 samples each: the tie goes to the lower number.
    assert_eq!(attributed[0].speaker, Some(SpeakerId(1)));
    assert_eq!(
        shape(&attributed[0].turns),
        vec![(100, 150, 2), (150, 200, 1)]
    );
    assert_eq!(attributed[1].speaker, Some(SpeakerId(1)));
    assert_eq!(attributed[2].speaker, None);
    assert!(attributed[2].turns.is_empty());
}

// covers: REQ-KANTHA-009
#[test]
fn words_take_the_speaker_they_overlap_most_and_runs_group_them() {
    let turns = [
        Turn {
            start: 1_000,
            end: 1_300,
            speaker: SpeakerId(1),
            confidence: None,
        },
        Turn {
            start: 1_300,
            end: 1_600,
            speaker: SpeakerId(2),
            confidence: None,
        },
    ];
    let the_part = part(0, 1_000, 1_000, None);
    let words = [
        WordSpan { start: 0, end: 100 },
        WordSpan {
            start: 150,
            end: 290,
        },
        WordSpan {
            start: 280,
            end: 400,
        },
        WordSpan {
            start: 700,
            end: 800,
        },
        WordSpan { start: 50, end: 40 },
    ];
    let runs = attribute_words(&turns, &the_part, &words);
    let shown: Vec<(u32, u32, u32)> = runs
        .iter()
        .map(|run| (run.from_word, run.to_word, run.speaker.0))
        .collect();
    // Word 3 overlaps no turn and word 4 is empty: both take the part's speaker (1 and 2 have
    // 300 samples each; the tie goes to 1).
    assert_eq!(shown, vec![(0, 1, 1), (2, 2, 2), (3, 4, 1)]);
}

// covers: REQ-KANTHA-010
#[test]
fn turns_of_one_speaker_join_across_a_short_gap_only() {
    let provider = scoped(
        0,
        vec![
            raw(0, 100, "A", Some(1000)),
            raw(150, 250, "A", Some(500)),
            raw(400, 500, "A", None),
        ],
    );
    let evidence = Evidence::new().with_provider(&provider);
    let settings = MergeSettings::default().with_join_gap_samples(50);
    let resolution = Resolver::new(settings).resolve(&evidence).unwrap();
    assert_eq!(shape(&resolution.turns), vec![(0, 250, 1), (400, 500, 1)]);
    assert_eq!(resolution.turns[0].confidence, Permille::new(750));
    assert_eq!(resolution.turns[1].confidence, None);
}

// covers: REQ-KANTHA-017
#[test]
fn the_order_of_evidence_does_not_matter_and_evidence_twice_counts_once() {
    let forward = vec![raw(0, 100, "A", Some(500)), raw(50, 200, "B", Some(500))];
    let mut backward = forward.clone();
    backward.reverse();
    let mut twice = forward.clone();
    twice.extend(forward.clone());
    let run = |turns: Vec<RawTurn>| {
        let provider = scoped(0, turns);
        let evidence = Evidence::new().with_provider(&provider);
        Resolver::default().resolve(&evidence).unwrap()
    };
    assert_eq!(run(forward.clone()), run(backward));
    assert_eq!(run(forward), run(twice));
}

// covers: REQ-KANTHA-018
#[test]
fn a_call_that_fails_changes_nothing() {
    let mut resolver = Resolver::default();
    let turns = (0..=SPEAKER_KEYS_MAX as u64)
        .map(|index| raw(index, index + 1, &format!("L{index}"), None))
        .collect();
    let provider = scoped(0, turns);
    let evidence = Evidence::new().with_provider(&provider);
    assert_eq!(
        resolver.resolve(&evidence),
        Err(MergeError::TooManySpeakers)
    );
    assert!(resolver.speakers().is_empty());
    let small = scoped(0, vec![raw(0, 10, "A", None)]);
    let evidence = Evidence::new().with_provider(&small);
    assert_eq!(resolve(&mut resolver, &evidence), vec![(0, 10, 1)]);
}

fn keeping_overlap() -> Resolver {
    Resolver::new(MergeSettings::default().with_keep_overlap(true))
}

// covers: REQ-KANTHA-019
#[test]
fn one_source_saying_two_speakers_at_once_gives_overlapping_turns_when_overlap_is_kept() {
    let provider = scoped(
        0,
        vec![raw(0, 1_000, "A", None), raw(600, 1_500, "B", None)],
    );
    let evidence = Evidence::new().with_provider(&provider);
    assert_eq!(
        resolve(&mut keeping_overlap(), &evidence),
        vec![(0, 1_000, 1), (600, 1_500, 2)]
    );
    // Off (the default), every sample has one speaker: A comes first in the canonical order.
    assert_eq!(
        resolve(&mut Resolver::default(), &evidence),
        vec![(0, 1_000, 1), (1_000, 1_500, 2)]
    );
}

// covers: REQ-KANTHA-019
#[test]
fn two_sources_disagreeing_are_not_overlap_and_one_agreeing_with_the_winner_is() {
    // Two scopes of one provider (two requests over the same samples) disagree: not believed.
    let mut provider = scoped(0, vec![raw(0, 1_000, "A", None)]);
    provider.extend(scoped(1, vec![raw(500, 1_500, "C", None)]));
    let evidence = Evidence::new().with_provider(&provider);
    assert_eq!(
        resolve(&mut keeping_overlap(), &evidence),
        vec![(0, 1_000, 1), (1_000, 1_500, 2)]
    );
    // A voice match names A, which the provider heard together with B: the provider agrees
    // with the voiceprint about A, so B speaks alongside alice.
    let provider = scoped(
        0,
        vec![raw(0, 1_000, "A", None), raw(500, 1_500, "B", None)],
    );
    let matches = [voice(0, 1_000, "alice", 900)];
    let evidence = Evidence::new()
        .with_provider(&provider)
        .with_matches(&matches);
    let mut resolver = keeping_overlap();
    assert_eq!(
        resolve(&mut resolver, &evidence),
        vec![(0, 1_000, 1), (500, 1_500, 2)]
    );
    assert_eq!(
        resolver.speaker(SpeakerId(1)).unwrap().enrolled,
        Some(label("alice"))
    );
    assert_eq!(
        resolve(&mut Resolver::default(), &evidence),
        vec![(0, 1_000, 1), (1_000, 1_500, 2)]
    );
}

// covers: REQ-KANTHA-019
#[test]
fn with_overlap_a_turn_joins_only_across_a_gap_no_other_speaker_spoke_in() {
    let provider = scoped(
        0,
        vec![
            raw(0, 100, "A", None),
            raw(50, 150, "B", None),
            raw(160, 300, "A", None),
            raw(400, 450, "B", None),
            raw(420, 500, "A", None),
        ],
    );
    let evidence = Evidence::new().with_provider(&provider);
    let settings = MergeSettings::default()
        .with_keep_overlap(true)
        .with_join_gap_samples(100);
    let turns = resolve(&mut Resolver::new(settings), &evidence);
    // A's gap 100..160 is short, but B spoke in it until 150: not joined. A's gap 300..420 and
    // B's gap 150..400 are longer than 100: not joined either.
    assert_eq!(
        turns,
        vec![
            (0, 100, 1),
            (50, 150, 2),
            (160, 300, 1),
            (400, 450, 2),
            (420, 500, 1)
        ]
    );
}

// covers: REQ-KANTHA-013, REQ-KANTHA-019
#[test]
fn overlapping_turns_score_overlapped_reference_speech_and_one_at_a_time_misses_it() {
    use kantha_core::{DerSettings, Segment, der};
    let provider = scoped(
        0,
        vec![raw(0, 1_000, "A", None), raw(600, 1_500, "B", None)],
    );
    let evidence = Evidence::new().with_provider(&provider);
    let reference = [
        Segment {
            start: 0,
            end: 1_000,
            speaker: label("a"),
        },
        Segment {
            start: 600,
            end: 1_500,
            speaker: label("b"),
        },
    ];
    let score = |resolver: &mut Resolver, settings: DerSettings| {
        let turns = resolver.resolve(&evidence).unwrap().turns;
        let hypothesis: Vec<Segment> = turns.iter().map(Segment::from_turn).collect();
        der(&reference, &hypothesis, settings).unwrap()
    };
    let kept = score(&mut keeping_overlap(), DerSettings::default());
    assert_eq!((kept.scored, kept.errors()), (1_900, 0));
    let single = score(&mut Resolver::default(), DerSettings::default());
    // 600..1000 has two reference speakers and one hypothesis speaker: b is missed there.
    assert_eq!(
        (single.scored, single.missed, single.confusion),
        (1_900, 400, 0)
    );
    let skipped = score(
        &mut Resolver::default(),
        DerSettings::default().with_skip_overlap(true),
    );
    assert_eq!((skipped.scored, skipped.errors()), (1_100, 0));
}
