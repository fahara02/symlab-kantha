//! # kantha-lab
//!
//! The Kantha lab's bridge to the browser. The page runs the real crates as WebAssembly:
//! `kantha-sidecar`'s reference backend (voice detection, cepstra, clustering, voiceprints),
//! `kantha-core`'s resolver, attribution and DER. JSON goes in and out; sound goes in as
//! `Int16Array`. The native tool `make-play` builds the lab's synthesized play with the same
//! code, and records what the build machine heard, so the page can show that the browser heard
//! the same.

#![forbid(unsafe_code)]

pub mod adpcm;
mod bindings;
pub mod lab;
