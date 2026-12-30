# Symlab Kantha

Who spoke when, with every turn accounted for. Kantha (কণ্ঠ): the voice.

Kantha is the speaker separation and identification library of the Symlab family. It merges what
is known about who is speaking (the host's labels from buttons, recognised enrolled voices, and
diarization from recognisers or its own clustering) into turns of numbered speakers. It puts those
turns onto a dictation's parts and words, and measures how right they are (DER). The models run in
a supervised sidecar process behind a Rust trait, never inside the hub.

**Status: 1.0.0.** The public API of the four crates and protocol version 1 are stable and
promised under semver ([docs/api-stability.md](docs/api-stability.md)). The reference backend is
honest and deterministic but simple; it takes 8, 16, 44.1 and 48 kHz, finds one speaker per
sample, and has been tested on synthesized voices only. A model plugs in without changing Kantha
([docs/external-backend.md](docs/external-backend.md)).

## Somebody spoke in the dark

<a href="https://fahara02.github.io/symlab-kantha/">
  <img src="assets/lab-preview.jpg" alt="Somebody Spoke in the Dark: a drawing room at night with three silhouettes, and a tape below painted in speaker colours lane by lane" width="100%" />
</a>

**[Try it](https://fahara02.github.io/symlab-kantha/)**: a radio play for three synthesized voices, *The Clock at
Hollow End*. The lights go out and somebody confesses. Kantha listens to the tape a part at a time and paints who
spoke when, live in your browser: the reference backend, the resolver and DER are the real crates, compiled to
WebAssembly. Then:

- **Enrol an actor's audition reel.** Kantha measures a voiceprint and listens for that voice in every part it hears
  next; once the voice is named, its speaker number keeps the name in turns already painted.
- **Press "this is the inspector" while he speaks.** A person's button outranks any model; press the wrong one and the
  score falls.
- **Pass in a recogniser's labels** that take both women for one, and watch a worse source outrank Kantha's own ear.
- **Watch the DER** against the script as the play goes, and compare the browser's answers, byte for byte, with the
  build machine's.

Every voice is espeak-ng, a formant synthesizer; no person was recorded. See [site/README.md](site/README.md) for what
runs where.

## Crates

| Crate | What it is |
|---|---|
| [`kantha-core`](crates/kantha-core) | Pure core: the resolver (host label > voiceprint > provider > own clustering), stable speaker numbers across parts, overlapped speech when asked for, turns onto parts and words, DER with a collar and overlap, RTTM. No dependency. |
| [`kantha-proto`](crates/kantha-proto) | The versioned binary protocol between hub and sidecar over stdio ([docs/protocol.md](docs/protocol.md)). |
| [`kantha-client`](crates/kantha-client) | The `Diarizer` trait and the supervised `Sidecar`: spawn, health checks, restart with backoff, a bounded queue, a deadline on every call, `Unavailable` and `Busy` at once. |
| [`kantha-sidecar`](crates/kantha-sidecar) | The sidecar binary, the `Backend` trait, the reference backend (the default), and `ExternalBackend`, which runs a model in a program of your own. |

## Thirty lines

```rust
use std::time::Duration;
use kantha_client::{DiarizeRequest, Diarizer, Sidecar, SidecarCommand, Supervision};
use kantha_core::{Evidence, MergeSettings, Part, Resolver, ScopedTurns, attribute_parts};

fn speakers(sound: &[i16], parts: &[Part]) -> Option<()> {
    let sidecar = Sidecar::start(SidecarCommand::new("kantha-sidecar", &[]), Supervision::default());
    let mut resolver = Resolver::new(MergeSettings::default()); // one per dictation
    let session = 1; // one per dictation
    for part in parts {
        let start = usize::try_from(part.start).ok()?;
        let end = start + usize::try_from(part.length).ok()?;
        let mut request = DiarizeRequest::new(&sound[start..end], 16_000, session, Duration::from_secs(2));
        request.start = part.start;
        // Any failure means "no turns from Kantha for this part"; nothing waits.
        let clusters = match sidecar.diarize(&request) {
            Ok(found) => vec![ScopedTurns { scope: session, turns: found.turns }],
            Err(_) => Vec::new(),
        };
        let evidence = Evidence::new().with_parts(std::slice::from_ref(part)).with_clusters(&clusters);
        let turns = resolver.resolve(&evidence).ok()?.turns;
        for attributed in attribute_parts(&turns, std::slice::from_ref(part)) {
            let _main_speaker = attributed.speaker; // and attributed.turns, cut to the part
        }
    }
    sidecar.end_session(session);
    Some(())
}
```

## Measured

The reference backend, on synthesized dialogues: pulse-train voices at their own pitch through
moving formant resonators, with known turns (`crates/kantha-sidecar/tests`). Measured with
`cargo test -p kantha-sidecar -- --nocapture` in a `rust:1-bookworm` container.

| Dialogue | DER, no collar | DER, 250 ms collar |
|---|---|---|
| Interview: 2 voices, 10 turns, 28 s, some turns with no pause between | 8 ‰ | 0 ‰ |
| Meeting: 3 voices, 10 turns, 27 s | 23 ‰ | 1 ‰ |
| The interview in two parts, through `kantha-client` and `kantha-core` | — | 0 ‰ |
| Both, recorded (converted) at 8, 44.1 and 48 kHz | 8 ‰ and 23 ‰ | 0 ‰ and 1 ‰ |
| Synthesized natively at 8, 44.1, 48 kHz: the interview | 41, 9, 10 ‰ | 11, 0, 0 ‰ |
| Synthesized natively at 8, 44.1, 48 kHz: the meeting | 207, 123, 55 ‰ | 199, 99, 34 ‰ |

An enrolled voice was matched on all of its 12.8 s in the interview, and on 0.12 s of the other
voice, also when it was enrolled at another rate. Voices synthesized natively at another rate are
other voices to thresholds chosen at 16 kHz; three of them are hard for the reference backend
there (`crates/kantha-sidecar/tests/rates.rs`). The tests hold the backend to looser bounds than these (20 ‰ and 40 ‰ for two voices,
30 ‰ and 60 ‰ for three). **Synthesized voices are far easier than people in a room. These numbers
say nothing about real recordings.** A model backend in the sidecar is the way to real-world
accuracy (see "Deferred" in [CHANGELOG.md](CHANGELOG.md)).

## Guarantees

- **Never in the way.** Every call has a budget; a sidecar that is down answers `Unavailable` at
  once, a full queue `Busy` at once; a crash, hang or broken answer is typed, and the sidecar is
  replaced.
- **Precedence.** Host label > voiceprint match > provider label > own clustering, at every sample.
- **Overlap when asked.** With `MergeSettings::keep_overlap`, two speakers that one source hears at
  once get overlapping turns; DER counts overlapped speech for every speaker, or skips it.
- **Stable numbers.** A speaker's number never changes within a dictation.
- **Same in, same out.** Whole numbers in every decision, the reference backend included; the
  same sound gives the same answer byte for byte (`cargo xtask same` prints the digests).
- **Private.** No sound kept; voiceprints are the host's and pass per call; no sound, voiceprint or
  enrolled id in a `Debug` output or log.

## Documents

- [DESIGN.md](DESIGN.md): why a sidecar, the trust boundary, precedence, the reference backend.
- [docs/api-stability.md](docs/api-stability.md): what 1.0 promises.
- [docs/protocol.md](docs/protocol.md): the bytes between hub and sidecar.
- [docs/external-backend.md](docs/external-backend.md): plugging a model in as a program of your own.
- [docs/shruti-integration.md](docs/shruti-integration.md): how Shruti would call it.
- [docs/requirements.md](docs/requirements.md): the numbered requirements and their tests.
- [CONTRIBUTING.md](CONTRIBUTING.md): the code standard and `cargo xtask check`.
- [fuzz/README.md](fuzz/README.md): fuzz targets for the protocol decoder and the RTTM reader.

## Licence

MIT. See [LICENSE](LICENSE).
