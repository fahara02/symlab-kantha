//! # kantha-sidecar
//!
//! Kantha's sidecar: a process of its own that speaks `kantha-proto` on stdin and stdout and
//! hosts a diarization backend, so no model runtime ever runs inside the hub. A crash, hang or
//! leak in a backend stays in this process; the hub's `kantha-client` replaces it.
//!
//! - [`Backend`]: what a backend does (turns, voiceprints, sessions). A stronger model backend
//!   implements it here and changes nothing on the hub's side.
//! - [`ReferenceBackend`]: the first backend. Deterministic whole-number signal work with no
//!   dependency: energy voice detection, cepstral voice statistics, average-linkage clustering,
//!   and voiceprint enrollment and verification by cosine similarity with a threshold.
//! - [`serve`]: the protocol loop: ready, health checks answered at once, a bounded queue with
//!   `Busy` past it, and jobs past their budget answered `Expired`.
//!
//! The binary `kantha-sidecar` runs the reference backend. This file is the table of contents
//! of the public API.

#![forbid(unsafe_code)]

mod backend;
mod reference;
mod serve;

pub use backend::{Backend, BackendFailure, BackendInfo, DiarizeInput, Found, Measured};
pub use reference::{
    CLIP_SAMPLES_MAX, REFERENCE_NAME, REFERENCE_VERSION, ReferenceBackend, ReferenceSettings,
};
pub use serve::{ServeSettings, serve};
