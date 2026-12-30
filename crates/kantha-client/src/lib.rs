//! # kantha-client
//!
//! What Shruti (or any hub) depends on to get speaker turns from Kantha.
//!
//! - [`Diarizer`]: say who speaks when in a clip, within a budget, or a typed
//!   [`DiarizeFailure`]; measure a voice for enrollment. Its contract is on the trait, and
//!   `contract::check` (cargo feature `contract`) proves it for any implementation.
//! - [`Sidecar`]: a [`Diarizer`] that runs Kantha's sidecar as a supervised process. It is
//!   started at once and health-checked while idle; a sidecar that crashes, hangs, breaks the
//!   protocol or misses a health check is killed and started again after a backoff that doubles
//!   ([`Supervision`]). Calls go through a bounded queue: a full queue is `Busy` and a sidecar
//!   that is down is `Unavailable`, both at once, so a caller never blocks past its budget and
//!   never loses a part waiting for Kantha.
//! - [`NoDiarizer`]: the diarizer of a host that has none: always `Unavailable`, so turns come
//!   from the recognisers' own diarization alone.
//! - `kantha-fake-sidecar`: a sidecar with no backend that misbehaves on purpose, for tests.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod answer;
mod backoff;
#[cfg(feature = "contract")]
pub mod contract;
mod diarize;
mod process;
mod sidecar;
mod supervisor;

pub use answer::SIDECAR_LABEL_PREFIX;
pub use backoff::Supervision;
pub use diarize::{
    DiarizeFailure, DiarizeRequest, Diarizer, EnrollRequest, NoDiarizer, refuse_empty,
};
pub use process::SidecarCommand;
pub use sidecar::{DEADLINE_SLACK, Sidecar};
pub use supervisor::SidecarCounts;
