//! Supervision with a fake sidecar that crashes, hangs, answers garbage, is full or misses health
//! checks: each fault comes back as a typed failure in time, and a later call is served by a new
//! sidecar. No backend needed.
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

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use kantha_client::contract::{ContractInput, check};
use kantha_client::{
    DEADLINE_SLACK, DiarizeFailure, DiarizeRequest, Diarizer, EnrollRequest, NoDiarizer, Sidecar,
    SidecarCommand, Supervision,
};

const FAKE: &str = env!("CARGO_BIN_EXE_kantha-fake-sidecar");
static SECOND: [i16; 16_000] = [100; 16_000];

fn quick() -> Supervision {
    Supervision {
        start_budget: Duration::from_secs(5),
        backoff_first: Duration::from_millis(300),
        backoff_max: Duration::from_secs(2),
        stable_after: Duration::from_secs(60),
        queue_max: 2,
        health_every: Duration::from_secs(30),
        health_budget: Duration::from_millis(200),
        stop_grace: Duration::from_millis(100),
    }
}

fn fake(arguments: &[&str], supervision: Supervision) -> Sidecar {
    Sidecar::start(SidecarCommand::new(FAKE, arguments), supervision)
}

fn request(budget_ms: u64) -> DiarizeRequest<'static> {
    let mut request = DiarizeRequest::new(&SECOND, 16_000, 1, Duration::from_millis(budget_ms));
    request.start = 32_000;
    request
}

/// Diarizes once and says how long it took.
fn timed(sidecar: &Sidecar, budget_ms: u64) -> (Result<usize, DiarizeFailure>, Duration) {
    let started = Instant::now();
    let found = sidecar.diarize(&request(budget_ms));
    (found.map(|found| found.turns.len()), started.elapsed())
}

/// A temporary marker file of its own for each test.
fn marker(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("kantha-{name}-{}", std::process::id()));
    let _removed = std::fs::remove_file(&path);
    path
}

// covers: REQ-KANTHA-030
#[test]
fn an_echoing_sidecar_keeps_the_contract_and_turns_come_on_the_dictations_clock() {
    let sidecar = fake(&["echo"], quick());
    assert!(sidecar.wait_ready(Duration::from_secs(5)));
    let found = sidecar.diarize(&request(2_000)).unwrap();
    assert_eq!((found.turns[0].start, found.turns[0].end), (32_000, 48_000));
    assert_eq!(found.turns[0].label.as_str(), "s1");
    let input = ContractInput {
        sound: SECOND.to_vec(),
        sample_rate: 16_000,
        start: 32_000,
        budget: Duration::from_secs(3),
    };
    assert_eq!(check(&sidecar, &input), Ok(()));
    let voice = sidecar
        .enroll(&EnrollRequest::new(&SECOND, 16_000, Duration::from_secs(2)))
        .unwrap();
    assert_eq!(voice.backend.as_str(), "fake-1");
}

// covers: REQ-KANTHA-030
#[test]
fn an_empty_clip_is_refused_before_any_process() {
    let sidecar = fake(&["crash"], quick());
    let empty = DiarizeRequest::new(&[], 16_000, 1, Duration::from_secs(1));
    assert_eq!(sidecar.diarize(&empty), Err(DiarizeFailure::EmptyClip));
    assert_eq!(sidecar.counts().crashes, 0);
}

// covers: REQ-KANTHA-031
#[test]
fn a_crash_is_reported_and_a_new_sidecar_serves_after_the_backoff() {
    let path = marker("crash-once");
    let sidecar = fake(&["crash-once", path.to_str().unwrap()], quick());
    let (first, _) = timed(&sidecar, 2_000);
    assert_eq!(first, Err(DiarizeFailure::Crashed));
    thread::sleep(Duration::from_millis(500));
    let (second, _) = timed(&sidecar, 3_000);
    assert_eq!(second, Ok(1));
    let counts = sidecar.counts();
    assert_eq!((counts.starts, counts.crashes), (2, 1));
    let _removed = std::fs::remove_file(&path);
}

