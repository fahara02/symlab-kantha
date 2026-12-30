//! The thread that owns the sidecar process. It takes one job at a time from the bounded queue,
//! keeps the job's deadline, and replaces a sidecar that crashes, hangs, breaks the protocol or
//! stops answering health checks. A crash, a broken answer, a failed start or a missed health
//! check waits out the backoff before the next start, and calls meanwhile are answered
//! `Unavailable` at once; a job that outlasts its budget has its sidecar replaced at once, since
//! a slow clip is not a crash.

use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kantha_proto::{Message, WireError, encode};

use crate::answer::{Expect, Verdict, Work, judge};
use crate::backoff::{Backoff, Supervision};
use crate::diarize::DiarizeFailure;
use crate::process::{Process, Received, SidecarCommand};

/// How often a starting or stopped sidecar is looked at while no job comes.
const POLL: Duration = Duration::from_millis(20);
/// Messages read for one job before the sidecar counts as broken: answers to health checks
/// may come first, but never more than the few the hub asked.
const READS_PER_JOB_MAX: u32 = 8;

/// What the supervisor counted, for measurement. No sound and no voices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SidecarCounts {
    /// Sidecars started, the first included.
    pub starts: u32,
    /// Sidecars that ended by themselves (crash, exit) or broke their stream.
    pub crashes: u32,
    /// Sidecars killed because a start, a job or a health check outlasted its time.
    pub hangs: u32,
    /// Of those, sidecars killed because a job outlasted its budget.
    pub timeouts: u32,
    /// Sidecars killed because they answered what is not an answer.
    pub broken: u32,
    /// Calls answered `Busy` because the queue was full.
    pub busy: u32,
    /// Calls answered `Unavailable` at once because the sidecar was down.
    pub unavailable: u32,
    /// Time from start to ready of the last sidecar that became ready.
    pub last_start: Option<Duration>,
}

/// One call, waiting in the queue.
pub(crate) struct Job {
    /// What to do.
    pub work: Work,
    /// When the caller stops waiting.
    pub deadline: Instant,
    /// Where the answer goes; none for work that is not answered.
    pub reply: Option<SyncSender<Result<Message, DiarizeFailure>>>,
}

/// What callers and the supervisor share.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    state: Mutex<SharedState>,
}

/// The shared state itself.
#[derive(Debug, Default)]
pub(crate) struct SharedState {
    /// No start is allowed before this moment: calls until then are `Unavailable`.
    pub down_until: Option<Instant>,
    /// A sidecar is ready.
    pub ready: bool,
    /// The counts.
    pub counts: SidecarCounts,
}

impl Shared {
    /// Runs `change` on the shared state. A lock poisoned by a panic elsewhere is taken as it
    /// is: the state holds only counts and moments, never half-done work.
    pub(crate) fn with<R>(&self, change: impl FnOnce(&mut SharedState) -> R) -> R {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state)
    }
}

/// What went wrong with a sidecar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// It ended by itself or broke its stream.
    Crash,
    /// It answered what is not an answer.
    Broken,
    /// It did not start, or answer a health check, in time.
    Hang,
}

/// The state of the sidecar.
enum State {
    /// No sidecar.
    Down,
    /// Started, its backend loading.
    Starting(Process),
    /// Ready for a job.
    Ready(Process),
}

/// The supervisor. See the module comment.
pub(crate) struct Supervisor {
    command: SidecarCommand,
    supervision: Supervision,
    shared: Arc<Shared>,
    backoff: Backoff,
    state: State,
    next_id: u64,
    last_contact: Instant,
}

impl Supervisor {
    /// A supervisor with no sidecar yet.
    pub(crate) fn new(
        command: SidecarCommand,
        supervision: Supervision,
        shared: Arc<Shared>,
    ) -> Supervisor {
        Supervisor {
            command,
            backoff: Backoff::new(&supervision),
            supervision,
            shared,
            state: State::Down,
            next_id: 0,
            last_contact: Instant::now(),
        }
    }

