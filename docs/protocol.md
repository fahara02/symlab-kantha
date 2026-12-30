# The sidecar protocol

A Kantha hub (`kantha-client`'s `Sidecar`) and its sidecar process talk over the sidecar's stdin
and stdout. Every message is a 16-byte header and a body. The Rust values and the code that reads
and writes them are in `crates/kantha-proto`, used by both sides; golden bytes in
`crates/kantha-proto/tests/protocol.rs` pin version 1.

## Contents

1. [A session of the process](#a-session-of-the-process)
2. [Bytes](#bytes)
3. [Messages](#messages)
4. [Budgets, load and health](#budgets-load-and-health)
5. [Limits and errors](#limits-and-errors)
6. [Versions](#versions)

## A session of the process

1. The hub starts the sidecar. The sidecar loads its backend and says **Ready** once: its
   backend's name and version, what it can do, the sample rate it takes, and its queue length.
2. The hub sends one job at a time (**Diarize** or **Enroll**), each with a number of its own and a
   budget. The sidecar answers each job once, with the same number: **Diarized**, **Enrolled** or
   **Failed**.
3. At any time the hub may send **Health**; the sidecar answers **Healthy** at once, even while a
   job runs (a thread of its own reads the hub's messages).
4. **EndSession** tells the sidecar to forget a session (a dictation ended). It is not answered.
5. **Stop** asks the sidecar to finish and leave. The hub kills it after a short grace either way.

The hub kills and replaces a sidecar that crashes, hangs, answers what is not an answer, or misses
a health check (see `DESIGN.md`).

## Bytes

```text
magic "KN" (2) | version (1) | kind (1) | body length u32 (4) | FNV-1a 64 of the body (8) | body
```

All numbers are little-endian. In a body:

- `u8`, `u16`, `u32`, `u64`: that many bytes;
- **text**: a `u32` byte count, then UTF-8;
- **list**: a `u32` count, then the items;
- **samples**: a `u32` count, then signed 16-bit values (mono PCM, or a voiceprint's numbers).

## Messages

Each body holds its fields in the order listed.

| Kind | Name | Direction | Body |
|---|---|---|---|
| 1 | Ready | sidecar → hub | backend text, version `u32`, abilities `u8` (1 diarize, 2 enroll, 4 identify), sample rate `u32` (0 for several), queue `u32` |
| 2 | Health | hub → sidecar | id `u64` |
| 3 | Healthy | sidecar → hub | id `u64`, sessions held `u32` |
| 4 | Diarize | hub → sidecar | id `u64`, session `u64`, budget ms `u32`, sample rate `u32`, most speakers `u32` (0 unknown), enrolled list (each: enrolled id text, backend text, values samples), sound samples |
| 5 | Diarized | sidecar → hub | id `u64`, turns list (each: start `u64`, end `u64`, label `u32`, confidence `u16`), matches list (each: start `u64`, end `u64`, enrolled index `u32`, score `u16`) |
| 6 | Enroll | hub → sidecar | id `u64`, budget ms `u32`, sample rate `u32`, sound samples |
| 7 | Enrolled | sidecar → hub | id `u64`, backend text, values samples |
| 8 | EndSession | hub → sidecar | session `u64` |
| 9 | Failed | sidecar → hub | id `u64`, reason `u8`: 1 refused, 2 error, 3 busy, 4 expired, 5 too little speech |
| 10 | Stop | hub → sidecar | empty |

- **Times** in Diarized are samples from the first sample of the job's sound, at the job's own
  sample rate; the hub moves them onto the dictation's clock. Every turn and match has
  `start < end <= samples in the job`.
- **Overlap.** Turns of different labels may overlap: overlapped speech, when the backend hears
  it. The reference backend never sends overlapping turns; a model backend may.
- **Sample rate.** Ready's rate is the only one the backend takes, or 0 when it takes several (the
  reference backend takes 8000, 16000, 44100 and 48000). A job at a rate it does not take is
  answered `Failed` with reason **refused**.
- **Labels** are the session's: label 2 is the same speaker in every job of one session. The hub
  names them `s1`, `s2`, ….
- **Confidence and score** are thousandths, at most 1000.
- **Enrolled voices** are named by their index in the job's list. A voiceprint carries the name and
  version of the backend that made it (`reference-1`); a backend matches only its own.

## Budgets, load and health

- A job's budget counts from the moment the sidecar reads it. A job still waiting when its budget
  has run out is answered `Failed` with reason **expired**, without running.
- The sidecar holds at most `queue` jobs waiting. A job past that is answered `Failed` with reason
  **busy** at once, by the reading thread, so the hub never waits on a full sidecar. The hub's own
  queue is bounded too, and answers its callers `Busy` at once.
- The hub keeps its own deadline on every job. A sidecar that has not answered by then is killed and
  replaced, and the job is answered `TimedOut` to its caller.
- An idle sidecar is asked **Health** every `health_every`; one that does not answer within
  `health_budget` is replaced.

## Limits and errors

| What | Limit |
|---|---|
| Body | 32 MiB (about 17 minutes of 16 kHz sound) |
| Text | 256 bytes |
| Enrolled voices per job | 64 |
| Numbers per voiceprint | 4096 |

A reader checks the header (magic, version, a known kind, a body within the limit) before it reads
the body, so a lying header reserves nothing; a list or text whose count could not fit in the rest of
the body is refused before anything is reserved. Then the body is checked against its checksum and
read field by field; a body that ends early, goes on after its fields, holds text that is not UTF-8
or a value out of range is a typed error. The hub treats any of them as a broken sidecar and replaces
it.

`Debug` of every message shows lengths and numbers, never sound, voiceprint values or enrolled ids.

## Versions

The version byte is 1. A kind or reason tag never changes meaning. A new message, field or reason
is a new protocol version; both sides refuse a version they do not know. That is why the message
and reason enums are not `non_exhaustive`: both sides match every kind.

Version 1 is frozen for all of Kantha 1.x (`docs/api-stability.md`): any 1.x hub talks to any
1.x sidecar. A version 2 would come with `kantha-proto` 2.0.

The decoder and the stream reader are fuzzed (`fuzz/`, target `proto_decode`).
