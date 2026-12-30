//! Reading a message: the header is checked first (magic, version, kind, a body within the
//! limit), so a reader never takes in more than the limit; then the body against its checksum,
//! field by field. Bytes that are not a message are a [`ProtocolError`], never a panic.

use kantha_core::fnv1a;

use crate::encode::{
    BODY_BYTES_MAX, ENROLLED_MAX, HEADER_BYTES, MAGIC, PROTOCOL_VERSION, ProtocolError,
    TEXT_BYTES_MAX, VOICEPRINT_VALUES_MAX, kind, reason,
};
use crate::message::{
    DiarizeJob, EnrollJob, FailureReason, Message, Ready, WireEnrollment, WireMatch, WireTurn,
};

/// The most a confidence or score may be, in thousandths.
const PERMILLE_MAX: u16 = 1000;
/// Bytes of one turn or match in a body.
const SPAN_ITEM_BYTES: usize = 22;
/// The fewest bytes of one enrollment in a body: three empty counts.
const ENROLLMENT_BYTES_MIN: usize = 12;

/// A checked header: what kind of body follows and how long it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The kind tag.
    pub kind: u8,
    /// Bytes in the body.
    pub body_bytes: u32,
    /// FNV-1a of the body.
    pub checksum: u64,
}

/// Reads a header.
///
/// # Errors
///
/// A wrong magic or version, a kind this version does not have, or a body over the limit.
pub fn read_header(bytes: &[u8; HEADER_BYTES]) -> Result<Header, ProtocolError> {
    let mut reader = Reader { rest: bytes };
    if reader.take(2)? != MAGIC {
        return Err(ProtocolError::BadMagic);
    }
    let version = reader.u8()?;
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::BadVersion(version));
    }
    let tag = reader.u8()?;
    if !(kind::READY..=kind::STOP).contains(&tag) {
        return Err(ProtocolError::UnknownKind(tag));
    }
    let body_bytes = reader.u32()?;
    if body_bytes > BODY_BYTES_MAX {
        return Err(ProtocolError::TooLong);
    }
    Ok(Header {
        kind: tag,
        body_bytes,
        checksum: reader.u64()?,
    })
}

/// Reads the body that follows a checked header.
///
/// # Errors
///
/// A body of another length or checksum, or fields that do not fit their kind.
pub fn read_body(header: Header, body: &[u8]) -> Result<Message, ProtocolError> {
    let body_bytes = usize::try_from(header.body_bytes).map_err(|_| ProtocolError::TooLong)?;
    if body.len() < body_bytes {
        return Err(ProtocolError::Truncated);
    }
    if body.len() > body_bytes {
        return Err(ProtocolError::TrailingBytes);
    }
    if fnv1a(body) != header.checksum {
        return Err(ProtocolError::BadChecksum);
    }
    let mut reader = Reader { rest: body };
    let message = reader.message(header.kind)?;
    if !reader.rest.is_empty() {
        return Err(ProtocolError::TrailingBytes);
    }
    Ok(message)
}

/// Reads one whole message from `bytes`, which must hold exactly one.
///
/// # Errors
///
/// As [`read_header`] and [`read_body`]; [`ProtocolError::Truncated`] when fewer bytes than a
/// header.
pub fn decode(bytes: &[u8]) -> Result<Message, ProtocolError> {
    let (head, body) = bytes
        .split_at_checked(HEADER_BYTES)
        .ok_or(ProtocolError::Truncated)?;
    let head: &[u8; HEADER_BYTES] = head.try_into().map_err(|_| ProtocolError::Truncated)?;
    read_body(read_header(head)?, body)
}

