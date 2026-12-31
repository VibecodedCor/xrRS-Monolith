#!/bin/sh
# Plays scenes in check mode while another thread draws from ::Random: nothing may differ.
#     ./noise.sh <piece> [scenes] [steps per scene]    after build.sh, for pieces whose main file includes stub/noise.h
cd "$(dirname "$0")"
export RIG_NOISE=1
out=$(mktemp -d)
seq "${2:-300}" | xargs -P "$(nproc)" -I{} sh -c "gen/$1/rig {} ${3:-400} -xr_rs_$1_check > /dev/null 2> $out/{} || echo 'scene {} ended early'"
cat "$out"/* | sed -n 's/.*so far \([0-9]*\) the same, \([0-9]*\) DIFFERENT.*/\1 \2/p' |
	awk '{ n++; s += $1; d += $2 } END { printf "with another thread: %d scenes, %d comparisons the same, %d different\n", n, s, d; exit !(s && !d) }'
code=$?
grep -h -A3 -m1 "DIFFERS\|random numbers from" "$out"/* | head -8
rm -rf "$out"
exit $code
