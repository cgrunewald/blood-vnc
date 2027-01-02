#!/bin/sh
# Builds the website to site/dist: the live demo and the film. Needs packages/web/bv.wasm and film/blood-vnc.mp4.
# site/hemo.wasm is built from site/hemo when Blood is there.
# With --publish it also goes to the gh-pages branch, which GitHub Pages serves at https://cgrunewald.github.io/blood-vnc/.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out="$root/site/dist"; cd "$root"
PATH="$PATH:$HOME/.blood/bin"
if command -v blood >/dev/null; then blood build bl_req.root --release --target wasm32-unknown-unknown --emit cdylib -o site/hemo.wasm; fi
for f in packages/web/bv.wasm site/hemo.wasm film/blood-vnc.mp4 site/film.png site/window.png; do [ -f "$f" ] || { echo "$f is missing" >&2; exit 1; }; done
rm -rf "$out"; mkdir -p "$out"
cp packages/web/rfb.js packages/web/jpeg-worker.js packages/web/bv.wasm "$out/"
cp site/index.html site/server.js site/desktop.js site/hemo.js site/hemo.wasm site/film.png site/window.png film/blood-vnc.mp4 LICENSE THIRD-PARTY-NOTICES.md "$out/"
cp -r site/fonts "$out/fonts"
touch "$out/.nojekyll"
[ "${1:-}" = --publish ] || exit 0
# One commit without a past, so that old builds don't pile up in the repository.
index=$(mktemp -u)
export GIT_INDEX_FILE="$index"
git --work-tree="$out" add -A -f .
commit=$(git commit-tree "$(git write-tree)" -m "The website, built from $(git rev-parse --short HEAD)")
rm -f "$index"
git push --force origin "$commit:refs/heads/gh-pages"