/// What is left of a body to read.
struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// The message of kind `tag`.
    fn message(&mut self, tag: u8) -> Result<Message, ProtocolError> {
        match tag {
            kind::READY => self.ready(),
            kind::HEALTH => Ok(Message::Health { id: self.u64()? }),
            kind::HEALTHY => Ok(Message::Healthy {
                id: self.u64()?,
                sessions: self.u32()?,
            }),
            kind::DIARIZE => self.diarize(),
            kind::DIARIZED => self.diarized(),
            kind::ENROLL => Ok(Message::Enroll(EnrollJob {
                id: self.u64()?,
                budget_ms: self.u32()?,
                sample_rate: self.u32()?,
                pcm: self.samples(usize::MAX)?,
            })),
            kind::ENROLLED => Ok(Message::Enrolled {
                id: self.u64()?,
                backend: self.text()?,
                values: self.samples(VOICEPRINT_VALUES_MAX)?,
            }),
            kind::END_SESSION => Ok(Message::EndSession {
                session: self.u64()?,
            }),
            kind::FAILED => Ok(Message::Failed {
                id: self.u64()?,
                reason: failure(self.u8()?)?,
            }),
            kind::STOP => Ok(Message::Stop),
            other => Err(ProtocolError::UnknownKind(other)),
        }
    }

    fn ready(&mut self) -> Result<Message, ProtocolError> {
        Ok(Message::Ready(Ready {
            backend: self.text()?,
            version: self.u32()?,
            abilities: self.u8()?,
            sample_rate: self.u32()?,
            queue_max: self.u32()?,
        }))
    }

    fn diarize(&mut self) -> Result<Message, ProtocolError> {
        let id = self.u64()?;
        let session = self.u64()?;
        let budget_ms = self.u32()?;
        let sample_rate = self.u32()?;
        let speakers_max = self.u32()?;
        let count = self.count(ENROLLMENT_BYTES_MIN)?;
        if count > ENROLLED_MAX {
            return Err(ProtocolError::TooLong);
        }
        let mut enrolled = Vec::with_capacity(count);
        for _ in 0..count {
            enrolled.push(WireEnrollment {
                enrolled: self.text()?,
                backend: self.text()?,
                values: self.samples(VOICEPRINT_VALUES_MAX)?,
            });
        }
        Ok(Message::Diarize(DiarizeJob {
            id,
            session,
            budget_ms,
            sample_rate,
            speakers_max,
            enrolled,
            pcm: self.samples(usize::MAX)?,
        }))
    }

    fn diarized(&mut self) -> Result<Message, ProtocolError> {
        let id = self.u64()?;
        let mut turns = Vec::new();
        for _ in 0..self.count(SPAN_ITEM_BYTES)? {
            let (start, end, label, confidence) = self.span_item()?;
            turns.push(WireTurn {
                start,
                end,
                label,
                confidence,
            });
        }
        let mut matches = Vec::new();
        for _ in 0..self.count(SPAN_ITEM_BYTES)? {
            let (start, end, enrolled, score) = self.span_item()?;
            matches.push(WireMatch {
                start,
                end,
                enrolled,
                score,
            });
        }
        Ok(Message::Diarized { id, turns, matches })
    }

    /// A turn's or a match's fields; the last, in thousandths, at most 1000.
    fn span_item(&mut self) -> Result<(u64, u64, u32, u16), ProtocolError> {
        let start = self.u64()?;
        let end = self.u64()?;
        let label = self.u32()?;
        let permille = self.u16()?;
        if permille > PERMILLE_MAX {
            return Err(ProtocolError::BadValue);
        }
        Ok((start, end, label, permille))
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], ProtocolError> {
        let (taken, rest) = self
            .rest
            .split_at_checked(count)
            .ok_or(ProtocolError::Truncated)?;
        self.rest = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtocolError> {
        self.take(N)?
            .try_into()
            .map_err(|_| ProtocolError::Truncated)
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(u8::from_le_bytes(self.array()?))
    }

    fn u16(&mut self) -> Result<u16, ProtocolError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, ProtocolError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// A count of items of at least `item_bytes` each; refused when the rest of the body could
    /// not hold them, so a lying count reserves nothing.
    fn count(&mut self, item_bytes: usize) -> Result<usize, ProtocolError> {
        let count = usize::try_from(self.u32()?).map_err(|_| ProtocolError::TooLong)?;
        if count.saturating_mul(item_bytes) > self.rest.len() {
            return Err(ProtocolError::TooLong);
        }
        Ok(count)
    }

    fn text(&mut self) -> Result<String, ProtocolError> {
        let length = self.count(1)?;
        if length > TEXT_BYTES_MAX {
            return Err(ProtocolError::TooLong);
        }
        let bytes = self.take(length)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| ProtocolError::BadText)
    }

    /// Samples, at most `most` of them.
    fn samples(&mut self, most: usize) -> Result<Vec<i16>, ProtocolError> {
        let count = self.count(2)?;
        if count > most {
            return Err(ProtocolError::TooLong);
        }
        let bytes = self.take(count.saturating_mul(2))?;
        Ok(bytes
            .chunks_exact(2)
            .map(|pair| {
                i16::from_le_bytes([
                    pair.first().copied().unwrap_or(0),
                    pair.last().copied().unwrap_or(0),
                ])
            })
            .collect())
    }
}

/// The failure reason of a tag.
const fn failure(tag: u8) -> Result<FailureReason, ProtocolError> {
    match tag {
        reason::REFUSED => Ok(FailureReason::Refused),
        reason::ERROR => Ok(FailureReason::Error),
        reason::BUSY => Ok(FailureReason::Busy),
        reason::EXPIRED => Ok(FailureReason::Expired),
        reason::TOO_LITTLE_SPEECH => Ok(FailureReason::TooLittleSpeech),
        _ => Err(ProtocolError::BadValue),
    }
}
