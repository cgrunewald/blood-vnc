#!/bin/bash
# Compiles the core to bv.wasm. Needs Blood 0.0.25 and wasm-ld (LLVM's lld).
set -eu
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
export PATH="$PATH:$HOME/.blood/bin"
"${BLOOD_BIN:-blood}" build bv.root --release --target wasm32-unknown-unknown --emit cdylib -o packages/web/bv.wasm
