# Plugging a model in: the external backend

Kantha's reference backend is light and honest, and it has met synthesized voices only. Real
accuracy needs a model: a segmentation model and a speaker embedding model, or a whole
diarization service. Kantha does not ship one and does not fake one. It gives a model team two
ways in, neither of which changes anything on the hub's side:

1. **A program of your own** (this document). The sidecar runs your program and speaks a small
   line protocol with it. Your program can be in any language and use any runtime; it loads its
   model once and answers job after job. Nothing in Kantha is rebuilt.

   ```sh
   kantha-sidecar --backend external --program /opt/model/diarize [--argument A]… \
                  [--verify-threshold 800] [--queue 4]
   ```

2. **A Rust backend in the sidecar**: implement `kantha_sidecar::Backend` and call
   `kantha_sidecar::serve` from a binary of your own. The contract is on the trait.

Either way the hub sees the same protocol (`docs/protocol.md`), the same supervision, budgets
and typed failures, and the same `Diarizer`.

## The program's protocol

The sidecar starts the program with its stdin and stdout piped; its stderr goes where the
sidecar's goes (the hub drops it unless it asks for it). Text lines end with `\n`; numbers are
decimal; a speaker name is 1 to 64 ASCII letters, digits, `-`, `_`, `.` or `:`.

**Start.** The program loads its model, then says once:

```text
ready <name> <version> <sample rate> <enrolls>
```

`<sample rate>` is the only rate it takes, or `0` for any; `<enrolls>` is `1` when it measures
voices for enrollment, else `0`. Its voiceprints are named `<name>-<version>` and are compared
only with voiceprints of the same name and version.

**Jobs.** The sidecar writes a header line, then the clip as 16-bit little-endian mono samples
(as many as the header says), and reads the answer:

| Header | Then | The program answers |
|---|---|---|
| `diarize <session> <rate> <most speakers, 0 unknown> <samples>` | the samples | turn and embedding lines, then `done` |
| `enroll <rate> <samples>` | the samples | a `voiceprint` line, then `done` |
| `end <session>` | nothing | nothing: forget the session |

Answer lines:

```text
turn <start> <end> <speaker> <confidence>    samples from the clip's start; confidence 0..1000
embedding <speaker> <value> <value> …        16-bit whole numbers, 1 to 4096 of them
voiceprint <value> <value> …                 the same, for an enroll job
done
failed <refused | error | too-little-speech> instead of an answer
```

- **Turns** must lie within the clip (`start < end <= samples`). Turns of different speakers
  may overlap: say so when the model hears two people at once. Turns of one speaker should not
  overlap each other.
- **Speaker names** are the program's own and must mean the same speaker in every job of one
  session. Kantha numbers them per session (`s1`, `s2`, … on the hub) in the order the session
  first heard them.
- **Embeddings** are optional. A speaker with one is compared with the job's enrolled voices of
  this model (cosine similarity in thousandths); at or above `--verify-threshold` (800 unless
  set) the speaker is that enrolled voice on every one of its turns. Scale your floats into
  16-bit whole numbers; only the direction counts.
- **Lines** are at most 64 KiB; an answer has at most 100 000 turns.

## What Kantha does with it

- A line that cannot be read, a turn outside the clip, or a program that exits or closes its
  stdout fails the job with an error (the hub sees `DiarizeFailure::Error`), and the program is
  started again for the next job. The program must then say the same `ready` line.
- `failed …` fails the job with that reason and keeps the program.
- The sidecar holds at most 256 sessions (the one used longest ago is forgotten) and 64
  speakers in one session (a job that names more fails).
- No deadline is kept on the program inside the sidecar: the hub keeps one on every job, and a
  sidecar that does not answer in time is killed and replaced, the program with it (its stdin
  closes; it should then exit).
- The program sees sound. Kantha keeps none and logs none; the program must do the same.

## The skeleton

`kantha-external-example` (in `crates/kantha-sidecar/src/bin`, cargo feature
`external-example`) is a complete program in this protocol, small enough to copy. With
`--answers FILE` it answers every diarize job with the file's `turn` and `embedding` lines (the
turns that fit the clip) and every enroll job with the file's `voiceprint` line: that is how the
tests drive it, and a quick way to try Kantha with segments a model wrote beforehand. Without
it, it runs a toy (voiced stretches by energy, named by their zero-crossing rate); replace
`toy_answer` and `toy_voiceprint` with the model.

```sh
cargo build --release -p kantha-sidecar --features external-example
kantha-sidecar --backend external --program target/release/kantha-external-example \
               --argument --answers --argument answers.txt
```

The tests in `crates/kantha-sidecar/tests/external.rs` run exactly this through
`kantha-client` and `kantha-core`, overlapping turns and voice matches included.
