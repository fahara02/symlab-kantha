//! The sidecar's side of the protocol. It says ready, then a reader thread takes messages from
//! the hub: it answers health checks itself at once (even while a job runs), queues jobs up to
//! `queue_max` and answers `Busy` past that, so the hub never waits on a full sidecar. The main
//! thread runs the queued jobs one at a time on the backend; a job whose budget ran out while it
//! waited is answered `Expired` without running.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kantha_proto::{
    ABLE_DIARIZE, ABLE_ENROLL, ABLE_IDENTIFY, DiarizeJob, EnrollJob, FailureReason, Message, Ready,
    read_message, write_message,
};

use crate::backend::{Backend, BackendFailure, DiarizeInput};

/// How the sidecar serves. `non_exhaustive`: start from [`ServeSettings::default`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ServeSettings {
    /// Jobs held waiting; past it a job is answered `Busy` at once.
    pub queue_max: usize,
}

impl Default for ServeSettings {
    /// Four waiting jobs.
    fn default() -> ServeSettings {
        ServeSettings { queue_max: 4 }
    }
}

/// A job read, with the moment it was read.
struct Queued {
    message: Message,
    arrived: Instant,
}

/// The hub's stdout side, shared by the reader (health, busy) and the main thread (answers).
struct Out<'a> {
    stream: Mutex<&'a mut (dyn Write + Send)>,
}

impl Out<'_> {
    /// Writes one message; false when the stream is broken.
    fn send(&self, message: &Message) -> bool {
        let mut stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        write_message(&mut **stream, message).is_ok()
    }
}

/// Serves the hub on `input` and `output` until the hub says stop or closes the stream.
///
/// ```
/// use std::io::Cursor;
/// use kantha_proto::{Message, read_message, write_message};
/// use kantha_sidecar::{ReferenceBackend, ServeSettings, serve};
///
/// let mut hub = Vec::new();
/// write_message(&mut hub, &Message::Health { id: 1 }).unwrap();
/// write_message(&mut hub, &Message::Stop).unwrap();
/// let mut answers = Vec::new();
/// let mut backend = ReferenceBackend::default();
/// serve(&mut backend, &mut Cursor::new(hub), &mut answers, ServeSettings::default()).unwrap();
/// let mut answers = Cursor::new(answers);
/// assert!(matches!(read_message(&mut answers), Ok(Message::Ready(_))));
/// assert!(matches!(read_message(&mut answers), Ok(Message::Healthy { id: 1, .. })));
/// ```
///
/// # Errors
///
/// The output stream broke.
pub fn serve(
    backend: &mut dyn Backend,
    input: &mut (dyn Read + Send),
    output: &mut (dyn Write + Send),
    settings: ServeSettings,
) -> io::Result<()> {
    let out = Out {
        stream: Mutex::new(output),
    };
    if !out.send(&ready(backend, settings)) {
        return Err(io::Error::from(io::ErrorKind::BrokenPipe));
    }
    let sessions = AtomicU32::new(backend.sessions());
    let (queue, jobs) = mpsc::sync_channel::<Queued>(settings.queue_max);
    let (out, sessions) = (&out, &sessions);
    thread::scope(|scope| {
        // The reader owns the only sender: when it ends, the main loop ends after the jobs held.
        let _reader = scope.spawn(move || read(input, out, &queue, sessions));
        run(backend, &jobs, out, sessions)
    })
}

/// What the sidecar says when it is ready.
fn ready(backend: &dyn Backend, settings: ServeSettings) -> Message {
    let info = backend.info();
    let identifies = if info.identifies { ABLE_IDENTIFY } else { 0 };
    let enrolls = if info.enrolls { ABLE_ENROLL } else { 0 };
    Message::Ready(Ready {
        backend: info.name,
        version: info.version,
        abilities: ABLE_DIARIZE | enrolls | identifies,
        sample_rate: info.sample_rate,
        queue_max: u32::try_from(settings.queue_max).unwrap_or(u32::MAX),
    })
}

/// The reader thread: answers health checks, queues jobs or answers `Busy`, and ends at `Stop`
/// or the end of the stream.
fn read(
    input: &mut (dyn Read + Send),
    out: &Out<'_>,
    queue: &SyncSender<Queued>,
    sessions: &AtomicU32,
) {
    // Bounded by the stream: it ends when the hub closes it or says stop.
    loop {
        let Ok(message) = read_message(input) else {
            return;
        };
        let reply = match message {
            Message::Health { id } => Some(Message::Healthy {
                id,
                sessions: sessions.load(Ordering::Relaxed),
            }),
            Message::Stop => return,
            Message::Diarize(_) | Message::Enroll(_) | Message::EndSession { .. } => {
                enqueue(queue, message)
            }
            Message::Ready(_)
            | Message::Healthy { .. }
            | Message::Diarized { .. }
            | Message::Enrolled { .. }
            | Message::Failed { .. } => None,
        };
        if reply.is_some_and(|reply| !out.send(&reply)) {
            return;
        }
    }
}

