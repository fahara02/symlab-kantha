//! The messages between a hub and its sidecar. `Debug` of every message shows lengths, never
//! samples or voiceprint values: sound and voices stay out of logs.

use std::fmt;

/// The sidecar can diarize: [`Message::Diarize`].
pub const ABLE_DIARIZE: u8 = 1;
/// The sidecar can enroll a voice: [`Message::Enroll`].
pub const ABLE_ENROLL: u8 = 2;
/// The sidecar matches enrolled voices while it diarizes.
pub const ABLE_IDENTIFY: u8 = 4;

/// The sidecar's backend and what it can do, said once when it is ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    /// The backend's name, such as `reference`.
    pub backend: String,
    /// The backend's version: voiceprints of another version never match.
    pub version: u32,
    /// What it can do: [`ABLE_DIARIZE`], [`ABLE_ENROLL`], [`ABLE_IDENTIFY`] together.
    pub abilities: u8,
    /// The only sample rate it takes, in hertz; 0 for any.
    pub sample_rate: u32,
    /// Jobs it holds waiting before it answers [`FailureReason::Busy`].
    pub queue_max: u32,
}

/// An enrolled voice handed to the sidecar for one job.
#[derive(Clone, PartialEq, Eq)]
pub struct WireEnrollment {
    /// The host's id of the speaker.
    pub enrolled: String,
    /// The backend that made the voiceprint, with its version (`reference-1`).
    pub backend: String,
    /// The voiceprint's numbers.
    pub values: Vec<i16>,
}

/// A job: who speaks when in this sound.
#[derive(Clone, PartialEq, Eq)]
pub struct DiarizeJob {
    /// The job's number, answered back.
    pub id: u64,
    /// The session (one dictation): labels stay the same speaker across its jobs.
    pub session: u64,
    /// Milliseconds the job has from when the sidecar reads it; after that it is not started.
    pub budget_ms: u32,
    /// The sound's sample rate in hertz.
    pub sample_rate: u32,
    /// The most speakers to find; 0 when not known.
    pub speakers_max: u32,
    /// Enrolled voices to look for.
    pub enrolled: Vec<WireEnrollment>,
    /// Mono 16-bit samples.
    pub pcm: Vec<i16>,
}

/// A job: measure this voice for enrollment.
#[derive(Clone, PartialEq, Eq)]
pub struct EnrollJob {
    /// The job's number, answered back.
    pub id: u64,
    /// Milliseconds the job has from when the sidecar reads it.
    pub budget_ms: u32,
    /// The sound's sample rate in hertz.
    pub sample_rate: u32,
    /// Mono 16-bit samples of one speaker.
    pub pcm: Vec<i16>,
}

/// A turn found, in samples from the start of the job's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireTurn {
    /// The first sample.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The speaker's label within the session.
    pub label: u32,
    /// How sure, in thousandths.
    pub confidence: u16,
}

/// An enrolled voice heard, in samples from the start of the job's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireMatch {
    /// The first sample.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
    /// The enrolled voice: its index in the job's list.
    pub enrolled: u32,
    /// How alike, in thousandths.
    pub score: u16,
}

/// Why a job was not done, as the sidecar says it. Not `non_exhaustive`: a new reason is a new
/// protocol version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureReason {
    /// The job asks what the backend does not take: a sample rate, a size, a kind of job.
    Refused,
    /// The backend failed on it.
    Error,
    /// The sidecar's queue is full: send it again later.
    Busy,
    /// Its budget ran out before it was started.
    Expired,
    /// Too little speech to measure a voice.
    TooLittleSpeech,
}

/// One message. Not `non_exhaustive`: a new kind of message is a new protocol version, and both
/// sides match every kind.
#[derive(Clone, PartialEq, Eq)]
pub enum Message {
    /// Sidecar to hub, once at start: the backend is loaded.
    Ready(Ready),
    /// Hub to sidecar: are you there?
    Health {
        /// The question's number.
        id: u64,
    },
    /// Sidecar to hub: yes, with the sessions it holds.
    Healthy {
        /// The question's number.
        id: u64,
        /// Sessions held.
        sessions: u32,
    },
    /// Hub to sidecar.
    Diarize(DiarizeJob),
    /// Sidecar to hub: what a diarize job found.
    Diarized {
        /// The job.
        id: u64,
        /// The turns, by start.
        turns: Vec<WireTurn>,
        /// The enrolled voices heard.
        matches: Vec<WireMatch>,
    },
    /// Hub to sidecar.
    Enroll(EnrollJob),
    /// Sidecar to hub: the voiceprint of an enroll job.
    Enrolled {
        /// The job.
        id: u64,
        /// The backend that made it, with its version.
        backend: String,
        /// Its numbers.
        values: Vec<i16>,
    },
    /// Hub to sidecar: forget a session. Not answered.
    EndSession {
        /// The session.
        session: u64,
    },
    /// Sidecar to hub: a job not done.
    Failed {
        /// The job.
        id: u64,
        /// Why.
        reason: FailureReason,
    },
    /// Hub to sidecar: finish and leave.
    Stop,
}

impl fmt::Debug for WireEnrollment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WireEnrollment")
            .field("enrolled_bytes", &self.enrolled.len())
            .field("backend", &self.backend)
            .field("values", &self.values.len())
            .finish()
    }
}

impl fmt::Debug for DiarizeJob {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiarizeJob")
            .field("id", &self.id)
            .field("session", &self.session)
            .field("budget_ms", &self.budget_ms)
            .field("sample_rate", &self.sample_rate)
            .field("speakers_max", &self.speakers_max)
            .field("enrolled", &self.enrolled.len())
            .field("samples", &self.pcm.len())
            .finish()
    }
}

impl fmt::Debug for EnrollJob {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EnrollJob")
            .field("id", &self.id)
            .field("budget_ms", &self.budget_ms)
            .field("sample_rate", &self.sample_rate)
            .field("samples", &self.pcm.len())
            .finish()
    }
}

impl fmt::Debug for Message {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::Ready(ready) => ready.fmt(formatter),
            Message::Health { id } => write!(formatter, "Health {{ id: {id} }}"),
            Message::Healthy { id, sessions } => {
                write!(formatter, "Healthy {{ id: {id}, sessions: {sessions} }}")
            }
            Message::Diarize(job) => job.fmt(formatter),
            Message::Diarized { id, turns, matches } => write!(
                formatter,
                "Diarized {{ id: {id}, turns: {}, matches: {} }}",
                turns.len(),
                matches.len()
            ),
            Message::Enroll(job) => job.fmt(formatter),
            Message::Enrolled {
                id,
                backend,
                values,
            } => write!(
                formatter,
                "Enrolled {{ id: {id}, backend: {backend:?}, values: {} }}",
                values.len()
            ),
            Message::EndSession { session } => {
                write!(formatter, "EndSession {{ session: {session} }}")
            }
            Message::Failed { id, reason } => {
                write!(formatter, "Failed {{ id: {id}, reason: {reason:?} }}")
            }
            Message::Stop => formatter.write_str("Stop"),
        }
    }
}
