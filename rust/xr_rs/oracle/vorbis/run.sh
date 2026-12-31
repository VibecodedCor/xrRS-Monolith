#!/bin/sh
# Builds the rig and compares many files, on all processors. Fails if any of them differs.
#     ./run.sh [files] [first seed]
set -e
cd "$(dirname "$0")"
[ -n "$BUILT" ] || ./build.sh
files=${1:-2000}; first=${2:-1}; part=50
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
seq "$first" $part $((first + files - 1)) | xargs -P "$(nproc)" -I{} sh -c '"$1" scenes '$part' "$2" > "$3/$2" || true' - "${RIG:-./rig}" {} "$OUT"
cat "$OUT"/* | grep "DIFFERENT:" | head -20 || true
cat "$OUT"/* | grep "files:" | awk '{ files += $1; same += $3; steps += substr($6, 2); samples += $10; bad += $13; none += $15; left += $19; broken += $24 }
	END { printf "%d files: %d the same (%d reads and seeks, %.0f million samples), %d DIFFERENT, %d that neither opens, %d left to the C, %d where the C itself crashed\n",
		files, same, steps, samples, bad, none, left, broken; exit bad != 0 || same == 0 }'