// covers: REQ-KANTHA-032
#[test]
fn a_hanging_sidecar_times_out_within_the_budget_and_is_replaced() {
    let sidecar = fake(&["hang"], quick());
    assert!(sidecar.wait_ready(Duration::from_secs(5)));
    let (found, took) = timed(&sidecar, 300);
    assert_eq!(found, Err(DiarizeFailure::TimedOut));
    assert!(
        took <= Duration::from_millis(300) + DEADLINE_SLACK,
        "{took:?}"
    );
    let counts = sidecar.counts();
    assert_eq!((counts.timeouts, counts.starts), (1, 2));
}

// covers: REQ-KANTHA-033
#[test]
fn garbage_wrong_ids_and_answers_outside_the_clip_are_broken() {
    for behaviour in ["garbage", "wrong-id", "wide-span"] {
        let sidecar = fake(&[behaviour], quick());
        let (found, _) = timed(&sidecar, 2_000);
        assert_eq!(found, Err(DiarizeFailure::Broken), "{behaviour}");
        assert_eq!(sidecar.counts().broken, 1, "{behaviour}");
    }
}

// covers: REQ-KANTHA-034
#[test]
fn while_the_sidecar_is_down_calls_are_unavailable_at_once() {
    let sidecar = fake(&["no-start"], quick());
    thread::sleep(Duration::from_millis(100));
    let (found, took) = timed(&sidecar, 5_000);
    assert_eq!(found, Err(DiarizeFailure::Unavailable));
    assert!(took < Duration::from_millis(100), "{took:?}");
    assert!(sidecar.counts().unavailable >= 1);
    let none = NoDiarizer;
    assert_eq!(
        none.diarize(&request(1_000)),
        Err(DiarizeFailure::Unavailable)
    );
}

// covers: REQ-KANTHA-035
#[test]
fn a_full_queue_answers_busy_at_once() {
    let sidecar = Arc::new(fake(&["slow"], quick()));
    assert!(sidecar.wait_ready(Duration::from_secs(5)));
    // Six calls at once: one is served, two wait in the queue, the rest are told at once.
    let calls: Vec<_> = (0..6)
        .map(|_| {
            let sidecar = Arc::clone(&sidecar);
            thread::spawn(move || timed(&sidecar, 5_000))
        })
        .collect();
    let outcomes: Vec<_> = calls.into_iter().map(|call| call.join().unwrap()).collect();
    let busy: Vec<_> = outcomes
        .iter()
        .filter(|(found, _)| *found == Err(DiarizeFailure::Busy))
        .collect();
    let served = outcomes.iter().filter(|(found, _)| *found == Ok(1)).count();
    assert!(busy.len() >= 2 && served >= 1, "{outcomes:?}");
    assert_eq!(busy.len() + served, 6, "{outcomes:?}");
    assert!(
        busy.iter()
            .all(|(_, took)| *took < Duration::from_millis(50)),
        "{outcomes:?}"
    );
    assert!(sidecar.counts().busy >= 2);
    let busy = fake(&["busy"], quick());
    assert_eq!(timed(&busy, 2_000).0, Err(DiarizeFailure::Busy));
}

// covers: REQ-KANTHA-037
#[test]
fn a_sidecar_that_misses_health_checks_is_replaced() {
    let supervision = Supervision {
        health_every: Duration::from_millis(100),
        health_budget: Duration::from_millis(100),
        backoff_first: Duration::from_millis(50),
        ..quick()
    };
    let sidecar = fake(&["no-health"], supervision);
    assert!(sidecar.wait_ready(Duration::from_secs(5)));
    thread::sleep(Duration::from_millis(800));
    let counts = sidecar.counts();
    assert!(counts.hangs >= 1, "{counts:?}");
    assert!(counts.starts >= 2, "{counts:?}");
}

// covers: REQ-KANTHA-039
#[test]
fn no_diarizer_keeps_the_contract_by_being_unavailable() {
    let input = ContractInput {
        sound: SECOND.to_vec(),
        sample_rate: 16_000,
        start: 0,
        budget: Duration::from_secs(1),
    };
    assert_eq!(check(&NoDiarizer, &input), Ok(()));
    let enroll = EnrollRequest::new(&SECOND, 16_000, Duration::from_secs(1));
    assert_eq!(NoDiarizer.enroll(&enroll), Err(DiarizeFailure::Unavailable));
}
