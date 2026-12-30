# Symlab Kantha

Who spoke when, with every turn accounted for.
Kantha (কণ্ঠ): the voice. Beside Shruti (what is heard), Ison (the sound) and Kalam (the writing).

A speaker separation and identification library for conversation capture. It knows no trade,
person or product. A host gives it sound, its parts and the labels its buttons put on them; it
returns turns of numbered speakers, and which enrolled voice each one is when it knows.

## Purpose
Two or more people talk (a meeting, an interview); each phrase should say who said it. Three
sources say so, with different trust:

1. **The host's labels.** A button in the host's interface says "this part is the interviewer".
   Shruti already carries a part's `label` from the client to the phrase.
2. **A voiceprint.** The signed-in speaker enrolled their voice; Kantha recognises it.
3. **Diarization.** A recogniser's own speaker labels (a batch provider's), passed through Shruti's
   router, or Kantha's own clustering. Anonymous: "speaker A", not who.

Kantha merges them into one answer, puts it onto Shruti's parts and words, and can measure how
right it is (DER), so Tula, Shruti's scorer, can score diarization as it scores words.

## Goals, in order
When two collide, the higher one wins.
1. **Never in the way.** Speaker turns are an addition. A part is never held, lost or slowed down
   because Kantha is slow, down or wrong: every call has a budget and a typed answer, `Unavailable`
   included.
2. **Right before clever.** A button the person pressed beats any model. A voiceprint beats an
   anonymous label. Doubt is never presented as certainty: every turn carries its confidence.
3. **Honest.** The reference backend says what it is: light, deterministic, tested on synthesized
   voices only, not the state of the art. Its numbers are published with how they were measured.
4. **Same in, same out.** The same evidence gives the same turns; the same sound gives the same
   answer, byte for byte, on every machine.
5. **Private.** No sound is kept. A voiceprint belongs to the host, which keeps it and hands it in
   per session; Kantha keeps nothing of a session after it ends. No sound, voiceprint or enrolled id
   goes into a log.
6. **Pluggable.** A stronger backend (a segmentation and embedding model, a separate service) fits
   in the sidecar behind one trait and changes nothing on the hub's side.

Not goals: transcription, separating overlapped voices into separate sound, recognising people
who did not enrol, keeping recordings, training models, shipping a model.

## Why a sidecar
Speaker models are large native runtimes (ONNX Runtime and the like) with their own threads,
memory and failure modes. Shruti's hub must keep running whatever they do. So:

- **No model runtime inside the hub.** The hub links `kantha-core` (pure Rust, no dependency) and
  `kantha-client` (std only). The models run in `kantha-sidecar`, a process of its own.
- **Crash isolation.** A crash, abort, hang or leak in a backend ends at the process boundary. The
  client sees `Crashed`, `TimedOut` or `Broken`, replaces the process after a backoff, and the next
  call is served by a fresh sidecar. This is the same pattern as Shruti's native recogniser worker.
- **Supervision.** The client starts the sidecar at once (so its backend loads early), asks an idle
  one whether it is there (`Health`), and restarts with a backoff that doubles from 200 ms to 30 s
  and is forgotten after a minute up. A timed-out job replaces the sidecar at once: a slow clip is
  not a crash.
- **Backpressure, never waiting.** Calls pass through a bounded queue. A full queue answers `Busy`
  at once; a sidecar that is down answers `Unavailable` at once; the sidecar's own queue answers
  `Busy` past its length and `Expired` for a job whose budget ran out while it waited.

```
 hub (Shruti)                                      sidecar process
 ┌───────────────────────────────┐   stdin/stdout  ┌────────────────────────────────┐
 │ kantha-core   merge, attribute, DER │           │ serve loop: ready, health,      │
 │ kantha-client Diarizer ─ Sidecar ───┼──────────►│ bounded queue, budgets          │
 │               supervisor thread     │ kantha-   │ Backend trait                   │
 │               bounded queue         │ proto     │  └ ReferenceBackend (whole-     │
 └───────────────────────────────┘                 │    number DSP), later a model   │
                                                   └────────────────────────────────┘
```

| Crate | Holds | Depends on |
|---|---|---|
| `kantha-core` | turns, evidence, the resolver (precedence, linking, stable numbers), attribution to parts and words, DER and RTTM. No input, output, clock or randomness. | nothing |
| `kantha-proto` | the versioned binary protocol between hub and sidecar | core |
| `kantha-client` | the `Diarizer` trait and the supervised `Sidecar`; `NoDiarizer` | core, proto |
| `kantha-sidecar` | the serve loop, the `Backend` trait, the reference backend, the binary | core, proto |

## The trust boundary
- **The hub trusts nothing the sidecar says.** Every message is checked at the header (magic,
  version, kind, a body within 32 MiB) before its body is read, then against its checksum, then
  field by field. An answer is judged against its job: right number, every turn and match inside
  the clip, every match naming a voice the job carried. Anything else is `Broken`, and the sidecar
  is replaced.
- **The sidecar trusts the hub** (the hub started it), but still bounds what it reads: lengths,
  lists and texts are limited, and a lying count reserves nothing.
- **Voiceprints cross the boundary only per job.** The host owns them: it gets one from `enroll`,
  stores it as it stores any personal data, and passes it with each `diarize` that should look for
  it. The sidecar compares and forgets. A session holds only running sums of anonymous speakers'
  features, bounded (256 sessions, 64 speakers each), dropped at `EndSession` or when evicted.
- **A voiceprint names its backend and version** (`reference-1`). A backend never compares a
  voiceprint of another; after an upgrade the host enrolls again.

