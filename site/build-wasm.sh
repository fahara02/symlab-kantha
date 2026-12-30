#!/bin/sh
# Builds the lab's WebAssembly (site/wasm) into site/pkg with wasm-bindgen, as the Pages workflow
# does. On the build machine: sh site/build-wasm.sh (wasm-bindgen is installed once under
# /w/.cargo/tools); elsewhere set WASM_BINDGEN to a wasm-bindgen 0.2.130.
set -e
cd "$(dirname "$0")/.."
rustup target add wasm32-unknown-unknown >/dev/null 2>&1 || true
BINDGEN="${WASM_BINDGEN:-}"
if [ -z "$BINDGEN" ]; then
  BINDGEN=/w/.cargo/tools/bin/wasm-bindgen
  [ -x "$BINDGEN" ] || cargo install -q --locked --root /w/.cargo/tools wasm-bindgen-cli --version 0.2.130
fi
cargo build -q --release --locked --target wasm32-unknown-unknown --manifest-path site/wasm/Cargo.toml --lib
"$BINDGEN" --target web --no-typescript --out-dir site/pkg --out-name kantha_lab \
  site/wasm/target/wasm32-unknown-unknown/release/kantha_lab.wasm
ls -l site/pkg
