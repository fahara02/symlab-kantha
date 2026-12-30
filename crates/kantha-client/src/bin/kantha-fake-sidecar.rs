//! A sidecar without a backend, for tests of supervision: it speaks the protocol and misbehaves
//! on purpose. `kantha-fake-sidecar <behaviour> [marker file]`:
//!
//! | Behaviour | On a job |
//! |---|---|
//! | `echo` | one turn over the whole clip (label 1), a match of the first enrolled voice |
//! | `crash` | exits with code 3 |
//! | `crash-once` | crashes when the marker file is missing (and makes it), echoes after |
//! | `hang` | never answers |
//! | `garbage` | writes bytes that are not a message |
//! | `wrong-id` | answers another job |
//! | `wide-span` | a turn that ends one sample after the clip |
//! | `slow` | echoes after 400 ms |
//! | `busy` | answers that its queue is full |
//! | `no-health` | echoes, but never answers a health check |
//! | `no-start` | exits before saying ready |
//! | `slow-start` | waits 60 s before saying ready |

use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use kantha_proto::{
    ABLE_DIARIZE, ABLE_ENROLL, DiarizeJob, FailureReason, Message, Ready, WireMatch, WireTurn,
    read_message, write_message,
};

/// How long a hanging sidecar sleeps between looks at nothing.
const HANG_NAP: Duration = Duration::from_secs(3600);
/// How long `slow` waits before it answers.
const SLOW_ANSWER: Duration = Duration::from_millis(400);
/// How long `slow-start` waits before it is ready.
const SLOW_START: Duration = Duration::from_secs(60);

/// What to do after a message.
enum Step {
    Go,
    Exit(u8),
}

/// Runs the fake.
fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let behaviour = arguments.first().map_or("echo", String::as_str);
    let marker = arguments.get(1).map(PathBuf::from);
    match behaviour {
        "no-start" => return ExitCode::from(2),
        "slow-start" => thread::sleep(SLOW_START),
        _ => {}
    }
    let stdin = io::stdin();
    let mut input = BufReader::new(stdin.lock());
    let mut out = io::stdout().lock();
    let ready = Message::Ready(Ready {
        backend: "fake".to_owned(),
        version: 1,
        abilities: ABLE_DIARIZE | ABLE_ENROLL,
        sample_rate: 0,
        queue_max: 1,
    });
    if write_message(&mut out, &ready).is_err() {
        return ExitCode::FAILURE;
    }
    // Bounded by the stream: it ends when the hub closes stdin.
    loop {
        let Ok(message) = read_message(&mut input) else {
            return ExitCode::SUCCESS;
        };
        match answer(behaviour, marker.as_deref(), message, &mut out) {
            Step::Go => {}
            Step::Exit(code) => return ExitCode::from(code),
        }
    }
}

/// Answers one message as the behaviour says.
fn answer(behaviour: &str, marker: Option<&Path>, message: Message, out: &mut dyn Write) -> Step {
    let reply = match message {
        Message::Health { id } if behaviour != "no-health" => {
            Some(Message::Healthy { id, sessions: 0 })
        }
        Message::Stop => return Step::Exit(0),
        Message::Diarize(job) => return job_answer(behaviour, marker, &Job::Diarize(job), out),
        Message::Enroll(job) => return job_answer(behaviour, marker, &Job::Enroll(job.id), out),
        Message::Health { .. }
        | Message::Ready(_)
        | Message::Healthy { .. }
        | Message::Diarized { .. }
        | Message::Enrolled { .. }
        | Message::EndSession { .. }
        | Message::Failed { .. } => None,
    };
    send(out, reply.as_ref())
}

/// A job.
enum Job {
    Diarize(DiarizeJob),
    Enroll(u64),
}

/// Answers a job as the behaviour says.
fn job_answer(behaviour: &str, marker: Option<&Path>, job: &Job, out: &mut dyn Write) -> Step {
    match behaviour {
        "crash" => Step::Exit(3),
        "crash-once" if marker.is_some_and(|path| !path.exists()) => {
            let _made = marker.map(|path| std::fs::write(path, b"crashed"));
            Step::Exit(3)
        }
        "hang" => loop {
            thread::sleep(HANG_NAP);
        },
        "garbage" => {
            let _written = out
                .write_all(b"this is not a message of any kind")
                .and_then(|()| out.flush());
            Step::Go
        }
        "busy" => {
            let failed = Message::Failed {
                id: job_id(job),
                reason: FailureReason::Busy,
            };
            send(out, Some(&failed))
        }
        "slow" => {
            thread::sleep(SLOW_ANSWER);
            send(out, Some(&echo(job, 0, 0)))
        }
        "wrong-id" => send(out, Some(&echo(job, 1, 0))),
        "wide-span" => send(out, Some(&echo(job, 0, 1))),
        _ => send(out, Some(&echo(job, 0, 0))),
    }
}

/// The job's number.
const fn job_id(job: &Job) -> u64 {
    match job {
        Job::Diarize(diarize) => diarize.id,
        Job::Enroll(id) => *id,
    }
}

/// The echo answer, its id moved by `id_shift` and its turn made `wider` samples too long.
fn echo(job: &Job, id_shift: u64, wider: u64) -> Message {
    let id = job_id(job).wrapping_add(id_shift);
    match job {
        Job::Diarize(diarize) => {
            let samples = u64::try_from(diarize.pcm.len()).unwrap_or(u64::MAX);
            let end = samples.saturating_add(wider);
            let matches = if diarize.enrolled.is_empty() {
                Vec::new()
            } else {
                vec![WireMatch {
                    start: 0,
                    end,
                    enrolled: 0,
                    score: 950,
                }]
            };
            let turn = WireTurn {
                start: 0,
                end,
                label: 1,
                confidence: 900,
            };
            Message::Diarized {
                id,
                turns: vec![turn],
                matches,
            }
        }
        Job::Enroll(_) => Message::Enrolled {
            id,
            backend: "fake-1".to_owned(),
            values: vec![1; 8],
        },
    }
}

/// Writes a reply, if any; a broken stdout ends the fake.
fn send(out: &mut dyn Write, reply: Option<&Message>) -> Step {
    match reply.map(|message| write_message(out, message)) {
        Some(Err(_)) => Step::Exit(1),
        Some(Ok(())) | None => Step::Go,
    }
}
