#!/bin/sh
# Builds the rig and compares many films, on all processors. Fails if any of them differs.
#     ./run.sh [films] [first seed]
set -e
cd "$(dirname "$0")"
[ -n "$BUILT" ] || ./build.sh
films=${1:-8000}; first=${2:-1}; part=500
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
seq "$first" $part $((first + films - 1)) | xargs -P "$(nproc)" -I{} sh -c '"$1" '$part' "$2" > "$3/$2" 2> /dev/null || echo "ended with $?" >> "$3/$2"' - "${RIG:-./rig}" {} "$OUT"
cat "$OUT"/* | grep "DIFFERENT:\|ended with" | head -20 || true
cat "$OUT"/* | grep "that both refuse" | awk '{ f += $1; m += $3; p += $5; r += $8; d += $12 } END { printf "%d films, %d moments, %d new pictures, %d that both refuse, %d DIFFERENT\n", f, m, p, r, d; exit d != 0 || f == 0 }'
