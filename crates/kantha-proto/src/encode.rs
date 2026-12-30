//! The bytes of a message: a header of 16 bytes, then the body.
//!
//! ```text
//! magic "KN" (2) | version (1) | kind (1) | body length u32 (4) | FNV-1a of the body u64 (8)
//! ```
//!
//! Numbers are little-endian. A text is a u32 byte count and UTF-8; a list is a u32 count and its
//! items; sound and voiceprints are a u32 count and 16-bit samples. Each kind's body is written
//! in the field order of its message.

use kantha_core::fnv1a;

use crate::message::{
    DiarizeJob, EnrollJob, FailureReason, Message, Ready, WireEnrollment, WireMatch, WireTurn,
};

/// The version of these messages. A new meaning gets a new version, never an old tag.
pub const PROTOCOL_VERSION: u8 = 1;
/// The first two bytes of every message.
pub const MAGIC: [u8; 2] = *b"KN";
/// Bytes in a header.
pub const HEADER_BYTES: usize = 16;
/// The largest body: 32 MiB holds about 17 minutes of 16 kHz sound.
pub const BODY_BYTES_MAX: u32 = 32 * 1024 * 1024;
/// The longest text (a backend's name, an enrolled speaker's id), in bytes.
pub const TEXT_BYTES_MAX: usize = 256;
/// The most enrolled voices one job may carry.
pub const ENROLLED_MAX: usize = 64;
/// The most numbers in one voiceprint.
pub const VOICEPRINT_VALUES_MAX: usize = 4096;

/// Why bytes are not a message, or a message cannot be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProtocolError {
    /// The header does not start with [`MAGIC`].
    BadMagic,
    /// Another version of the protocol.
    BadVersion(u8),
    /// A kind this version does not have.
    UnknownKind(u8),
    /// A body longer than [`BODY_BYTES_MAX`], or a list or text longer than its limit or its
    /// body.
    TooLong,
    /// The body does not match its checksum.
    BadChecksum,
    /// The body ends before its fields do.
    Truncated,
    /// The body goes on after its fields.
    TrailingBytes,
    /// A text that is not UTF-8.
    BadText,
    /// A field out of its range.
    BadValue,
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "sidecar protocol: {self:?}")
    }
}

impl std::error::Error for ProtocolError {}

/// The kind tags. A tag never changes meaning.
pub(crate) mod kind {
    pub const READY: u8 = 1;
    pub const HEALTH: u8 = 2;
    pub const HEALTHY: u8 = 3;
    pub const DIARIZE: u8 = 4;
    pub const DIARIZED: u8 = 5;
    pub const ENROLL: u8 = 6;
    pub const ENROLLED: u8 = 7;
    pub const END_SESSION: u8 = 8;
    pub const FAILED: u8 = 9;
    pub const STOP: u8 = 10;
}

/// The tags of the failure reasons.
pub(crate) mod reason {
    pub const REFUSED: u8 = 1;
    pub const ERROR: u8 = 2;
    pub const BUSY: u8 = 3;
    pub const EXPIRED: u8 = 4;
    pub const TOO_LITTLE_SPEECH: u8 = 5;
}

