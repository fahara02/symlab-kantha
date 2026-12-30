//! The reference backend at every sample rate it takes: dialogues synthesized at 8, 44.1 and
//! 48 kHz are brought to 16 kHz inside the backend, and the turns come back on the clip's own
//! samples, within DER bounds, the same every time. Synthesized voices only.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::print_stderr,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

mod support;

use kantha_core::{DerSettings, Label, Segment, der};
use kantha_proto::WireEnrollment;
use kantha_sidecar::{Backend, DiarizeInput, Found, ReferenceBackend};
use support::{Line, converted, dialogue, dialogue_at, interview, meeting};

fn input<'a>(pcm: &'a [i16], rate: u32, enrolled: &'a [WireEnrollment]) -> DiarizeInput<'a> {
    DiarizeInput {
        session: 1,
        sample_rate: rate,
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

/// DER in thousandths without a collar and with a quarter-second one, at `rate`.
fn rates_of(reference: &[Segment], found: &Found, rate: u32) -> (u64, u64) {
    let collar = u64::from(rate) / 4;
    let tight = der(reference, &segments(found), DerSettings::default()).unwrap();
    let loose = der(
        reference,
        &segments(found),
        DerSettings::default().with_collar_samples(collar),
    )
    .unwrap();
    (tight.permille().unwrap(), loose.permille().unwrap())
}

/// Diarizes `pcm` at `rate` twice, checks the turns lie in the clip and are the same both
/// times, prints the DER and gives it (without a collar, with one).
fn measure(name: &str, pcm: &[i16], reference: &[Segment], rate: u32) -> (u64, u64) {
    let found = ReferenceBackend::default()
        .diarize(&input(pcm, rate, &[]))
        .unwrap();
    let samples = pcm.len() as u64;
    assert!(
        found
            .turns
            .iter()
            .all(|turn| turn.start < turn.end && turn.end <= samples),
        "{name} at {rate}: a turn outside the clip"
    );
    let again = ReferenceBackend::default()
        .diarize(&input(pcm, rate, &[]))
        .unwrap();
    assert_eq!(found, again, "{name} at {rate}: not the same twice");
    let (tight, loose) = rates_of(reference, &found, rate);
    eprintln!(
        "{name} at {rate} Hz: {} turns; DER {tight} permille without a collar, {loose} permille \
         with a 250 ms collar",
        found.turns.len()
    );
    (tight, loose)
}

/// The reference turns of a 16 kHz dialogue in samples at `rate`.
fn at_rate(reference: &[Segment], rate: u32) -> Vec<Segment> {
    let scale = |sample: u64| sample * u64::from(rate) / 16_000;
    reference
        .iter()
        .map(|segment| Segment {
            start: scale(segment.start),
            end: scale(segment.end),
            speaker: segment.speaker.clone(),
        })
        .collect()
}

// covers: REQ-KANTHA-051
#[test]
fn the_same_dialogues_recorded_at_every_rate_keep_the_der_bounds_of_sixteen_kilohertz() {
    let mut measured = Vec::new();
    for rate in [8_000_u32, 44_100, 48_000] {
        for (name, lines, seed, bounds) in [
            ("interview", interview(), 11, (40, 20)),
            ("meeting", meeting(), 23, (60, 30)),
        ] {
            let (pcm, reference) = dialogue(&lines, seed);
            let recorded = converted(&pcm, f64::from(rate));
            let scores = measure(name, &recorded, &at_rate(&reference, rate), rate);
            measured.push((name, rate, scores, bounds));
        }
    }
    for (name, rate, (tight, loose), (tight_max, loose_max)) in measured {
        assert!(tight <= tight_max, "{name} at {rate}: {tight} permille");
        assert!(loose <= loose_max, "{name} at {rate}: {loose} permille");
    }
}

// covers: REQ-KANTHA-051
#[test]
fn dialogues_synthesized_at_every_rate_are_diarized_and_two_voices_told_apart() {
    // Voices synthesized at another rate are other voices (their pulses alias differently, and
    // the thresholds were chosen at 16 kHz): two voices keep a bound, three are measured only.
    let mut measured = Vec::new();
    for rate in [8_000_u32, 44_100, 48_000] {
        let (pcm, reference) = dialogue_at(&interview(), 11, f64::from(rate));
        measured.push((
            rate,
            measure("synthesized interview", &pcm, &reference, rate),
        ));
        let (pcm, reference) = dialogue_at(&meeting(), 23, f64::from(rate));
        let _measured_only = measure("synthesized meeting", &pcm, &reference, rate);
    }
    for (rate, (tight, loose)) in measured {
        assert!(tight <= 50, "interview at {rate}: {tight} permille");
        assert!(loose <= 20, "interview at {rate}: {loose} permille");
    }
}

// covers: REQ-KANTHA-051
#[test]
fn a_voice_enrolled_at_one_rate_is_recognised_at_another() {
    // The guest's voice alone, as in REQ-KANTHA-045, recorded (converted) at each rate.
    let (alone, _) = dialogue(
        &[Line {
            voice: 1,
            seconds: 4.0,
            pause: 0.0,
        }],
        99,
    );
    let (pcm, reference) = dialogue(&interview(), 11);
    let guest: u64 = reference
        .iter()
        .filter(|segment| segment.speaker.as_str() == "v1")
        .map(|segment| segment.end - segment.start)
        .sum();
    for rate in [8_000_u32, 44_100, 48_000] {
        let mut backend = ReferenceBackend::default();
        let measured = backend
            .enroll(&converted(&alone, f64::from(rate)), rate)
            .unwrap();
        let voice = WireEnrollment {
            enrolled: "guest".to_owned(),
            backend: measured.backend,
            values: measured.values,
        };
        // Enrolled at `rate`, heard at 16 kHz; then enrolled at 16 kHz, heard at `rate`.
        let found = backend
            .diarize(&input(&pcm, 16_000, std::slice::from_ref(&voice)))
            .unwrap();
        let (right, wrong) = matched(&found, &reference);
        eprintln!(
            "enrolled at {rate} Hz, heard at 16 kHz: {right} of {guest} samples of the guest \
             matched, {wrong} of others"
        );
        assert!(right * 10 >= guest * 8, "{rate}: {right} of {guest}");
        assert!(wrong * 20 <= guest, "{rate}: {wrong} wrong");
        let measured = backend.enroll(&alone, 16_000).unwrap();
        let voice = WireEnrollment {
            values: measured.values,
            ..voice
        };
        let heard = converted(&pcm, f64::from(rate));
        let found = backend
            .diarize(&input(&heard, rate, std::slice::from_ref(&voice)))
            .unwrap();
        let scale = |sample: u64| sample * u64::from(rate) / 16_000;
        let at_rate: Vec<Segment> = reference
            .iter()
            .map(|segment| Segment {
                start: scale(segment.start),
                end: scale(segment.end),
                speaker: segment.speaker.clone(),
            })
            .collect();
        let (right, wrong) = matched(&found, &at_rate);
        let guest_at_rate = scale(guest);
        eprintln!(
            "enrolled at 16 kHz, heard at {rate} Hz: {right} of {guest_at_rate} samples of the \
             guest matched, {wrong} of others"
        );
        assert!(
            right * 10 >= guest_at_rate * 8,
            "{rate}: {right} of {guest_at_rate}"
        );
        assert!(wrong * 20 <= guest_at_rate, "{rate}: {wrong} wrong");
    }
}

/// Samples of the guest (`v1`) and of others that the matches cover.
fn matched(found: &Found, reference: &[Segment]) -> (u64, u64) {
    let mut right = 0;
    let mut wrong = 0;
    for seen in &found.matches {
        for segment in reference {
            let shared = seen
                .end
                .min(segment.end)
                .saturating_sub(seen.start.max(segment.start));
            if segment.speaker.as_str() == "v1" {
                right += shared;
            } else {
                wrong += shared;
            }
        }
    }
    (right, wrong)
}
