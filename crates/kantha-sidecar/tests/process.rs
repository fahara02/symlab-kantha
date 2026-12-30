//! The sidecar as a process: the protocol on its stdin and stdout, load shedding, a backend
//! plugged into the serve loop, and the whole path from sound through `kantha-client` and
//! `kantha-core` to turns of numbered speakers.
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

use std::io::{BufReader, Cursor};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

use kantha_client::contract::{ContractInput, check};
use kantha_client::{DiarizeRequest, Diarizer, Sidecar, SidecarCommand, Supervision};
use kantha_core::{
    DerSettings, Evidence, MergeSettings, Part, Resolver, ScopedTurns, Segment, der,
};
use kantha_proto::{
    ABLE_DIARIZE, ABLE_ENROLL, ABLE_IDENTIFY, DiarizeJob, FailureReason, Message, WireTurn,
    read_message, write_message,
};
use kantha_sidecar::{
    Backend, BackendFailure, BackendInfo, DiarizeInput, Found, Measured, ServeSettings, serve,
};
use support::{dialogue, interview};

const SIDECAR: &str = env!("CARGO_BIN_EXE_kantha-sidecar");

struct Running {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

fn spawn(arguments: &[&str]) -> Running {
    let mut child = Command::new(SIDECAR)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    Running {
        child,
        input,
        output,
    }
}

fn job(id: u64, pcm: &[i16], budget_ms: u32) -> Message {
    Message::Diarize(DiarizeJob {
        id,
        session: 1,
        budget_ms,
        sample_rate: 16_000,
        speakers_max: 0,
        enrolled: Vec::new(),
        pcm: pcm.to_vec(),
    })
}

// covers: REQ-KANTHA-040
#[test]
fn the_sidecar_says_ready_and_answers_health_checks_while_it_works() {
    let mut sidecar = spawn(&[]);
    let Message::Ready(ready) = read_message(&mut sidecar.output).unwrap() else {
        panic!("no ready");
    };
    assert_eq!((ready.backend.as_str(), ready.version), ("reference", 1));
    assert_eq!(ready.abilities, ABLE_DIARIZE | ABLE_ENROLL | ABLE_IDENTIFY);
    assert_eq!(ready.sample_rate, 16_000);
    let (pcm, _) = dialogue(&interview(), 11);
    write_message(&mut sidecar.input, &job(1, &pcm, 60_000)).unwrap();
    write_message(&mut sidecar.input, &Message::Health { id: 2 }).unwrap();
    let first = read_message(&mut sidecar.output).unwrap();
    assert!(matches!(first, Message::Healthy { id: 2, .. }), "{first:?}");
    let second = read_message(&mut sidecar.output).unwrap();
    assert!(
        matches!(second, Message::Diarized { id: 1, .. }),
        "{second:?}"
    );
    write_message(&mut sidecar.input, &Message::Stop).unwrap();
    assert!(sidecar.child.wait().unwrap().success());
}

// covers: REQ-KANTHA-041
#[test]
fn past_its_queue_the_sidecar_answers_busy_and_late_jobs_expire() {
    let mut sidecar = spawn(&["--queue", "1"]);
    let _ready = read_message(&mut sidecar.output).unwrap();
    let (pcm, _) = dialogue(&interview(), 11);
    for id in 1..=5 {
        write_message(&mut sidecar.input, &job(id, &pcm, 60_000)).unwrap();
    }
    let mut answered = Vec::new();
    let mut busy = 0;
    for _ in 1..=5 {
        match read_message(&mut sidecar.output).unwrap() {
            Message::Diarized { id, .. } => answered.push(id),
            Message::Failed {
                id,
                reason: FailureReason::Busy,
            } => {
                busy += 1;
                answered.push(id);
            }
            other => panic!("{other:?}"),
        }
    }
    answered.sort_unstable();
    assert_eq!(answered, vec![1, 2, 3, 4, 5]);
    assert!(busy >= 1, "no job was shed");
    write_message(&mut sidecar.input, &job(6, &pcm[..16_000], 0)).unwrap();
    let expired = read_message(&mut sidecar.output).unwrap();
    assert_eq!(
        expired,
        Message::Failed {
            id: 6,
            reason: FailureReason::Expired
        }
    );
    drop(sidecar.input);
    assert!(sidecar.child.wait().unwrap().success());
}

/// A backend that always finds one speaker over the whole clip.
struct Constant;

impl Backend for Constant {
    fn info(&self) -> BackendInfo {
        BackendInfo {
            name: "constant".to_owned(),
            version: 3,
            sample_rate: 0,
            identifies: false,
        }
    }

