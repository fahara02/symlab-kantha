# Contributing

Thanks for improving Symlab Kantha. Use Rust 1.85 or newer (edition 2024), with `clippy` and
`rustfmt`:

```sh
cargo xtask check
```

`cargo xtask check` runs everything, in this order, and stops at the first group that fails:

| Group | What it checks |
|---|---|
| format | `cargo fmt --all -- --check`, as `rustfmt.toml` says (100 columns) |
| clippy | `cargo clippy --workspace --all-targets -- -D warnings`: every warning is an error |
| tests | `cargo test --workspace`: unit tests, the protocol's golden bytes, supervision with a fake sidecar, the reference backend on synthesized voices |
| own source checks | file size, line width, module names, layers, recursion, deviations, requirement trace |

CI runs the same command on Linux and Windows, and `cargo xtask same` on both. A rule counts only
when a check enforces it; if you add a rule, add its check to `xtask/`.

Two more tasks:

- `cargo xtask trace` prints which tests cover which requirement of `docs/requirements.md`.
- `cargo xtask same` runs the same-in-same-out test of the reference backend and prints its
  digests, to compare across machines.

The protocol's bytes are pinned by golden bytes in `crates/kantha-proto/tests/protocol.rs`. A change
that moves them is a new protocol version (see `docs/protocol.md`) and a line in `CHANGELOG.md`.

## Contents

1. [The code standard](#the-code-standard)
2. [Layers](#layers)
3. [Dependency injection](#dependency-injection)
4. [Determinism](#determinism)
5. [Tests as evidence](#tests-as-evidence)
6. [Deviations](#deviations)
7. [Commits](#commits)

## The code standard

Kantha keeps Shruti's code standard. The limits are about how easily a newcomer can read the code:

| Rule | Limit | Checked by |
|---|---|---|
| Function | 40 lines | clippy `too_many_lines` |
| File | 450 lines of code before its unit tests; blank and comment lines not counted. One idea, named after it | xtask, file size |
| Complexity | 8 | clippy `cognitive_complexity` |
| Nesting | 3 | clippy `excessive_nesting`, set to 5 (clippy counts the `impl` block and the function body) |
| Parameters | 4; more become a named struct | clippy `too_many_arguments` |
| Line width | 100 columns, in every Rust file | rustfmt and xtask, line width |
| Names | full words; no module called `utils`, `helpers`, `common` or `manager` | xtask, names |
| Public items | documented | `missing_docs`, an error under `-D warnings` |

**No panics.** In library code `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`,
`unreachable!`, unchecked indexing, unchecked arithmetic, `as` conversions and floating-point
arithmetic are denied. Tests may use them, with an `#![allow(...)]` at the top of the file.

**No floating point, even in signal work.** The reference backend computes its spectra, logarithms,
cosines and pitch in whole numbers (sine tables from Bhaskara I's approximation, Q15 and Q8 fixed
point), so the same sound gives the same answer on every machine. A backend that needs floating
point (a model runtime) adds a deviation for its edge only.

**No `unsafe`.** Every crate forbids it.

**Every result is used.** `unused_must_use` is an error, and `let _ =` on a `Result` is refused.
Bind a value you really do not need to a named `_reason`.

**Order in a file.** A header comment saying what the file is for; imports; the types the main
export needs; the main exports; private functions in the order they are first used.

**Public API.** Each crate's `lib.rs` is the table of contents of its public API. Changing what it
exports needs a version step and a line in `CHANGELOG.md`.

**Sizes and names.** Sizes are explicit (`u32`, `u64`, `i16`); `usize` is for indexing. Samples are
`u64` on a dictation's clock; confidence and similarity are thousandths. Names carry their unit:
`join_gap_samples`, `budget_ms`, `collar_samples`.

**Few dependencies.** None: every crate uses only `std` and the workspace's own crates. A new one
needs a reason here, a licence that `deny.toml` allows and a fixed version.

## Layers

Crates are the big layers: `kantha-core` (needs nothing), `kantha-proto` (core), `kantha-client`
and `kantha-sidecar` (core and proto). Inside `kantha-core` the top-level folders of `src/` are
layers, lowest first:

```text
merge/   evidence into turns: pieces, painting, linking, numbering, attribution
score/   DER, the speaker mapping, RTTM
model/   turns, evidence, parts, voiceprints
base/    spans, units, labels, similarity: needs nothing
```

A file may use `crate::<layer>` only for its own layer or a lower one. `cargo xtask check` enforces
it.

## Dependency injection

`kantha-core` holds no traits and no implementations: evidence in, turns out. Around it:

- What touches the world is a small trait defined by the layer that needs it: `Diarizer` in the
  client (what the hub calls), `Backend` in the sidecar (what the serve loop calls).
- Implementations are passed in. No global state. Only the programs (`kantha-sidecar`,
  `kantha-fake-sidecar`) read arguments.
- Each trait has a contract written on it; `Diarizer` has a contract suite
  (`kantha_client::contract::check`) any implementation can run.

## Determinism

- The core has no clock, randomness, thread, environment, input or output.
- No iteration over unordered maps: `BTreeMap` and `BTreeSet`.
- Decisions use whole numbers. Ties have a written rule, in the comment where they are decided.
- The reference backend is deterministic too: the same sound gives the same answer byte for byte.

## Tests as evidence

- **Trace.** Every requirement in `docs/requirements.md` (`REQ-KANTHA-…`) is covered by at least
  one test that names it in a comment right above it:

  ```rust
  // covers: REQ-KANTHA-003
  #[test]
  fn host_label_beats_voiceprint_beats_provider_beats_cluster() { … }
  ```

  The check fails when a requirement has no test, or a test names an id that is not listed.
- **Synthesized sound only.** Tests never use recordings of people. Voices are synthesized
  (`crates/kantha-sidecar/tests/support`): pitch, formants and turns are known exactly.
- **Bounds, not hopes.** DER bounds in the tests are the promise; the README publishes what was
  measured, with how.
- **Every fixed fault leaves a test** that fails without the fix.

## Deviations

A deviation is a numbered, reviewed exception to one rule of this standard, listed in
`docs/deviations.md`. `cargo xtask check` requires every `#[allow(...)]` in library code to carry
its `DEV-nnn` tag, every tag to be listed, and every listed deviation to be used. Kantha 0.1 has
none.

## Commits

- One author per commit. No co-author lines.
- Small steps, each one tested: `cargo xtask check` passes before every commit.
- Add user-visible changes to `CHANGELOG.md`.
