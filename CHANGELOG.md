# Changelog

All notable changes to Symlab Kantha are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- The lab, *Somebody Spoke in the Dark* (`site/`), published with the documents on GitHub Pages: a radio play for
  three synthesized voices, diarized live in the browser by the reference backend and the resolver as WebAssembly
  (`site/wasm`, a crate of its own outside the workspace), with voiceprints from audition reels, host buttons, a
  stand-in recogniser's labels and DER against the script; a headless-browser test on the build machine.

## [0.1.0-rc.1] - 2026-12-31

The first release candidate.

### Added

- `kantha-core`: turns, speakers and evidence; the `Resolver`, which merges a dictation's evidence
  with fixed precedence (host label > voiceprint match > provider label > own clustering), links
  anonymous labels to named speakers, and keeps speaker numbers stable across calls;
  `attribute_parts` and `attribute_words`, which put turns onto Shruti's parts and phrase words; `der`,
  the diarization error rate with a collar and optional skipping of overlapped speech, in whole
  samples with the exact best speaker mapping; `parse_rttm`; `similarity_permille`.
- `kantha-proto`: protocol version 1 between hub and sidecar over stdio. It has health and ready
  messages, numbered jobs with budgets, `Busy` and `Expired` answers, a checksum on every body, and
  limits checked before reading.
- `kantha-client`: the `Diarizer` trait with its contract suite (feature `contract`), the
  supervised `Sidecar` (spawn, health checks, restart with doubling backoff, crash isolation, a
  bounded queue, deadlines, `Unavailable` and `Busy` at once), `NoDiarizer`, and
  `kantha-fake-sidecar` for tests.
- `kantha-sidecar`: the serve loop, the `Backend` trait and the reference backend. It runs energy
  voice detection, cepstral means and median pitch over one-second windows, two-stage
  average-linkage clustering, labels per session, and voiceprint enrollment and verification by
  cosine similarity. Everything is whole-number arithmetic and deterministic.
- Tests on synthesized voices only, with DER bounds and byte-for-byte determinism; numbered
  requirements traced to tests (`cargo xtask trace`); `cargo xtask check` with Shruti's code
  standard; CI on Linux and Windows.

### Deferred

- A model backend in the sidecar (an ONNX segmentation and embedding model, or a diart-style
  service) behind the `Backend` trait. The reference backend has not met real recordings.
- Overlapped speech: one speaker per sample for now.
- Sample rates other than 16 kHz in the reference backend.
- The Shruti side (`docs/shruti-integration.md`): the `speakers` event, Setu passing recogniser
  turns through, and DER in `shruti-tula` and its JavaScript port.
- Fuzz targets for the protocol decoder, `cargo semver-checks` once the crates are published, and
  a seeded simulator for the resolver beyond the random-evidence test.
