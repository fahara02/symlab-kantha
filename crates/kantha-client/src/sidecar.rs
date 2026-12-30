//! The hub's handle to a supervised sidecar: a [`Diarizer`] that many threads may call at once.
//! A call never waits past its budget and a little slack: a sidecar that is down answers
//! `Unavailable` at once, a full queue answers `Busy` at once, and a call the sidecar does not
//! answer in time is `TimedOut`. The parts of a dictation never wait on Kantha.

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kantha_core::{Diarization, Voiceprint};
use kantha_proto::{DiarizeJob, EnrollJob, Message, WireEnrollment};

use crate::answer::{Work, diarization, voiceprint};
use crate::backoff::Supervision;
use crate::diarize::{DiarizeFailure, DiarizeRequest, Diarizer, EnrollRequest, refuse_empty};
use crate::process::SidecarCommand;
use crate::supervisor::{Job, Shared, SidecarCounts, Supervisor};

/// Time a call may take beyond its budget: handing the answer back between threads.
pub const DEADLINE_SLACK: Duration = Duration::from_millis(100);
/// How often [`Sidecar::wait_ready`] looks.
const READY_POLL: Duration = Duration::from_millis(5);

/// A supervised sidecar. See the module comment. Dropping it stops the sidecar, after the job in
/// hand (bounded by that job's budget).
///
/// ```no_run
/// use std::time::Duration;
/// use kantha_client::{DiarizeRequest, Diarizer, Sidecar, SidecarCommand, Supervision};
///
/// let command = SidecarCommand::new("kantha-sidecar", &[]);
/// let sidecar = Sidecar::start(command, Supervision::default());
/// let sound = vec![0_i16; 16_000];
/// let mut request = DiarizeRequest::new(&sound, 16_000, 7, Duration::from_secs(2));
/// request.start = 48_000; // where the clip stands on the dictation's clock
/// match sidecar.diarize(&request) {
///     Ok(found) => println!("{} turns", found.turns.len()),
///     Err(failure) => println!("no turns from Kantha: {failure}"), // never waits past the budget
/// }
/// sidecar.end_session(7);
/// ```
pub struct Sidecar {
    jobs: Option<SyncSender<Job>>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Sidecar {
    /// Starts the supervisor and the sidecar now, so its backend loads before the first call.
    /// When no thread can be started, every call answers `Unavailable`.
    #[must_use]
    pub fn start(command: SidecarCommand, supervision: Supervision) -> Sidecar {
        let shared = Arc::new(Shared::default());
        let (jobs, queue) = mpsc::sync_channel(supervision.queue_max);
        let supervisor = Supervisor::new(command, supervision, Arc::clone(&shared));
        let thread = thread::Builder::new()
            .name("kantha-supervisor".to_owned())
            .spawn(move || supervisor.run(&queue))
            .ok();
        Sidecar {
            jobs: thread.as_ref().map(|_| jobs),
            shared,
            thread,
        }
    }

    /// Waits until a sidecar is ready, at most `timeout`; true when one is.
    #[must_use]
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        let until = Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(Instant::now);
        // Bounded by `timeout`.
        loop {
            if self.shared.with(|shared| shared.ready) {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(READY_POLL);
        }
    }

    /// What the supervisor counted.
    #[must_use]
    pub fn counts(&self) -> SidecarCounts {
        self.shared.with(|shared| shared.counts)
    }

    /// Hands work to the supervisor and waits for the answer, within `budget` and the slack.
    fn call(&self, work: Work, budget: Duration) -> Result<Message, DiarizeFailure> {
        let now = Instant::now();
        let down = self
            .shared
            .with(|shared| shared.down_until.is_some_and(|until| now < until));
        let Some(jobs) = self.jobs.as_ref().filter(|_| !down) else {
            self.count(|counts| counts.unavailable = counts.unavailable.saturating_add(1));
            return Err(DiarizeFailure::Unavailable);
        };
        let (reply, answer) = mpsc::sync_channel(1);
        let deadline = now.checked_add(budget).unwrap_or(now);
        let job = Job {
            work,
            deadline,
            reply: Some(reply),
        };
        match jobs.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.count(|counts| counts.busy = counts.busy.saturating_add(1));
                return Err(DiarizeFailure::Busy);
            }
            Err(TrySendError::Disconnected(_)) => return Err(DiarizeFailure::Unavailable),
        }
        match answer.recv_timeout(budget.saturating_add(DEADLINE_SLACK)) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => Err(DiarizeFailure::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(DiarizeFailure::Unavailable),
        }
    }

    /// Changes the counts.
    fn count(&self, change: impl FnOnce(&mut SidecarCounts)) {
        self.shared.with(|shared| change(&mut shared.counts));
    }
}

impl Diarizer for Sidecar {
    fn diarize(&self, request: &DiarizeRequest<'_>) -> Result<Diarization, DiarizeFailure> {
        refuse_empty(request.sound)?;
        let enrolled = request
            .enrolled
            .iter()
            .map(|enrollment| WireEnrollment {
                enrolled: enrollment.enrolled.as_str().to_owned(),
                backend: enrollment.voiceprint.backend.as_str().to_owned(),
                values: enrollment.voiceprint.values.clone(),
            })
            .collect();
        let job = DiarizeJob {
            id: 0,
            session: request.session,
            budget_ms: budget_ms(request.budget),
            sample_rate: request.sample_rate,
            speakers_max: request.speakers_max.unwrap_or(0),
            enrolled,
            pcm: request.sound.to_vec(),
        };
        let answer = self.call(Work::Diarize(job), request.budget)?;
        diarization(answer, request.start, request.enrolled)
    }

    fn enroll(&self, request: &EnrollRequest<'_>) -> Result<Voiceprint, DiarizeFailure> {
        refuse_empty(request.sound)?;
        let job = EnrollJob {
            id: 0,
            budget_ms: budget_ms(request.budget),
            sample_rate: request.sample_rate,
            pcm: request.sound.to_vec(),
        };
        voiceprint(self.call(Work::Enroll(job), request.budget)?)
    }

    fn end_session(&self, session: u64) {
        let Some(jobs) = &self.jobs else {
            return;
        };
        let job = Job {
            work: Work::EndSession(session),
            deadline: Instant::now(),
            reply: None,
        };
        // A full queue drops it: the sidecar forgets old sessions by itself.
        let _queued = jobs.try_send(job);
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _joined = thread.join();
        }
    }
}

/// A budget in whole milliseconds for the wire, at most `u32::MAX`.
fn budget_ms(budget: Duration) -> u32 {
    u32::try_from(budget.as_millis()).unwrap_or(u32::MAX)
}
