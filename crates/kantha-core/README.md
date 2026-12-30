# kantha-core

Kantha's pure core: speaker turns, merging diarization from recognisers, voiceprint matches and
host labels onto a dictation's parts with fixed precedence, stable speaker numbers across parts,
overlapped speech when the host asks for it, and the diarization error rate (DER) with a collar
and overlap. No input, output, clock or dependency. See the crate docs and the repository's
`DESIGN.md`.