/// The bytes of a message, header included.
///
/// # Errors
///
/// [`ProtocolError::TooLong`] when a text, list or the body passes its limit.
pub fn encode(message: &Message) -> Result<Vec<u8>, ProtocolError> {
    let mut body = Body::default();
    let tag = body.message(message)?;
    let body = body.bytes;
    let body_bytes = u32::try_from(body.len()).map_err(|_| ProtocolError::TooLong)?;
    if body_bytes > BODY_BYTES_MAX {
        return Err(ProtocolError::TooLong);
    }
    let mut out = Vec::with_capacity(HEADER_BYTES.saturating_add(body.len()));
    out.extend_from_slice(&MAGIC);
    out.push(PROTOCOL_VERSION);
    out.push(tag);
    out.extend_from_slice(&body_bytes.to_le_bytes());
    out.extend_from_slice(&fnv1a(&body).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// A body being written.
#[derive(Default)]
struct Body {
    bytes: Vec<u8>,
}

impl Body {
    /// Writes a message's fields; returns its kind tag.
    fn message(&mut self, message: &Message) -> Result<u8, ProtocolError> {
        match message {
            Message::Ready(ready) => self.ready(ready),
            Message::Health { id } => {
                self.u64(*id);
                Ok(kind::HEALTH)
            }
            Message::Healthy { id, sessions } => {
                self.u64(*id);
                self.u32(*sessions);
                Ok(kind::HEALTHY)
            }
            Message::Diarize(job) => self.diarize(job),
            Message::Diarized { id, turns, matches } => self.diarized(*id, turns, matches),
            Message::Enroll(job) => self.enroll(job),
            Message::Enrolled {
                id,
                backend,
                values,
            } => {
                self.u64(*id);
                self.text(backend)?;
                self.samples(values)?;
                Ok(kind::ENROLLED)
            }
            Message::EndSession { session } => {
                self.u64(*session);
                Ok(kind::END_SESSION)
            }
            Message::Failed { id, reason } => {
                self.u64(*id);
                self.u8(reason_tag(*reason));
                Ok(kind::FAILED)
            }
            Message::Stop => Ok(kind::STOP),
        }
    }

    fn ready(&mut self, ready: &Ready) -> Result<u8, ProtocolError> {
        self.text(&ready.backend)?;
        self.u32(ready.version);
        self.u8(ready.abilities);
        self.u32(ready.sample_rate);
        self.u32(ready.queue_max);
        Ok(kind::READY)
    }

    fn diarize(&mut self, job: &DiarizeJob) -> Result<u8, ProtocolError> {
        self.u64(job.id);
        self.u64(job.session);
        self.u32(job.budget_ms);
        self.u32(job.sample_rate);
        self.u32(job.speakers_max);
        if job.enrolled.len() > ENROLLED_MAX {
            return Err(ProtocolError::TooLong);
        }
        self.count(job.enrolled.len())?;
        for enrollment in &job.enrolled {
            self.enrollment(enrollment)?;
        }
        self.samples(&job.pcm)?;
        Ok(kind::DIARIZE)
    }

    fn enrollment(&mut self, enrollment: &WireEnrollment) -> Result<(), ProtocolError> {
        if enrollment.values.len() > VOICEPRINT_VALUES_MAX {
            return Err(ProtocolError::TooLong);
        }
        self.text(&enrollment.enrolled)?;
        self.text(&enrollment.backend)?;
        self.samples(&enrollment.values)
    }

    fn diarized(
        &mut self,
        id: u64,
        turns: &[WireTurn],
        matches: &[WireMatch],
    ) -> Result<u8, ProtocolError> {
        self.u64(id);
        self.count(turns.len())?;
        for turn in turns {
            self.u64(turn.start);
            self.u64(turn.end);
            self.u32(turn.label);
            self.u16(turn.confidence);
        }
        self.count(matches.len())?;
        for found in matches {
            self.u64(found.start);
            self.u64(found.end);
            self.u32(found.enrolled);
            self.u16(found.score);
        }
        Ok(kind::DIARIZED)
    }

    fn enroll(&mut self, job: &EnrollJob) -> Result<u8, ProtocolError> {
        self.u64(job.id);
        self.u32(job.budget_ms);
        self.u32(job.sample_rate);
        self.samples(&job.pcm)?;
        Ok(kind::ENROLL)
    }

    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn count(&mut self, count: usize) -> Result<(), ProtocolError> {
        self.u32(u32::try_from(count).map_err(|_| ProtocolError::TooLong)?);
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), ProtocolError> {
        if text.len() > TEXT_BYTES_MAX {
            return Err(ProtocolError::TooLong);
        }
        self.count(text.len())?;
        self.bytes.extend_from_slice(text.as_bytes());
        Ok(())
    }

    fn samples(&mut self, samples: &[i16]) -> Result<(), ProtocolError> {
        let bytes = samples.len().saturating_mul(2);
        if bytes > usize::try_from(BODY_BYTES_MAX).unwrap_or(usize::MAX) {
            return Err(ProtocolError::TooLong);
        }
        self.count(samples.len())?;
        self.bytes.reserve(bytes);
        for sample in samples {
            self.bytes.extend_from_slice(&sample.to_le_bytes());
        }
        Ok(())
    }
}

/// The tag of a failure reason.
const fn reason_tag(failure: FailureReason) -> u8 {
    match failure {
        FailureReason::Refused => reason::REFUSED,
        FailureReason::Error => reason::ERROR,
        FailureReason::Busy => reason::BUSY,
        FailureReason::Expired => reason::EXPIRED,
        FailureReason::TooLittleSpeech => reason::TOO_LITTLE_SPEECH,
    }
}