## Precedence and merging
The resolver (`kantha-core`) paints the dictation's clock. Every piece of evidence is a span said
to be one speaker key, with an origin and a confidence:

| Origin | Key | Same speaker… |
|---|---|---|
| **Host** (part label) | role | everywhere |
| **Voiceprint** (match) | enrolled id | everywhere |
| **Provider** (recogniser diarization) | label within its scope | within one request |
| **Cluster** (Kantha's sidecar) | label within its session | within one dictation |

1. **Paint.** Each stretch between boundaries goes to the covering piece of highest rank: origin
   first (host > voiceprint > provider > cluster), then confidence, then the canonical order of
   pieces. So every sample has at most one speaker, and overlapping turns are reconciled the same
   way every time. A part with a role gives the role to the speech other evidence found in it, or
   to the whole part when nothing else is known.
   **Overlap**, when the host asks for it (`MergeSettings::keep_overlap`): the stretch also goes
   to the other speakers of every *source* (one origin, and for an anonymous label one scope)
   that agrees with the winner about who it is: the winner's own source, or one with a piece of
   the winner's speaker there (a label linked to the enrolled voice that won). One recogniser
   that hears A and B at once is believed, and still is when a voiceprint names A; two requests
   that disagree about the same samples are not overlap, and the lower one is overruled.
2. **Link.** An anonymous label whose samples were mostly (more than half) won by one named
   speaker becomes that speaker: the provider's "A" under the interviewer's button is the
   interviewer, and stays so in later parts where no button was pressed.
3. **Number.** Each speaker gets a number in order of first appearance. A number once given never
   changes: a link that would join two speakers who already have different numbers keeps them
   apart and is counted as a conflict, never renumbered behind the host's back.
4. **Join** neighbouring turns of one speaker, across a gap of at most `join_gap_samples` in which
   no other speaker spoke.

A call that fails changes nothing. Then turns are put onto Shruti's units: each part gets its turns
and the speaker of most of it; each word the speaker of the turn it overlaps most, in runs of
`(fromWord, toWord, speaker)` (see `docs/shruti-integration.md`).

## Scoring
`der` computes the diarization error rate as the NIST evaluations do: in every stretch, missed,
false alarm and confusion from the counts of reference and hypothesis speakers and the mapped
pairs, summed in whole samples, over the scored reference speech. The mapping is the exact
one-to-one pairing that shares the most samples (dynamic programming over the smaller side's
subsets, bounded at 12 speakers there). Overlapped speech counts every speaker in it, on both
sides: overlapping hypothesis turns score overlapped reference speech, and a hypothesis with one
speaker there misses the other. A collar leaves samples around every reference boundary out;
overlapped reference speech can be skipped (`skip_overlap`). RTTM references are read into
samples with no floating point; the RTTM reader and the protocol decoder are fuzzed (`fuzz/`).

## The reference backend
Light, deterministic and honest; whole numbers throughout, so the same sound gives the same answer
on every machine and `clippy::float_arithmetic` holds even here.

0. Sound at 8, 44.1 or 48 kHz is brought to 16 kHz by a rational resampler in whole numbers: 32
   taps of a Hann-windowed sinc cut at 46 % of the lower rate, the weights of each fractional
   position worked out once (sine by Bhaskara I, π as 355/113) and scaled to add up to exactly
   one. Turns are put back on the clip's own samples (start rounded down, end up).
1. Pre-emphasis, 16 ms frames every 10 ms, Hann window; band powers from 125 Hz to 4 kHz in 20
   mel-like bands by a discrete Fourier transform over sine tables from Bhaskara I's whole-number
   approximation; base-2 logs; cepstral coefficients 1 to 12.
2. Voice detection by raw frame energy against a threshold from the clip (quiet level plus 9 dB,
   capped at loud level less 18 dB, never below about -54 dBFS); gaps under 200 ms bridged, bursts
   under 150 ms dropped.
3. Half-second windows of each voiced stretch, each described by the mean and spread of its cepstra.
4. Average-linkage clustering on the cosine similarity of windows measured from the clip's mean
   voice; a most-speakers figure from the host is kept.
5. A clip's clusters matched to its session's speakers, measured from the session's mean voice.
6. Voiceprints: the mean embedding of an enrollment clip; a turn is matched to the most alike
   enrolled voice of this backend when the cosine reaches the threshold.

Limits, stated openly: one speaker per sample (overlapped speech goes to one of them; the
representation, the resolver and DER all handle overlap, the reference backend does not find
it); speaker changes are placed at window edges, so within about a quarter of a second;
thresholds were chosen on synthesized voices, which are far easier than people in a room; 8, 16,
44.1 and 48 kHz only. The numbers in the README are on synthesized dialogues and say nothing
about real recordings.

## A model backend
Kantha ships no model and fakes none. A model plugs in two ways, neither touching the hub: a Rust
`Backend` in a sidecar binary of its own, or a program of its own in any language behind
`ExternalBackend` (`kantha-sidecar --backend external --program …`), which speaks a small line
protocol: a header line and the clip's samples in, turns (overlapping when the model hears
overlap), per-speaker embeddings and `done` out (`docs/external-backend.md`). The sidecar checks
every line, numbers the program's speaker names per session, and matches embeddings to enrolled
voices of the same model by cosine similarity. A program that misbehaves fails its job, not the
sidecar, and is started again. `kantha-external-example` is a skeleton to copy, and drives the
tests.

## Rules for the code
The code standard is Shruti's (see `CONTRIBUTING.md`): no `unsafe`, no panics, unchecked indexing,
unchecked arithmetic, `as` conversions or floating point outside tests; functions of at most 40
lines; files of at most 450 lines of code; lines of at most 100 columns; every requirement covered
by a test that names it.
