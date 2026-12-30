//! Same in, same out: the same sound gives the same turns, matches and voiceprints, byte for
//! byte, from fresh backends and from a backend that has served other clips before. `cargo
//! xtask same` runs this file and prints the digests, to compare across machines.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::print_stderr,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

mod support;

use kantha_core::fnv1a;
use kantha_proto::{Message, WireEnrollment, encode};
use kantha_sidecar::{Backend, DiarizeInput, ReferenceBackend};
use support::{Line, dialogue, interview, meeting};

/// The answer to a clip as protocol bytes, and their digest.
fn answer(backend: &mut ReferenceBackend, pcm: &[i16], enrolled: &[WireEnrollment]) -> Vec<u8> {
    let input = DiarizeInput {
        session: 1,
        sample_rate: 16_000,
        speakers_max: None,
        enrolled,
        pcm,
    };
    let found = backend.diarize(&input).unwrap();
    encode(&Message::Diarized {
        id: 1,
        turns: found.turns,
        matches: found.matches,
    })
    .unwrap()
}

// covers: REQ-KANTHA-044
#[test]
fn the_same_sound_gives_the_same_answer_byte_for_byte() {
    let (enroll_clip, _) = dialogue(
        &[Line {
            voice: 0,
            seconds: 3.0,
            pause: 0.0,
        }],
        4,
    );
    let measured = ReferenceBackend::default()
        .enroll(&enroll_clip, 16_000)
        .unwrap();
    let again = ReferenceBackend::default()
        .enroll(&enroll_clip, 16_000)
        .unwrap();
    assert_eq!(measured, again);
    let enrolled = [WireEnrollment {
        enrolled: "host".to_owned(),
        backend: measured.backend,
        values: measured.values,
    }];
    for (name, lines, seed) in [("interview", interview(), 11), ("meeting", meeting(), 23)] {
        let (pcm, _) = dialogue(&lines, seed);
        let first = answer(&mut ReferenceBackend::default(), &pcm, &enrolled);
        let second = answer(&mut ReferenceBackend::default(), &pcm, &enrolled);
        assert_eq!(first, second, "{name}");
        // A backend that served another session before gives the same answer in a new one.
        let mut used = ReferenceBackend::default();
        let other = DiarizeInput {
            session: 99,
            sample_rate: 16_000,
            speakers_max: None,
            enrolled: &[],
            pcm: &enroll_clip,
        };
        used.diarize(&other).unwrap();
        assert_eq!(answer(&mut used, &pcm, &enrolled), first, "{name}");
        eprintln!("{name}: answer digest {:016x}", fnv1a(&first));
    }
}
