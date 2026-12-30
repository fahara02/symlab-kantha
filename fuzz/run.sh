#!/bin/sh
# Runs every fuzz target for a bounded time, each from a small seed corpus. Needs a nightly
# toolchain and cargo-fuzz.
#
#   fuzz/run.sh [seconds per target] [target ...]
#
# Corpora grow in fuzz/corpus/<target> and are kept between runs; crashes land in
# fuzz/artifacts/<target>. Prints a line per target.
set -eu

seconds=${1:-300}
[ $# -gt 0 ] && shift
here=$(cd "$(dirname "$0")" && pwd)
corpus=$here/corpus
artifacts=$here/artifacts
host=$(rustc +nightly -vV | sed -n 's/^host: //p')
all="proto_decode rttm_parse"
targets=${*:-$all}

# Seeds: a health check (its checksum made right by the target), and RTTM lines.
seeds() {
    for name in $all; do mkdir -p "$corpus/$name"; done
    printf 'KN\001\002\010\000\000\000\000\000\000\000\000\000\000\000\007\000\000\000\000\000\000\000' \
        > "$corpus/proto_decode/health"
    printf 'KN\001\012\000\000\000\000\045\043\042\204\344\234\362\313' > "$corpus/proto_decode/stop"
    printf '\003\000SPEAKER meeting 1 0.50 1.25 <NA> <NA> alice <NA> <NA>\nSPEAKER meeting 1 1.5 2 <NA> <NA> bob <NA> <NA>\n' \
        > "$corpus/rttm_parse/two"
    printf '\002\001;; comment\nSPKR-INFO meeting 1 <NA> <NA> <NA> unknown alice <NA> <NA>\nSPEAKER other 1 9 1 <NA> <NA> carol <NA> <NA>\n' \
        > "$corpus/rttm_parse/mixed"
}

run() {
    name=$1
    mkdir -p "$artifacts/$name"
    if cargo +nightly fuzz run --target "$host" -O "$name" "$corpus/$name" -- \
        -max_total_time="$seconds" -rss_limit_mb=900 -timeout=20 -print_final_stats=1 \
        -artifact_prefix="$artifacts/$name/" > "$artifacts/$name.log" 2>&1; then
        result=ok
    else
        result=CRASH
    fi
    runs=$(sed -n 's/^stat::number_of_executed_units: *//p' "$artifacts/$name.log" | tail -1)
    echo "$name: $result, ${runs:-?} runs in ${seconds}s, corpus $(ls "$corpus/$name" | wc -l)"
}

cd "$here"
seeds
cargo +nightly fuzz build --target "$host" -O >/dev/null
for name in $targets; do
    run "$name"
done
