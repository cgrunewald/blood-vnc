#!/bin/sh
# Builds the npm package to dist/npm and tries it in a new app: scripts/publish-npm.sh 0.1.0
# With --publish it also puts it on npm, under the grunewaldlabs organisation. It asks you to log in if you haven't.
# Needs Blood, wasm-ld, node with npm, git and Chromium.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
# This machine has node in the neighbouring project only.
command -v node >/dev/null || PATH="$root/../blood-state/.tools/node/bin:$PATH"
cd "$root"
exec node scripts/publish-npm.mjs "$@"
