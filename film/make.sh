#!/bin/sh
# Rebuilds the film: film/make.sh <bloodshot checkout> [words|render]
# The checkout must have been set up (./scripts/bloodshot setup; see its docs/setup.md). The film was made with c3a7d1a.
# It also needs ffmpeg, Chromium, PLAYWRIGHT (the folder of playwright-core), kitty, Python with GTK 3, built copies of bvnc,
# bvnc-serve and the snapshot example, and TOOLS (see shots/terminal.mjs). NODE names another node.
# First blood-vnc is recorded, in a browser, in kitty and sharing a window; `words` keeps that recording. Then Bloodshot puts words and
# sound to it, in PARTS (8) at a time. Writes film/blood-vnc-master.mp4, and blood-vnc.mp4, a smaller copy for the web.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd); shot=$(cd "$1" && pwd); what=${2:-render}; parts=${PARTS:-8}; node=${NODE:-node}
export FONTS="$shot/assets/fonts"
for w in 500 700; do
  [ -f "$FONTS/fredoka-$w.ttf" ] || curl -fsSL -o "$FONTS/fredoka-$w.ttf" "https://cdn.jsdelivr.net/fontsource/fonts/fredoka@latest/latin-$w-normal.ttf"
done
mkdir -p "$shot/src/examples/flagship/blood_vnc" "$shot/target"
cp "$here/blood_vnc/main.blood" "$shot/src/examples/flagship/blood_vnc/"
dir=$(mktemp -d); trap 'rm -r "$dir"' EXIT
if [ "$what" != words ]; then
  "$node" "$here/shots/terminal.mjs" "$dir/terminal" 480 & one=$!
  "$node" "$here/shots/window.mjs" "$dir/window" 480 & two=$!
  wait $one; wait $two
  "$node" "$here/shots/record.mjs" "$shot/target/blood_vnc_shots.mp4" "$dir"
fi
cd "$shot"
./scripts/bloodshot build blood_vnc
./target/blood_vnc --lint
k=1; jobs=
while [ $k -le "$parts" ]; do
  ./target/blood_vnc --render "$dir/$k.mp4" --backend ffmpeg --chunk "$k/$parts" --no-verify >"$dir/$k.log" 2>&1 & jobs="$jobs $!"
  echo "file '$k.mp4'" >>"$dir/list.txt"; k=$((k + 1))
done
for j in $jobs; do wait "$j" || { tail -n 5 "$dir"/*.log >&2; exit 1; }; done
./target/blood_vnc --audio-out "$dir/sound.wav"
ffmpeg -v error -y -f concat -i "$dir/list.txt" -i "$dir/sound.wav" -map 0:v -map 1:a -c:v copy -c:a aac -b:a 256k "$here/blood-vnc-master.mp4"
ffmpeg -v error -y -i "$here/blood-vnc-master.mp4" -c:v libx264 -preset slow -crf 23 -maxrate 3M -bufsize 6M -pix_fmt yuv420p -c:a aac -b:a 160k -movflags +faststart "$here/blood-vnc.mp4"
