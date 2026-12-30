//! The reference backend on synthesized dialogues with known turns: DER bounds, voice
//! detection, enrollment and verification, session labels, and refusals.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::print_stderr,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

mod support;

use kantha_core::{Der, DerSettings, Label, Segment, der};
use kantha_proto::WireEnrollment;
use kantha_sidecar::{Backend, BackendFailure, DiarizeInput, Found, ReferenceBackend};
use support::{Line, dialogue, interview, meeting};

/// A quarter of a second at 16 kHz.
const COLLAR: u64 = 4_000;

fn input<'a>(pcm: &'a [i16], session: u64, enrolled: &'a [WireEnrollment]) -> DiarizeInput<'a> {
    DiarizeInput {
        session,
        sample_rate: 16_000,
        speakers_max: None,
        enrolled,
        pcm,
    }
}

fn segments(found: &Found) -> Vec<Segment> {
    found
        .turns
        .iter()
        .map(|turn| Segment {
            start: turn.start,
            end: turn.end,
            speaker: Label::numbered("s", turn.label),
        })
        .collect()
}

fn scored(reference: &[Segment], found: &Found, collar: u64) -> Der {
    let settings = DerSettings::default().with_collar_samples(collar);
    der(reference, &segments(found), settings).unwrap()
}

fn report(name: &str, reference: &[Segment], found: &Found) -> (u64, u64) {
    let tight = scored(reference, found, 0);
    let loose = scored(reference, found, COLLAR);
    eprintln!(
        "{name}: {} turns; DER {} permille without a collar (missed {}, false alarm {}, \
         confusion {} of {} samples), {} permille with a 250 ms collar",
        found.turns.len(),
        tight.permille().unwrap(),
        tight.missed,
        tight.false_alarm,
        tight.confusion,
        tight.scored,
        loose.permille().unwrap()
    );
    (tight.permille().unwrap(), loose.permille().unwrap())
}

// covers: REQ-KANTHA-043
#[test]
fn two_speakers_are_told_apart_within_the_der_bound() {
    let (pcm, reference) = dialogue(&interview(), 11);
    let found = ReferenceBackend::default()
        .diarize(&input(&pcm, 1, &[]))
        .unwrap();
    let (tight, loose) = report("interview", &reference, &found);
    assert!(loose <= 20, "DER {loose} permille with the collar");
    assert!(tight <= 40, "DER {tight} permille without a collar");
    let labels: std::collections::BTreeSet<u32> =
        found.turns.iter().map(|turn| turn.label).collect();
    assert_eq!(labels.len(), 2);
}

// covers: REQ-KANTHA-043
#[test]
fn three_speakers_are_told_apart_within_the_der_bound() {
    let (pcm, reference) = dialogue(&meeting(), 23);
    let found = ReferenceBackend::default()
        .diarize(&input(&pcm, 1, &[]))
        .unwrap();
    let (tight, loose) = report("meeting", &reference, &found);
    assert!(loose <= 30, "DER {loose} permille with the collar");
    assert!(tight <= 60, "DER {tight} permille without a collar");
}

// covers: REQ-KANTHA-043
#[test]
fn a_most_speakers_figure_from_the_host_is_kept() {
    let (pcm, _) = dialogue(&meeting(), 23);
    let mut limited = input(&pcm, 1, &[]);
    limited.speakers_max = Some(2);
    let found = ReferenceBackend::default().diarize(&limited).unwrap();
    let labels: std::collections::BTreeSet<u32> =
        found.turns.iter().map(|turn| turn.label).collect();
    assert!(labels.len() <= 2, "{labels:?}");
}

// covers: REQ-KANTHA-042
#[test]
fn voice_detection_finds_the_speech_and_the_silence() {
    let lines = [
        Line {
            voice: 0,
            seconds: 1.5,
            pause: 1.0,
        },
        Line {
            voice: 1,
            seconds: 2.0,
            pause: 1.2,
        },
        Line {
            voice: 2,
            seconds: 1.0,
            pause: 0.0,
        },
    ];
    let (pcm, reference) = dialogue(&lines, 5);
    let found = ReferenceBackend::default()
        .diarize(&input(&pcm, 1, &[]))
        .unwrap();
    assert_eq!(found.turns.len(), 3, "{:?}", found.turns);
    for (turn, truth) in found.turns.iter().zip(&reference) {
        let start_error = turn.start.abs_diff(truth.start);
        let end_error = turn.end.abs_diff(truth.end);
        eprintln!("voice: start off by {start_error}, end off by {end_error} samples");
        assert!(
            start_error <= 1_600,
            "start {} vs {}",
            turn.start,
            truth.start
        );
        assert!(end_error <= 1_600, "end {} vs {}", turn.end, truth.end);
    }
    let silence = vec![3_i16; 32_000];
    let quiet = ReferenceBackend::default()
        .diarize(&input(&silence, 1, &[]))
        .unwrap();
    assert!(quiet.turns.is_empty());
}

