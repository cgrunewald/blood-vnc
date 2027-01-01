#!/bin/bash
# check.sh HARNESS_RUN.SH FILE...  - replays each recording once and compares the hash with the header.
D=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); H=$1; shift; P=${PORT:-15950}; bad=0
for f in "$@"; do
  "$D/target/release/replay" "$f" $P 2>/dev/null & R=$!; sleep 0.4
  o=$(timeout 60 "$H" 127.0.0.1 $P); kill $R; wait $R 2>/dev/null
  want=$(sed -n '2{p;q}' "$f" | grep -aoP '"hash":"\K[0-9a-f]+'); got=$(grep -oP '"hash":"\K[0-9a-f]+' <<<"$o")
  [ "$want" = "$got" ] && s=ok || { s=DIFF; bad=1; }; echo "$s $(basename "$f") $o"
done; exit $bad
