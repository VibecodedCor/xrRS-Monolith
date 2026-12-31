#!/bin/sh
# Compares the Rust cylinder colliders with the C++ that the engine had on random shapes.
#
#     ./run.sh [millions of pairs per seed] [first seed] [seeds]
#
# Seeds run side by side, one per CPU core. Fails if anything differs. Needs g++ and cargo.
set -e
cd "$(dirname "$0")"
COUNT=${1:-50}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) | xargs -P "$(nproc)" -I{} sh -c './cylinder_rig '"$COUNT"' {} > gen/out/{}.txt; true'
grep -h '^!\|DIFFERS' gen/out/*.txt | head -20 || true
awk '/^(smooth|grid|nearly|nasty)/ {n = sprintf("%-8s%-10s", $1, $2); if (!(n in r)) o[++k] = n; r[n] += $3; h[n] += $4; c[n] += $5; all += $3}
	END {printf "%-18s%12s%12s%16s\n", "input", "runs", "touching", "more contacts"
		for (i = 1; i <= k; i++) printf "%s%12d%12d%16d\n", o[i], r[o[i]], h[o[i]], c[o[i]]
		printf "%-18s%12d\n", "total", all}' gen/out/*.txt
grep -h "^directions" gen/out/"$SEED".txt
same=$(grep -lx identical gen/out/*.txt | wc -l)
echo "$same of $SEEDS runs identical"
[ "$same" -eq "$SEEDS" ]
