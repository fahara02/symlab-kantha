# kantha-sidecar

Kantha's sidecar process. It speaks `kantha-proto` on stdin and stdout and hosts a diarization
backend behind the `Backend` trait:

- the reference backend (the default): deterministic whole-number signal work (energy voice
  detection, cepstral voice statistics, average-linkage clustering, voiceprints by cosine
  similarity) at 8, 16, 44.1 or 48 kHz, one speaker per sample;
- `ExternalBackend`: a model in a program of your own, in any language, behind a small line
  protocol (`kantha-sidecar --backend external --program <path>`), overlapping turns and
  embeddings included.

See the repository's `DESIGN.md`, `docs/protocol.md` and `docs/external-backend.md`.