// covers: REQ-KANTHA-045
#[test]
fn an_enrolled_voice_is_recognised_and_another_is_not() {
    let mut backend = ReferenceBackend::default();
    let (alone, _) = dialogue(
        &[Line {
            voice: 1,
            seconds: 4.0,
            pause: 0.0,
        }],
        99,
    );
    let measured = backend.enroll(&alone, 16_000).unwrap();
    assert_eq!(measured.backend, "reference-1");
    let enrolled = [WireEnrollment {
        enrolled: "guest".to_owned(),
        backend: measured.backend.clone(),
        values: measured.values.clone(),
    }];
    let (pcm, reference) = dialogue(&interview(), 11);
    let found = backend.diarize(&input(&pcm, 2, &enrolled)).unwrap();
    assert!(!found.matches.is_empty());
    let guest: u64 = reference
        .iter()
        .filter(|segment| segment.speaker.as_str() == "v1")
        .map(|segment| segment.end - segment.start)
        .sum();
    let mut right = 0_u64;
    let mut wrong = 0_u64;
    for found_match in &found.matches {
        for segment in &reference {
            let start = found_match.start.max(segment.start);
            let end = found_match.end.min(segment.end);
            if end > start {
                if segment.speaker.as_str() == "v1" {
                    right += end - start;
                } else {
                    wrong += end - start;
                }
            }
        }
    }
    eprintln!("voiceprint: {right} of {guest} samples of the guest matched, {wrong} of others");
    assert!(right * 10 >= guest * 8, "{right} of {guest}");
    assert!(wrong * 20 <= guest, "{wrong} wrong");
    let other_backend = [WireEnrollment {
        backend: "another-1".to_owned(),
        ..enrolled[0].clone()
    }];
    let found = backend.diarize(&input(&pcm, 3, &other_backend)).unwrap();
    assert!(found.matches.is_empty());
    let short = &alone[..8_000];
    assert_eq!(
        backend.enroll(short, 16_000),
        Err(BackendFailure::TooLittleSpeech)
    );
}

// covers: REQ-KANTHA-046
#[test]
fn a_speaker_keeps_its_label_across_clips_of_one_session() {
    let (pcm, reference) = dialogue(&interview(), 11);
    let cut = reference[4].start as usize;
    let mut backend = ReferenceBackend::default();
    let first = backend.diarize(&input(&pcm[..cut], 7, &[])).unwrap();
    let second = backend.diarize(&input(&pcm[cut..], 7, &[])).unwrap();
    let label_at = |found: &Found, sample: u64| {
        found
            .turns
            .iter()
            .find(|turn| turn.start <= sample && sample < turn.end)
            .map(|turn| turn.label)
    };
    let middle = |segment: &Segment| (segment.start + segment.end) / 2;
    let host_first = label_at(&first, middle(&reference[0])).unwrap();
    let guest_first = label_at(&first, middle(&reference[1])).unwrap();
    let offset = cut as u64;
    let host_second = label_at(&second, middle(&reference[4]) - offset).unwrap();
    let guest_second = label_at(&second, middle(&reference[5]) - offset).unwrap();
    assert_ne!(host_first, guest_first);
    assert_eq!((host_first, guest_first), (host_second, guest_second));
    assert_eq!(backend.sessions(), 1);
    let fresh = backend.diarize(&input(&pcm[cut..], 8, &[])).unwrap();
    assert_eq!(label_at(&fresh, middle(&reference[4]) - offset), Some(1));
    backend.end_session(7);
    backend.end_session(8);
    assert_eq!(backend.sessions(), 0);
}

// covers: REQ-KANTHA-047
#[test]
fn other_sample_rates_and_empty_clips_are_refused() {
    let mut backend = ReferenceBackend::default();
    let pcm = vec![0_i16; 16_000];
    for rate in [0, 11_025, 22_050, 32_000, 96_000] {
        let mut other = input(&pcm, 1, &[]);
        other.sample_rate = rate;
        assert_eq!(
            backend.diarize(&other),
            Err(BackendFailure::Refused),
            "{rate}"
        );
        assert_eq!(
            backend.enroll(&pcm, rate),
            Err(BackendFailure::Refused),
            "{rate}"
        );
    }
    for rate in kantha_sidecar::REFERENCE_SAMPLE_RATES {
        let mut taken = input(&pcm, 1, &[]);
        taken.sample_rate = rate;
        assert_eq!(
            backend.diarize(&taken).map(|found| found.turns.len()),
            Ok(0)
        );
        assert_eq!(
            backend.enroll(&pcm, rate),
            Err(BackendFailure::TooLittleSpeech)
        );
    }
    assert_eq!(
        backend.diarize(&input(&[], 1, &[])),
        Err(BackendFailure::Refused)
    );
    // Five minutes at 16 kHz is the longest clip at any rate.
    let long = vec![0_i16; kantha_sidecar::CLIP_SAMPLES_MAX * 3 + 3];
    let mut too_long = input(&long, 1, &[]);
    too_long.sample_rate = 48_000;
    assert_eq!(backend.diarize(&too_long), Err(BackendFailure::Refused));
}
