# Changelog

All notable changes to Symlab Kantha are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [1.0.0] - 2026-12-31

The first stable release. The public API of `kantha-core`, `kantha-proto`, `kantha-client` and
`kantha-sidecar`, and protocol version 1, are promised under semver; `docs/api-stability.md`
says what that covers.

### Added

- **Overlapped speech.** `MergeSettings::keep_overlap`: where one source (one diarizer scope, the
  voice matches, the host's labels) says two speakers at once, each gets a turn, and a source
  that agrees with the winner (a label linked to the enrolled voice that won) keeps its other
  speakers. Turns of one speaker never overlap, and join only across a gap no other speaker
  spoke in. DER already counted overlapped speech for every speaker, with `skip_overlap` to
  leave it out; it is now tested with overlapping hypotheses too. The protocol always allowed
  overlapping turns. The reference backend still finds one speaker per sample.
- **Sample rates.** The reference backend takes 8, 16, 44.1 and 48 kHz
  (`REFERENCE_SAMPLE_RATES`) through a deterministic whole-number resampler to 16 kHz, and puts
  turns back on the clip's own samples. Its ready says sample rate 0 (several).
- **A model backend, without changing Kantha.** `ExternalBackend` and
  `kantha-sidecar --backend external --program …`: a program of your own, in any language, gets
  each job's sound over a small line protocol and answers with turns (overlapping ones too),
  per-speaker embeddings and voiceprints (`docs/external-backend.md`). The sidecar checks every
  line, numbers speaker names per session, and matches embeddings to enrolled voices of the same
  model. `kantha-external-example` (feature `external-example`) is a skeleton to copy. The
  reference backend stays the default.
- `BackendInfo::new` and `BackendInfo::enrolls`: a backend that does not enroll is no longer said
  to.
- Builders for the settings and evidence: `Evidence::new` and `with_parts`, `with_provider`,
  `with_clusters`, `with_matches`; `MergeSettings::with_join_gap_samples`, `with_keep_overlap`;
  `DerSettings::with_collar_samples`, `with_skip_overlap`; `ContractInput::new`.
- Fuzz targets (`fuzz/`, cargo-fuzz) for the protocol decoder and stream reader, and for the RTTM
  reader. On the build machine (`fuzz/run.sh 60`, cargo-fuzz 0.13.2, nightly) each ran 60 s
  with no crash: `proto_decode` 409 137 runs, corpus 222; `rttm_parse` 346 895 runs, corpus 496.
- A seeded property test of the resolver: random evidence of every kind, with random settings,
  over several calls, never panics, gives the same turns in any order, and keeps every promise
  about turns and numbers (REQ-KANTHA-060).
- A release workflow: on a tag `vX.Y.Z`, the crates go to crates.io in dependency order
  (versions already there are skipped; tags with a hyphen are test builds and skip crates.io),
  and a GitHub Release gets these notes and the sidecar for Linux x86_64 and aarch64.
- `docs/api-stability.md`, `docs/external-backend.md`; doc examples on the main entry points.
- The lab, *Somebody Spoke in the Dark* (`site/`), published with the documents on GitHub Pages: a radio play for
  three synthesized voices, diarized live in the browser by the reference backend and the resolver as WebAssembly
  (`site/wasm`, a crate of its own outside the workspace), with voiceprints from audition reels, host buttons, a
  stand-in recogniser's labels and DER against the script; a headless-browser test on the build machine.

### Changed

- Settings, outputs and configuration that may grow are `#[non_exhaustive]`: `Evidence`,
  `MergeSettings`, `Resolution`, `DerSettings`, `Der`, `PartSpeakers`, `SpeakerInfo`,
  `Supervision`, `SidecarCommand`, `ContractInput`, `BackendInfo`, `ReferenceSettings`,
  `ServeSettings`. Build them with their constructor, `Default` or `with_` methods and set their
  public fields; struct literals no longer compile outside their crate.
- `Resolution::turns` are ordered by start, then end, then speaker.
- A turn joins the previous turn of its speaker only when no other speaker spoke in the gap
  (always so without overlap, where the turns between were another speaker's).
- `CLIP_SAMPLES_MAX` is counted at 16 kHz: five minutes at any rate.

### Measured

The reference backend on synthesized dialogues at every rate (`cargo test -p kantha-sidecar
--test rates -- --nocapture`, in a `rust:1-bookworm` container). The 16 kHz dialogues recorded
(converted) at 8, 44.1 and 48 kHz score as at 16 kHz: the interview 8 ‰ without a collar and 0 ‰
with 250 ms, the meeting 23 ‰ and 1 ‰. A voice enrolled at one rate is matched on all of its
speech at another, and on under 1 % of the other voice's. Dialogues synthesized natively at each
rate are other voices to thresholds chosen at 16 kHz: the interview 41, 9 and 10 ‰ (11, 0 and 0 ‰
with the collar), the meeting 207, 123 and 55 ‰ at 8, 44.1 and 48 kHz. Synthesized voices only.

### Deferred

- A model in the box: Kantha ships none. The way in is `ExternalBackend` or a `Backend` of your
  own; the reference backend has not met real recordings.
- Finding overlapped speech in the reference backend (the representation, the resolver and DER
  handle it).
- The Shruti side (`docs/shruti-integration.md`): the `speakers` event, Setu passing recogniser
  turns through, and DER in `shruti-tula` and its JavaScript port.
- `cargo semver-checks` in CI, once 1.0.0 is on crates.io to check against.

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
