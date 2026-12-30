//! # kantha-proto
//!
//! The protocol between a Kantha hub and its sidecar process, over the sidecar's stdin and
//! stdout. Both sides use this crate.
//!
//! - [`Message`]: every message. The sidecar says [`Message::Ready`] once its backend is loaded
//!   and answers [`Message::Health`] at any time, even while a job runs. Jobs
//!   ([`Message::Diarize`], [`Message::Enroll`]) carry a number the answer gives back and a
//!   budget; a job whose budget ran out before it started is answered
//!   [`FailureReason::Expired`], and a job beyond the sidecar's queue is answered
//!   [`FailureReason::Busy`] at once, so the hub never waits on a full sidecar.
//! - [`encode`], [`decode`], [`read_header`], [`read_body`]: the bytes, with a checksum on every
//!   body and limits on every length, checked before anything is read.
//! - [`write_message`], [`read_message`]: over a byte stream.
//!
//! See `docs/protocol.md` for the bytes. This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod decode;
mod encode;
mod message;
mod wire;

pub use decode::{Header, decode, read_body, read_header};
pub use encode::{
    BODY_BYTES_MAX, ENROLLED_MAX, HEADER_BYTES, MAGIC, PROTOCOL_VERSION, ProtocolError,
    TEXT_BYTES_MAX, VOICEPRINT_VALUES_MAX, encode,
};
pub use message::{
    ABLE_DIARIZE, ABLE_ENROLL, ABLE_IDENTIFY, DiarizeJob, EnrollJob, FailureReason, Message, Ready,
    WireEnrollment, WireMatch, WireTurn,
};
pub use wire::{WireError, read_message, write_message};