    /// Serves jobs until every sender of the queue is gone, then stops the sidecar.
    pub(crate) fn run(mut self, jobs: &Receiver<Job>) {
        let _started = self.start();
        // Bounded by the queue: it ends when the last handle to it is dropped.
        loop {
            match jobs.recv_timeout(self.idle_wait()) {
                Ok(job) => self.serve(job),
                Err(RecvTimeoutError::Timeout) => self.idle(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.stop();
    }

    /// How long to wait for a job before looking after the sidecar.
    fn idle_wait(&self) -> Duration {
        match &self.state {
            State::Ready(_) => self
                .supervision
                .health_every
                .saturating_sub(self.last_contact.elapsed())
                .max(Duration::from_millis(1)),
            State::Down | State::Starting(_) => POLL,
        }
    }

    /// Looks after the sidecar while no job comes: starts it when allowed, sees whether a
    /// starting one is ready, asks a ready one whether it is there when that is due.
    fn idle(&mut self) {
        match &self.state {
            State::Down => {
                let _started = self.start();
            }
            State::Starting(_) => {
                let _ready = self.wait_start(Instant::now());
            }
            State::Ready(_) => {
                if self.last_contact.elapsed() >= self.supervision.health_every {
                    self.health_check();
                }
            }
        }
    }

    /// Serves one job and answers it.
    fn serve(&mut self, job: Job) {
        let Job {
            work,
            deadline,
            reply,
        } = job;
        let Some(expect) = work.expect() else {
            self.send_unanswered(work);
            return;
        };
        let outcome = if Instant::now() >= deadline {
            Err(DiarizeFailure::TimedOut)
        } else {
            self.exchange(work, expect, deadline)
        };
        if let Some(reply) = reply {
            // A caller that stopped waiting dropped its end; the answer is not needed then.
            let _answered = reply.try_send(outcome);
        }
    }

    /// Sends a job to a ready sidecar and waits for its answer until `deadline`.
    fn exchange(
        &mut self,
        work: Work,
        expect: Expect,
        deadline: Instant,
    ) -> Result<Message, DiarizeFailure> {
        self.next_id = self.next_id.wrapping_add(1);
        let id = self.next_id;
        let bytes = encode(&work.into_message(id)).map_err(|_| DiarizeFailure::Refused)?;
        if !self.ready_by(deadline)?.send(bytes) {
            return Err(self.fail(Fault::Crash));
        }
        for _ in 0..READS_PER_JOB_MAX {
            if let Some(outcome) = self.read_answer(id, expect, deadline) {
                return outcome;
            }
        }
        Err(self.fail(Fault::Broken))
    }

    /// Reads one message for job `id`: the outcome, or none to read on.
    fn read_answer(
        &mut self,
        id: u64,
        expect: Expect,
        deadline: Instant,
    ) -> Option<Result<Message, DiarizeFailure>> {
        let received = match &self.state {
            State::Ready(process) => process.receive(deadline),
            State::Down | State::Starting(_) => return Some(Err(DiarizeFailure::Unavailable)),
        };
        let message = match received {
            Received::Message(message) => message,
            Received::Gone(WireError::Protocol(_)) => return Some(Err(self.fail(Fault::Broken))),
            Received::Gone(_) => return Some(Err(self.fail(Fault::Crash))),
            Received::Late => return Some(Err(self.timed_out())),
        };
        match judge(&message, id, expect) {
            Verdict::Answer => {
                self.last_contact = Instant::now();
                Some(Ok(message))
            }
            Verdict::Failed(failure) => {
                self.last_contact = Instant::now();
                Some(Err(failure))
            }
            Verdict::Ignore => None,
            Verdict::Broken => Some(Err(self.fail(Fault::Broken))),
        }
    }

    /// The ready sidecar, starting it or waiting for its start until `deadline` at most.
    fn ready_by(&mut self, deadline: Instant) -> Result<&Process, DiarizeFailure> {
        if matches!(self.state, State::Down) && !self.start() {
            return Err(DiarizeFailure::Unavailable);
        }
        if matches!(self.state, State::Starting(_)) {
            self.wait_start(deadline)?;
        }
        match &self.state {
            State::Ready(process) => Ok(process),
            State::Down | State::Starting(_) => Err(DiarizeFailure::Unavailable),
        }
    }

    /// Starts a sidecar if the backoff allows; true when one runs.
    fn start(&mut self) -> bool {
        let now = Instant::now();
        if !self.backoff.may_start(now) {
            return false;
        }
        match Process::spawn(&self.command) {
            Ok(process) => {
                self.state = State::Starting(process);
                self.shared.with(|shared| {
                    shared.counts.starts = shared.counts.starts.saturating_add(1);
                    shared.down_until = None;
                });
                true
            }
            Err(_) => {
                let next = self.backoff.failed(now);
                self.shared.with(|shared| shared.down_until = Some(next));
                false
            }
        }
    }

    /// Waits for a starting sidecar's ready until `until`, or the end of its start budget if
    /// that comes first.
    fn wait_start(&mut self, until: Instant) -> Result<(), DiarizeFailure> {
        let State::Starting(process) = &self.state else {
            return Ok(());
        };
        let started = process.started();
        let start_over = started
            .checked_add(self.supervision.start_budget)
            .unwrap_or(until);
        match process.receive(until.min(start_over)) {
            Received::Message(Message::Ready(_)) => {
                self.became_ready(started);
                Ok(())
            }
            Received::Message(_) | Received::Gone(WireError::Protocol(_)) => {
                Err(self.fail_start(Fault::Broken))
            }
            Received::Gone(_) => Err(self.fail_start(Fault::Crash)),
            Received::Late if Instant::now() >= start_over => Err(self.fail_start(Fault::Hang)),
            Received::Late => Err(DiarizeFailure::TimedOut),
        }
    }

    /// The starting sidecar said it is ready.
    fn became_ready(&mut self, started: Instant) {
        if let State::Starting(process) = std::mem::replace(&mut self.state, State::Down) {
            self.state = State::Ready(process);
        }
        let now = Instant::now();
        self.backoff.up(now);
        self.last_contact = now;
        self.shared.with(|shared| {
            shared.ready = true;
            shared.counts.last_start = Some(now.saturating_duration_since(started));
        });
    }

    /// A start that failed: the sidecar is ended and the backoff runs.
    fn fail_start(&mut self, fault: Fault) -> DiarizeFailure {
        let _failure = self.fail(fault);
        DiarizeFailure::Unavailable
    }

    /// Notes a fault, ends the sidecar and lets the backoff decide when the next one starts.
    fn fail(&mut self, fault: Fault) -> DiarizeFailure {
        self.state = State::Down;
        let next = self.backoff.failed(Instant::now());
        self.shared.with(|shared| {
            let counts = &mut shared.counts;
            match fault {
                Fault::Crash => counts.crashes = counts.crashes.saturating_add(1),
                Fault::Broken => counts.broken = counts.broken.saturating_add(1),
                Fault::Hang => counts.hangs = counts.hangs.saturating_add(1),
            }
            shared.ready = false;
            shared.down_until = Some(next);
        });
        match fault {
            Fault::Crash => DiarizeFailure::Crashed,
            Fault::Broken => DiarizeFailure::Broken,
            Fault::Hang => DiarizeFailure::Unavailable,
        }
    }

    /// A job outlasted its budget: the sidecar is replaced at once, outside the backoff.
    fn timed_out(&mut self) -> DiarizeFailure {
        self.state = State::Down;
        self.shared.with(|shared| {
            shared.ready = false;
            shared.counts.hangs = shared.counts.hangs.saturating_add(1);
            shared.counts.timeouts = shared.counts.timeouts.saturating_add(1);
        });
        if let Ok(process) = Process::spawn(&self.command) {
            self.state = State::Starting(process);
            self.shared.with(|shared| {
                shared.counts.starts = shared.counts.starts.saturating_add(1);
            });
        }
        DiarizeFailure::TimedOut
    }

    /// Asks the ready sidecar whether it is there; one that does not answer in time is replaced.
    fn health_check(&mut self) {
        self.next_id = self.next_id.wrapping_add(1);
        let id = self.next_id;
        let until = Instant::now()
            .checked_add(self.supervision.health_budget)
            .unwrap_or_else(Instant::now);
        let State::Ready(process) = &self.state else {
            return;
        };
        let sent = encode(&Message::Health { id }).is_ok_and(|bytes| process.send(bytes));
        let answered = sent
            && (0..READS_PER_JOB_MAX).any(|_| match process.receive(until) {
                Received::Message(Message::Healthy { id: answered, .. }) => answered == id,
                Received::Message(_) | Received::Gone(_) | Received::Late => false,
            });
        if answered {
            self.last_contact = Instant::now();
        } else {
            let _failure = self.fail(Fault::Hang);
        }
    }

    /// Sends work that is not answered (a session to forget) to a ready sidecar; dropped when
    /// none is ready, since a restarted sidecar holds no session anyway.
    fn send_unanswered(&self, work: Work) {
        if let State::Ready(process) = &self.state {
            let _sent = encode(&work.into_message(0)).is_ok_and(|bytes| process.send(bytes));
        }
    }

    /// Ends the sidecar politely, then for sure.
    fn stop(&mut self) {
        match std::mem::replace(&mut self.state, State::Down) {
            State::Down => {}
            State::Starting(process) | State::Ready(process) => {
                process.stop(self.supervision.stop_grace);
            }
        }
    }
}
