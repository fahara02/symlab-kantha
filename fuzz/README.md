# Fuzz targets

Every decoder and parser that reads bytes from outside has a target here. The folder is a cargo
workspace of its own (excluded from the main one) and is never published.

| Target | What it reads | Checks beyond "no panic" |
|---|---|---|
| `proto_decode` | the sidecar protocol: one message, then a stream; again with the header's length and checksum made right, so bodies are reached | a message that reads writes back to the same bytes |
| `rttm_parse` | RTTM text at any sample rate, for every file or one; each word as decimal seconds | segments are whole, and score no error against themselves |

Run them with a nightly toolchain and [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz):

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
fuzz/run.sh 300                 # every target for 5 minutes
fuzz/run.sh 60 proto_decode     # one target
```

`run.sh` seeds each corpus with a few inputs, keeps the corpora in `fuzz/corpus/`, and puts any
crash in `fuzz/artifacts/<target>/`. To replay one crash:
`cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<file>`.

The last recorded run is in `CHANGELOG.md` (1.0.0).
