#!/bin/bash
# run-rivals.sh [recording names...]  - medians of every rival over the benchmark corpus -> bench/results/rivals.json
# RUNS=7 measured runs after one warm-up. OUT=path changes the output file. NODE=path chooses node.
set -eu
B=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); N=${NODE:-/home/calvin/projects/blood-state/.tools/node/bin/node}
[ -x "$B/replay/target/release/replay" ] || cargo build --release --manifest-path "$B/replay/Cargo.toml"
for l in libvncclient tigervnc; do [ -x "$B/rivals/$l/harness" ] || "$B/rivals/$l/build.sh" >/dev/null; done
exec "$N" "$B/rivals/run-rivals.mjs" "$@"
