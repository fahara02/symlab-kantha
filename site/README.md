# Somebody Spoke in the Dark: the Kantha lab

The demo page of Symlab Kantha, published with the documents on GitHub Pages at
<https://fahara02.github.io/symlab-kantha/>. A radio play for three synthesized voices, *The Clock at Hollow End*,
plays while Kantha works out who spoke when, a part at a time. The visitor enrols actors' audition reels, presses role
buttons, passes in a recogniser's labels, and watches the turns re-resolve and the DER move against the script.

## What runs where

| Piece | Where |
|---|---|
| Voice detection, cepstra, clustering, voiceprints | `kantha-sidecar`'s reference backend, called directly as the sidecar's serve loop calls it, compiled to WebAssembly (`wasm/`). Live in the browser. |
| Precedence, linking, stable speaker numbers | `kantha-core`'s `Resolver`, one per run, one call per part. Live. |
| The speaker of each line | `kantha-core`'s `attribute_words`, with the script's lines as the words. Live. |
| DER | `kantha-core`'s `der`, against the true samples of every line, with a 250 ms collar. Live. |
| The voices | `play/synth.mjs`: espeak-ng, a formant synthesizer, each voice through its own microphone colour by sox. Made once on the build machine; committed as IMA ADPCM (`src/data/*.adpcm`, decoded by the same Rust in the page and on the machine). No person was recorded. |
| The parts | Cut at the script's pauses of 300 ms or more, as a client cuts them at silences (`wasm/src/bin/make-play.rs`). |
| The script's truth | The samples each voice really spoke, known exactly because the voices are synthesized, cut at silences of 200 ms. |
| The recogniser's labels | A stand-in written by rule: it tells the inspector from the women, but hears both women as one. No recogniser ran. |
| Same in, same out | `make-play` runs the play natively on the build machine and records the digest of every answer (`src/data/box.json`); the page's check runs the same runs in WebAssembly and compares. |

The words in the log come from the script; in a real dictation Shruti hears them.

On this play, Kantha's own clustering alone scores a DER of about 22%: it hears the inspector as two people. With the
three reels enrolled it scores 1.5%. Synthesized voices are far easier than people in a room; these numbers say nothing
about real recordings.

## Build

```sh
sh site/play/make.sh     # on the build machine: speak, assemble, encode and check the play into src/data
sh site/build-wasm.sh    # the WebAssembly into site/pkg (Rust, wasm32-unknown-unknown, wasm-bindgen 0.2.130)
node site/build.mjs      # site/_site: the lab, pkg, and the documents under docs/
```

`wasm/` is a crate with a workspace of its own, so its tool chain (wasm-bindgen, serde) stays out of the library's lock
file, which has no dependency at all.

## Test

`sh site/test/container.sh` on the build machine (a `rust:1-bookworm` container with the repository at `/w`) installs
Node 22, Playwright and Chromium under `/w/target/site-test`, builds the WebAssembly and the site, and runs
`test/lab.test.mjs` in headless Chromium. It fails on any console error or any request off the page's own origin, and:

- runs the build machine's two runs in the page and requires the same digests;
- enrols Lark's reel, plays, presses the inspector's button, hears the rest, and requires Kantha to name Miss Lark as
  the voice in the dark and the button to name a speaker;
- checks the page is no wider than a phone, and that the documents render;
- writes screenshots to `/w/target/site-test/shots` and the README's preview to `assets/lab-preview.jpg`.
