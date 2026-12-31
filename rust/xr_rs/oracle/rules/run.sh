#!/bin/sh
# Builds the rig of one piece and plays random scenes in every mode. Fails if any of them differs.
#     ./run.sh <piece> [scenes] [first seed] [steps per scene]
# With OLD set as for build.sh, the untouched C++ of that engine plays along.
set -e
cd "$(dirname "$0")"
export PIECE=$1
[ -z "$(python3 prepare.py "$PIECE" original)" ] || export MODES=rust # it has no others
[ -n "$BUILT" ] || ./build.sh "$PIECE"
scenes=${2:-300}; first=${3:-1}
export STEPS=${4:-400} OUT=${OUT:-/tmp/$PIECE-scenes}
rm -rf "$OUT"
mkdir -p "$OUT"
seq "$first" $((first + scenes - 1)) | xargs -P "$(nproc)" -I{} sh scene.sh {} > "$OUT/result"
grep -v '^same\|^crash' "$OUT/result" | head -20 || true
same=$(grep -c '^same' "$OUT/result" || true)
crashes=$(grep -c '^crash' "$OUT/result" || true)
echo "$same of $scenes scenes the same${MODES:+ in: $MODES}"
[ "$crashes" -eq 0 ] || echo "$crashes left out: the original crashes there, see crashes.$PIECE"
if [ -z "$MODES" ]; then
# What the check mode compared, summed over all scenes
cat "$OUT"/*.check | sed -n 's/.*so far \([0-9]*\) the same, \([0-9]*\) DIFFERENT.*/\1 \2/p' |
	awk '{ s += $1; d += $2 } END { printf "check mode: %d comparisons the same, %d different\n", s, d }'
fi
[ $((same + crashes)) -eq "$scenes" ]
