//! A model in a program of its own, plugged in without changing Kantha: the real sidecar binary
//! runs `kantha-external-example` (which reads its answers from a file here), and the hub sees
//! it through `kantha-client` and `kantha-core` like any backend, overlapped speech and voice
//! matches included.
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

use std::path::{Path, PathBuf};
use std::time::Duration;

use kantha_client::contract::{ContractInput, check};
use kantha_client::{
    DiarizeFailure, DiarizeRequest, Diarizer, EnrollRequest, Sidecar, SidecarCommand, Supervision,
};
use kantha_core::{Enrollment, Evidence, Label, MergeSettings, Resolver, ScopedTurns};

const SIDECAR: &str = env!("CARGO_BIN_EXE_kantha-sidecar");
const EXAMPLE: &str = env!("CARGO_BIN_EXE_kantha-external-example");

/// What the example program answers: A and B overlap from 8 000 to 16 000; each has an
/// embedding; enrolling gives A's embedding as the voiceprint.
const ANSWERS: &str = "turn 0 16000 A 900\n\
                       turn 8000 32000 B 800\n\
                       turn 40000 48000 A 700\n\
                       embedding A 100 200 300\n\
                       embedding B -300 200 -100\n\
                       voiceprint 100 200 300\n";

/// The answers in a file of this test's own.
fn answers_file(name: &str, text: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("kantha-{name}-{}.txt", std::process::id()));
    std::fs::write(&path, text).unwrap();
    path
}

fn sidecar(answers: &Path) -> Sidecar {
    let answers = answers.to_str().unwrap();
    let arguments = [
        "--backend",
        "external",
        "--program",
        EXAMPLE,
        "--argument",
        "--answers",
        "--argument",
        answers,
    ];
    let sidecar = Sidecar::start(
        SidecarCommand::new(SIDECAR, &arguments),
        Supervision::default(),
    );
    assert!(sidecar.wait_ready(Duration::from_secs(10)));
    sidecar
}

// covers: REQ-KANTHA-052
#[test]
fn an_external_program_plugs_in_and_its_overlapping_turns_reach_the_resolver() {
    let path = answers_file("external-overlap", ANSWERS);
    let sidecar = sidecar(&path);
    let sound = vec![100_i16; 32_000];
    let mut request = DiarizeRequest::new(&sound, 16_000, 9, Duration::from_secs(5));
    request.start = 48_000;
    let found = sidecar.diarize(&request).unwrap();
    // The turn at 40 000 does not fit a clip of 32 000 samples, so the program left it out.
    let turns: Vec<(u64, u64, &str)> = found
        .turns
        .iter()
        .map(|turn| (turn.start, turn.end, turn.label.as_str()))
        .collect();
    assert_eq!(turns, vec![(48_000, 64_000, "s1"), (56_000, 80_000, "s2")]);
    // The same speaker names in a later clip of the session are the same labels.
    let again = sidecar.diarize(&request).unwrap();
    assert_eq!(found.turns, again.turns);
    let clusters = [ScopedTurns {
        scope: 9,
        turns: found.turns,
    }];
    let evidence = Evidence::new().with_clusters(&clusters);
    let mut resolver = Resolver::new(MergeSettings::default().with_keep_overlap(true));
    let resolved = resolver.resolve(&evidence).unwrap().turns;
    let shape: Vec<(u64, u64, u32)> = resolved
        .iter()
        .map(|turn| (turn.start, turn.end, turn.speaker.0))
        .collect();
    assert_eq!(shape, vec![(48_000, 64_000, 1), (56_000, 80_000, 2)]);
    let input = ContractInput::new(sound.clone(), 16_000, Duration::from_secs(5));
    assert_eq!(check(&sidecar, &input), Ok(()));
    sidecar.end_session(9);
    std::fs::remove_file(path).ok();
}

// covers: REQ-KANTHA-052
#[test]
fn an_external_program_enrolls_and_its_embeddings_identify_enrolled_voices() {
    let path = answers_file("external-voices", ANSWERS);
    let sidecar = sidecar(&path);
    let sound = vec![100_i16; 32_000];
    let voiceprint = sidecar
        .enroll(&EnrollRequest::new(&sound, 16_000, Duration::from_secs(5)))
        .unwrap();
    assert_eq!(voiceprint.backend.as_str(), "example-1");
    assert_eq!(voiceprint.values, vec![100, 200, 300]);
    let enrolled = [Enrollment {
        enrolled: Label::new("alice").unwrap(),
        voiceprint,
    }];
    let mut request = DiarizeRequest::new(&sound, 16_000, 3, Duration::from_secs(5));
    request.enrolled = &enrolled;
    let found = sidecar.diarize(&request).unwrap();
    let matches: Vec<(u64, u64, &str, u16)> = found
        .matches
        .iter()
        .map(|seen| {
            (
                seen.start,
                seen.end,
                seen.enrolled.as_str(),
                seen.score.get(),
            )
        })
        .collect();
    assert_eq!(matches, vec![(0, 16_000, "alice", 1000)]);
    // The voiceprint names alice; the program heard B over part of her turn: both speak there.
    let clusters = [ScopedTurns {
        scope: 3,
        turns: found.turns,
    }];
    let evidence = Evidence::new()
        .with_clusters(&clusters)
        .with_matches(&found.matches);
    let mut resolver = Resolver::new(MergeSettings::default().with_keep_overlap(true));
    let resolved = resolver.resolve(&evidence).unwrap().turns;
    let shape: Vec<(u64, u64, u32)> = resolved
        .iter()
        .map(|turn| (turn.start, turn.end, turn.speaker.0))
        .collect();
    assert_eq!(shape, vec![(0, 16_000, 1), (8_000, 32_000, 2)]);
    let alice = resolver.speaker(kantha_core::SpeakerId(1)).unwrap();
    assert_eq!(alice.enrolled, Some(Label::new("alice").unwrap()));
    // An empty clip is refused by the client before the sidecar or the program sees it.
    let empty: [i16; 0] = [];
    let refused = sidecar.diarize(&DiarizeRequest::new(
        &empty,
        16_000,
        3,
        Duration::from_secs(1),
    ));
    assert_eq!(refused.err(), Some(DiarizeFailure::EmptyClip));
    std::fs::remove_file(path).ok();
}

// covers: REQ-KANTHA-052
#[test]
fn an_external_program_that_says_what_is_not_an_answer_fails_the_job_not_the_sidecar() {
    // A confidence over a thousand cannot be read: the job fails with an error, the program is
    // dropped, and the sidecar stays up.
    let path = answers_file("external-wide", "turn 0 16000 A 900\nturn 0 16000 B 2000\n");
    let sidecar = sidecar(&path);
    let sound = vec![100_i16; 16_000];
    let request = DiarizeRequest::new(&sound, 16_000, 1, Duration::from_secs(5));
    assert_eq!(sidecar.diarize(&request).err(), Some(DiarizeFailure::Error));
    // The program was started again for the next job, and fails it the same way: no crash.
    assert_eq!(sidecar.diarize(&request).err(), Some(DiarizeFailure::Error));
    assert_eq!(sidecar.counts().crashes, 0);
    assert_eq!(sidecar.counts().broken, 0);
    std::fs::remove_file(path).ok();
}
