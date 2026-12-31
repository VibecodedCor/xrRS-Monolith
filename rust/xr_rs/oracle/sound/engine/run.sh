#!/bin/sh
# Builds the rig and plays random games. Fails if any of them differs.
#     ./run.sh [games] [first seed] [frames per game]
set -e
cd "$(dirname "$0")"
export OUT=${OUT:-/tmp/sound-games}
rm -rf "$OUT"
mkdir -p "$OUT"
[ -n "$BUILT" ] || ./build.sh
games=${1:-300}; first=${2:-1}
seq "$first" $((first + games - 1)) | xargs -P "$(nproc)" -I{} sh game.sh {} "${3:-200}" > "$OUT/result"
grep -v '^same\|^skipped' "$OUT/result" | head -20 || true
same=$(grep -c '^same' "$OUT/result" || true)
echo "$same of $games games the same ($(grep -c early "$OUT/result" || true) ended early by an engine assertion)"
skipped=$(grep -c '^skipped' "$OUT/result" || true)
[ "$skipped" -eq 0 ] || echo "$skipped skipped, because the C++ itself crashed"
# And with sounds at every sample rate, which the C++ did not play, and with other threads that play and ask at the same time. Nothing
# can be compared there.
broken=0
for seed in $(seq "$first" $((first + (games + 9) / 10 - 1))); do
	for how in "" -threads; do
		timeout 60 ./rig "$seed" 200 "$how" > "$OUT/more" 2>&1 || true
		grep -q '^end\|^stopped' "$OUT/more" && ! grep 'inside a sample\|different sample rates' "$OUT/more" || { echo "BROKEN $seed $how"; broken=1; }
	done
done
[ $broken -eq 0 ]
[ $((same + skipped)) -eq "$games" ]
