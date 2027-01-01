#!/bin/sh
# Builds the npm package in dist/npm and tests it in a new Vite app: scripts/publish-npm.sh 0.1.0
# --publish also releases it under the grunewaldlabs organisation, and asks you to log in to npm if needed.
# Needs Blood, wasm-ld, node with npm, git and Chromium.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
# This machine has node in the neighbouring project only.
command -v node >/dev/null || PATH="$root/../blood-state/.tools/node/bin:$PATH"
cd "$root"
exec node scripts/publish-npm.mjs "$@"