/// Queues a job; the answer `Busy` when the queue is full (none for a session to forget, which
/// is dropped: the backend forgets old sessions by itself).
fn enqueue(queue: &SyncSender<Queued>, message: Message) -> Option<Message> {
    let id = job_id(&message);
    let queued = Queued {
        message,
        arrived: Instant::now(),
    };
    match queue.try_send(queued) {
        Ok(()) | Err(TrySendError::Disconnected(_)) => None,
        Err(TrySendError::Full(_)) => id.map(|id| Message::Failed {
            id,
            reason: FailureReason::Busy,
        }),
    }
}

/// The number of a job; none for a message that is not one.
const fn job_id(message: &Message) -> Option<u64> {
    match message {
        Message::Diarize(job) => Some(job.id),
        Message::Enroll(job) => Some(job.id),
        Message::Ready(_)
        | Message::Health { .. }
        | Message::Healthy { .. }
        | Message::Diarized { .. }
        | Message::Enrolled { .. }
        | Message::EndSession { .. }
        | Message::Failed { .. }
        | Message::Stop => None,
    }
}

/// The main thread: runs queued jobs one at a time until the reader is gone.
fn run(
    backend: &mut dyn Backend,
    jobs: &Receiver<Queued>,
    out: &Out<'_>,
    sessions: &AtomicU32,
) -> io::Result<()> {
    for queued in jobs {
        let answer = match queued.message {
            Message::Diarize(job) => Some(diarize(backend, &job, queued.arrived)),
            Message::Enroll(job) => Some(enroll(backend, &job, queued.arrived)),
            Message::EndSession { session } => {
                backend.end_session(session);
                None
            }
            Message::Ready(_)
            | Message::Health { .. }
            | Message::Healthy { .. }
            | Message::Diarized { .. }
            | Message::Enrolled { .. }
            | Message::Failed { .. }
            | Message::Stop => None,
        };
        sessions.store(backend.sessions(), Ordering::Relaxed);
        if answer.is_some_and(|answer| !out.send(&answer)) {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
    }
    Ok(())
}

/// Runs one diarize job, unless its budget ran out while it waited.
fn diarize(backend: &mut dyn Backend, job: &DiarizeJob, arrived: Instant) -> Message {
    if expired(arrived, job.budget_ms) {
        return failed(job.id, FailureReason::Expired);
    }
    let input = DiarizeInput {
        session: job.session,
        sample_rate: job.sample_rate,
        speakers_max: (job.speakers_max > 0).then_some(job.speakers_max),
        enrolled: &job.enrolled,
        pcm: &job.pcm,
    };
    match backend.diarize(&input) {
        Ok(found) => Message::Diarized {
            id: job.id,
            turns: found.turns,
            matches: found.matches,
        },
        Err(failure) => failed(job.id, reason(failure)),
    }
}

/// Runs one enroll job, unless its budget ran out while it waited.
fn enroll(backend: &mut dyn Backend, job: &EnrollJob, arrived: Instant) -> Message {
    if expired(arrived, job.budget_ms) {
        return failed(job.id, FailureReason::Expired);
    }
    match backend.enroll(&job.pcm, job.sample_rate) {
        Ok(measured) => Message::Enrolled {
            id: job.id,
            backend: measured.backend,
            values: measured.values,
        },
        Err(failure) => failed(job.id, reason(failure)),
    }
}

/// True when a job read at `arrived` with `budget_ms` can no longer be answered in time.
fn expired(arrived: Instant, budget_ms: u32) -> bool {
    arrived.elapsed() >= Duration::from_millis(u64::from(budget_ms))
}

/// A failure answer.
const fn failed(id: u64, reason: FailureReason) -> Message {
    Message::Failed { id, reason }
}

/// The protocol's reason for a backend's failure.
const fn reason(failure: BackendFailure) -> FailureReason {
    match failure {
        BackendFailure::Refused => FailureReason::Refused,
        BackendFailure::TooLittleSpeech => FailureReason::TooLittleSpeech,
        BackendFailure::Error => FailureReason::Error,
    }
}