    fn diarize(&mut self, input: &DiarizeInput<'_>) -> Result<Found, BackendFailure> {
        Ok(Found {
            turns: vec![WireTurn {
                start: 0,
                end: input.pcm.len() as u64,
                label: 4,
                confidence: 1000,
            }],
            matches: Vec::new(),
        })
    }

    fn enroll(&mut self, _pcm: &[i16], _sample_rate: u32) -> Result<Measured, BackendFailure> {
        Err(BackendFailure::Refused)
    }

    fn end_session(&mut self, _session: u64) {}

    fn sessions(&self) -> u32 {
        0
    }
}

// covers: REQ-KANTHA-048
#[test]
fn another_backend_plugs_into_the_serve_loop_unchanged() {
    let mut requests = Vec::new();
    write_message(&mut requests, &job(1, &[1, 2, 3], 60_000)).unwrap();
    write_message(&mut requests, &Message::Stop).unwrap();
    let mut input = Cursor::new(requests);
    let mut output: Vec<u8> = Vec::new();
    serve(
        &mut Constant,
        &mut input,
        &mut output,
        ServeSettings::default(),
    )
    .unwrap();
    let mut answers = Cursor::new(output);
    let Message::Ready(ready) = read_message(&mut answers).unwrap() else {
        panic!("no ready");
    };
    assert_eq!(
        (ready.backend.as_str(), ready.abilities & ABLE_IDENTIFY),
        ("constant", 0)
    );
    let Message::Diarized { turns, .. } = read_message(&mut answers).unwrap() else {
        panic!("no answer");
    };
    assert_eq!((turns[0].end, turns[0].label), (3, 4));
}

// covers: REQ-KANTHA-049
#[test]
fn sound_through_the_client_and_the_core_becomes_turns_of_numbered_speakers() {
    let supervision = Supervision::default();
    let sidecar = Sidecar::start(SidecarCommand::new(SIDECAR, &[]), supervision);
    assert!(sidecar.wait_ready(Duration::from_secs(10)));
    let (pcm, reference) = dialogue(&interview(), 11);
    // Two parts, as a client would cut them, each diarized in the dictation's session.
    let cut = reference[4].start as usize;
    let parts = [
        Part {
            number: 0,
            start: 0,
            length: cut as u64,
            role: None,
        },
        Part {
            number: 1,
            start: cut as u64,
            length: (pcm.len() - cut) as u64,
            role: None,
        },
    ];
    let mut resolver = Resolver::new(MergeSettings::default());
    let mut turns = Vec::new();
    for part in &parts {
        let start = part.start as usize;
        let sound = &pcm[start..start + part.length as usize];
        let mut request = DiarizeRequest::new(sound, 16_000, 42, Duration::from_secs(20));
        request.start = part.start;
        let found = sidecar.diarize(&request).unwrap();
        let clusters = [ScopedTurns {
            scope: 42,
            turns: found.turns,
        }];
        let evidence = Evidence {
            parts: std::slice::from_ref(part),
            clusters: &clusters,
            ..Evidence::default()
        };
        turns.extend(resolver.resolve(&evidence).unwrap().turns);
    }
    let hypothesis: Vec<Segment> = turns.iter().map(Segment::from_turn).collect();
    let settings = DerSettings {
        collar_samples: 4_000,
        skip_overlap: false,
    };
    let scored = der(&reference, &hypothesis, settings).unwrap();
    eprintln!(
        "end to end: DER {:?} permille with a 250 ms collar",
        scored.permille()
    );
    assert!(scored.permille().unwrap() <= 30);
    assert_eq!(resolver.speakers().len(), 2);
    let input = ContractInput {
        sound: pcm[..cut].to_vec(),
        sample_rate: 16_000,
        start: 0,
        budget: Duration::from_secs(20),
    };
    assert_eq!(check(&sidecar, &input), Ok(()));
    sidecar.end_session(42);
}
