# What 1.0 promises

Kantha 1.0 follows [Semantic Versioning](https://semver.org/). This page says what that covers:
what a 1.x release may not break, what it may add, and what is not promised at all.

## Contents

1. [The crates' public API](#the-crates-public-api)
2. [The protocol](#the-protocol)
3. [Behaviour](#behaviour)
4. [The external backend's line protocol](#the-external-backends-line-protocol)
5. [Not promised](#not-promised)
6. [Rust version](#rust-version)

## The crates' public API

Everything exported from the `lib.rs` of `kantha-core`, `kantha-proto`, `kantha-client`
(with its `contract` feature) and `kantha-sidecar` is public API. In 1.x nothing in it is removed,
renamed, or changed in a way that breaks code that compiles against 1.0.

Items are of three kinds:

**Open for growth (`#[non_exhaustive]`).** A minor version may add a field or a variant. Build
them with their constructor, `Default` or `with_` methods, then set public fields; match their
enums with a wildcard arm.

| Crate | Structs | Enums |
|---|---|---|
| `kantha-core` | `Evidence`, `MergeSettings`, `Resolution`, `DerSettings`, `Der`, `PartSpeakers`, `SpeakerInfo` | `MergeError`, `ScoreError`, `RttmProblem` |
| `kantha-proto` | | `ProtocolError`, `WireError` |
| `kantha-client` | `DiarizeRequest`, `EnrollRequest`, `Supervision`, `SidecarCommand`, `SidecarCounts`, `ContractInput` | `DiarizeFailure`, `ContractBreach` |
| `kantha-sidecar` | `BackendInfo`, `ReferenceSettings`, `ServeSettings`, `ExternalSettings` | `BackendFailure` |

**Frozen records.** Plain data whose fields are its meaning. They stay exactly as they are in 1.x,
so they may be built with struct literals and matched exhaustively:

- `kantha-core`: `Span`, `Permille`, `Ratio`, `Label`, `RawTurn`, `VoiceMatch`, `Diarization`,
  `ScopedTurns`, `Part`, `WordSpan`, `Voiceprint`, `Enrollment`, `Turn`, `SpeakerId`, `WordRun`,
  `Segment`, `RttmError`, and the enum `Origin` (its order is the precedence; a new origin would
  change what wins, so it is a major version).
- `kantha-proto`: every message type (below).
- `kantha-sidecar`: `DiarizeInput`, `Found`, `Measured`: the backend's view of protocol version 1.

**Traits.** `Diarizer` (client) and `Backend` (sidecar) keep their methods and contracts. A
minor version may add a method only with a default body that keeps the contract.

Constants (limits such as `PIECES_MAX`, `BODY_BYTES_MAX`, `REFERENCE_SAMPLE_RATES`) keep their
meaning; a limit may be raised in a minor version, never lowered.

## The protocol

Protocol version 1 (`docs/protocol.md`, pinned by golden bytes in
`crates/kantha-proto/tests/protocol.rs`) is frozen for all of 1.x: every kind, field, order,
limit and reason tag stays as it is, and the version byte stays 1. A hub of any 1.x release
talks to a sidecar of any 1.x release.

That is why `Message`, `FailureReason` and the message structs (`Ready`, `DiarizeJob`,
`EnrollJob`, `WireEnrollment`, `WireTurn`, `WireMatch`, `Header`) are not `non_exhaustive`: both
sides match every kind, and a new kind, field or reason is a new protocol version, which comes
with kantha-proto 2.0 (and both sides refuse a version they do not know).

## Behaviour

Promised, and held by numbered requirements with tests (`docs/requirements.md`):

- **Precedence**: host label > voiceprint match > provider label > Kantha's own clustering.
- **Stable numbers**: a speaker's number never changes within one `Resolver`.
- **Same in, same out**: the same evidence gives the same turns in any order; the reference
  backend gives the same answer to the same sound, byte for byte, on every machine.
- **Overlap**: with `MergeSettings::keep_overlap` off (the default) every sample has at most one
  speaker; on, overlap reported by one source is kept as overlapping turns.
- **Never in the way**: every `Diarizer` call returns within its budget and `DEADLINE_SLACK`,
  and failures are typed.
- **Scoring**: `der` is the NIST definition in whole samples with the exact best mapping;
  overlapped speech counts every speaker unless `skip_overlap`.
- **Privacy**: no sound, voiceprint values or enrolled ids in a `Debug` output.

The reference backend's *thresholds and numbers* are not promised: a 1.x release may make it
better. Its DER bounds on the synthesized dialogues only ever tighten. Its voiceprint name
(`reference-1`) changes, with a new `REFERENCE_VERSION`, whenever a voiceprint of the old one
would no longer compare; hosts then enroll again.

## The external backend's line protocol

The lines between the sidecar and an external program (`docs/external-backend.md`) are frozen
like the sidecar protocol: a 1.x sidecar runs any program written for 1.0. A new kind of line
may be added only where an old program never sees it.

## Not promised

- Anything not exported from a `lib.rs`, and the binaries' exit codes beyond 0, 1 and 2.
- `Debug` text (its *privacy* is promised, not its shape) and `Display` text of errors.
- The `kantha-fake-sidecar` and `kantha-external-example` programs, which exist for tests and as
  a skeleton to copy.
- Accuracy on real recordings: the reference backend has met synthesized voices only.

## Rust version

The minimum supported Rust version is 1.85 (edition 2024). Raising it is a minor version, with
a line in `CHANGELOG.md`.
