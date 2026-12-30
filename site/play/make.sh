#!/bin/sh
# Makes the lab's play on the build machine (a rust:1-bookworm container with the repository at
# /w): speaks every line with espeak-ng, assembles and encodes it, and checks it natively.
#   sh site/play/make.sh
set -e
cd /w
if ! command -v espeak-ng >/dev/null || ! command -v sox >/dev/null; then
  apt-get update -qq >/dev/null && apt-get install -y -qq espeak-ng sox >/dev/null
fi
. site/test/node.sh
rm -rf target/play && node site/play/synth.mjs site/play/script.json target/play
cargo run -q --release --manifest-path site/wasm/Cargo.toml --bin make-play -- \
  site/play/script.json target/play site/src/data
