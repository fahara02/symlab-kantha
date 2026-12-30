# Requirements of Kantha

Numbered and testable. Every requirement is covered by at least one test that carries its id in a
`// covers:` comment; `cargo xtask check` fails when one has none, and `cargo xtask trace` prints the
table from requirement to test.

## Core: merging and alignment (`kantha-core`)

| Id | Requirement |
|---|---|
| REQ-KANTHA-001 | Evidence with an empty, backwards or overflowing range (a turn, a match, a labelled part) is left out and counted in `Resolution::dropped`; no evidence of any content makes the resolver panic, and with overlap off (the default) its turns never overlap. |
| REQ-KANTHA-002 | With overlap off, overlapping evidence is reconciled: every sample has at most one speaker. Where pieces overlap, the higher origin wins, then the higher confidence (absent counts as 0), then the earlier piece in the canonical order. |
| REQ-KANTHA-003 | Precedence: a host label wins over a voiceprint match, which wins over a provider's label, which wins over Kantha's own clustering. |
| REQ-KANTHA-004 | A part with a host role gives that role to the speech other evidence found in it; with no other evidence, the whole part is one turn of the role. |
| REQ-KANTHA-005 | Speaker numbers start at 1 and follow first appearance along the clock; a number given to a role, an enrolled voice or a diarizer label is never changed by a later call of the same resolver. |
| REQ-KANTHA-006 | An anonymous label is linked to a named speaker (a role or an enrolled voice) when that speaker won more than half of the label's samples in a call; afterwards the label means that speaker in every call. Less than half links nothing. |
| REQ-KANTHA-007 | A provider's labels mean the same speaker only within their scope: the same label in two scopes is two speakers unless evidence links them. |
| REQ-KANTHA-008 | Turns are attributed to parts by sample range: each part gets the turns within it, cut to its samples, and the speaker of most of its samples (ties to the lower number), or none. |
| REQ-KANTHA-009 | Words are attributed by sample range: each word to the turn it overlaps most (ties to the earlier), a word no turn overlaps to the part's speaker; words of one speaker in a row are one run `(fromWord, toWord, speaker)`. |
| REQ-KANTHA-010 | Turns of one speaker with at most `join_gap_samples` between them are joined; the joined turn's confidence is the sample-weighted mean of the known confidences. |
| REQ-KANTHA-017 | Same in, same out: the order evidence is handed in does not change the result, and evidence handed in twice counts once. |
| REQ-KANTHA-018 | A call that fails (too much evidence, too many speakers) changes nothing: the resolver's speakers are as before it. |
| REQ-KANTHA-019 | With `keep_overlap`, where one source (one diarizer scope, the voice matches, or the host's labels) says two or more speakers at once, each gets a turn over the shared samples; a source that disagrees with the winner is overruled as without overlap, and a source that agrees with it about the winner (a label linked to an enrolled voice) keeps its other speakers. One speaker is never in two turns at once, and a turn joins across a gap only when no other speaker spoke in it. |

## Core: scoring (`kantha-core`)

| Id | Requirement |
|---|---|
| REQ-KANTHA-011 | DER is `(missed + false alarm + confusion) / scored reference speech`, counted in whole samples, with the one-to-one speaker mapping that shares the most scored samples (not a greedy one). |
| REQ-KANTHA-012 | A collar leaves `collar_samples` on each side of every reference boundary out of scoring, for every kind of error. |
| REQ-KANTHA-013 | Overlapped speech counts each speaker on both sides: a hypothesis that has both speakers of overlapped reference speech makes no error there, and one that has one of them misses the other. With `skip_overlap` overlapped reference speech is left out. |
| REQ-KANTHA-014 | With no reference speech the rate is 0 when the hypothesis has none and absent otherwise; rates are rounded once, half up, to thousandths; scores add up for a corpus. |
| REQ-KANTHA-015 | RTTM `SPEAKER` lines are read into segments in samples with no floating point (decimal seconds rounded half up to a sample); a line that cannot be read is refused with its number and the reason. |
| REQ-KANTHA-016 | Voiceprint similarity is the cosine in thousandths, in whole numbers; vectors of different lengths, empty ones, or one with no direction have none. |

## Protocol (`kantha-proto`)

| Id | Requirement |
|---|---|
| REQ-KANTHA-020 | Every message round-trips through bytes and through a stream; version 1 is pinned by golden bytes. |
| REQ-KANTHA-021 | Bytes that are not a message (magic, version, kind, checksum, a short or long body, a field out of range, a count larger than its body) are typed errors; a header announcing a body over the limit is refused before the body is read, and a count larger than its body reserves nothing. |
| REQ-KANTHA-022 | `Debug` of messages, requests and voiceprints shows lengths, never samples, voiceprint values or enrolled ids. |

## Client (`kantha-client`)

| Id | Requirement |
|---|---|
| REQ-KANTHA-030 | A `Diarizer` keeps its contract: an empty clip is refused before any process; a call returns within its budget and `DEADLINE_SLACK`; turns come back inside the clip on the dictation's clock. |
| REQ-KANTHA-031 | A sidecar that crashes during a job answers `Crashed`; a new sidecar is started after the backoff and serves the next call. |
| REQ-KANTHA-032 | A sidecar that does not answer within the budget answers `TimedOut` within the budget and the slack, and is replaced at once. |
| REQ-KANTHA-033 | A sidecar that answers what is not an answer (garbage, another job's number, turns outside the clip) answers `Broken` and is replaced. |
| REQ-KANTHA-034 | While the sidecar is down or waiting out the backoff, calls answer `Unavailable` at once, without waiting. |
| REQ-KANTHA-035 | Calls beyond the bounded queue answer `Busy` at once; the calls in the queue are served. A sidecar that says it is busy gives `Busy` too. |
| REQ-KANTHA-036 | The backoff doubles from `backoff_first` up to `backoff_max`, and starts again from `backoff_first` after a sidecar stayed up for `stable_after`. |
| REQ-KANTHA-037 | An idle sidecar that misses a health check is replaced. |
| REQ-KANTHA-038 | An answer is judged against its job: turns and matches inside the clip, matches naming a voice the job carried; turns come back on the dictation's clock with labels `s<n>`. |
| REQ-KANTHA-039 | `NoDiarizer`, the diarizer of a host without Kantha, keeps the contract by answering `Unavailable`. |

## Sidecar (`kantha-sidecar`)

| Id | Requirement |
|---|---|
| REQ-KANTHA-040 | The sidecar says ready with its backend, version, abilities and sample rate (0 when it takes several), and answers health checks while a job runs. |
| REQ-KANTHA-041 | Past its queue the sidecar answers `Busy` at once, every job is answered exactly once, and a job whose budget ran out while it waited is answered `Expired` without running. |
| REQ-KANTHA-042 | The reference backend's voice detection finds each turn of synthesized speech within 100 ms at each end, and finds nothing in near silence. |
| REQ-KANTHA-043 | On synthesized dialogues the reference backend stays within its DER bounds: two speakers at most 20‰ with a 250 ms collar and 40‰ without; three speakers at most 30‰ and 60‰; a most-speakers figure from the host is kept. |
| REQ-KANTHA-044 | Same in, same out: the same sound gives the same turns, matches and voiceprints, byte for byte, from fresh backends and from one that served other sessions. |
| REQ-KANTHA-045 | An enrolled voice is matched on at least 80 % of its speech and on at most 5 % (of its own length) of other voices' speech; a voiceprint of another backend never matches; a clip with too little speech cannot be enrolled. |
| REQ-KANTHA-046 | A speaker keeps its label across clips of one session; a new session starts its labels again; ended sessions are forgotten. |
| REQ-KANTHA-047 | The reference backend refuses empty clips, clips longer than five minutes, and sample rates other than 8, 16, 44.1 and 48 kHz. |
| REQ-KANTHA-048 | Another backend plugs into the serve loop through the `Backend` trait with no other change. |
| REQ-KANTHA-049 | Sound through `kantha-client` and `kantha-core` becomes turns of stable numbered speakers across parts, within 30‰ DER with a 250 ms collar, and the real sidecar keeps the `Diarizer` contract. |
| REQ-KANTHA-050 | The reference backend's resampler brings 8, 44.1 and 48 kHz to 16 kHz in whole numbers: the weights of every position add up to one, a steady level and a 1 kHz tone come through (within 3 %), a 12 kHz tone is dropped (below 2 %), and the same sound gives the same samples. |
| REQ-KANTHA-051 | The same synthesized dialogues recorded (converted) at 8, 44.1 and 48 kHz keep the reference backend's 16 kHz DER bounds (two speakers 20‰ with a 250 ms collar and 40‰ without; three 30‰ and 60‰); two voices synthesized at each rate stay within 20‰ and 50‰; turns lie within the clip on the clip's own samples, the same twice; a voice enrolled at one rate is recognised at another (80 % of its speech, at most 5 % of another's). |
| REQ-KANTHA-052 | A model plugs in as an external program with no change to Kantha: the sidecar runs it, checks every line it says, numbers its speaker names per session, matches its speakers' embeddings to enrolled voices of its own model, passes its overlapping turns to the hub, and fails a job (not the sidecar) when the program says what is not an answer, starting it again for the next. |
| REQ-KANTHA-053 | The sidecar's ready says only the abilities its backend has: a backend that does not enroll or identify is not said to. |

## Robustness

| Id | Requirement |
|---|---|
| REQ-KANTHA-060 | A seeded property test: random evidence of every kind (empty, backwards and overflowing spans included) with random settings, over several calls of one dictation, never makes the resolver fail or panic; the same evidence in any order gives the same resolutions; turns are ordered, non-empty, within the evidence, never overlapping without `keep_overlap` and never one speaker twice at once; numbers are 1, 2, 3, … and a known speaker's number, role and enrolled voice never change. |
