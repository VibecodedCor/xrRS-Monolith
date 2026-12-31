#!/bin/sh
# Compares marks on the level with the C++ that made them before.
#
#     ./run.sh [levels per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
LEVELS=${1:-200}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -L1 sh -c './wallmark_rig '"$LEVELS"' $0 > gen/out/$0.txt || echo "seed $0: FAILED" | tee gen/out/failed'
grep -h "DIFFERS\|comparisons" gen/out/*.txt
[ ! -e gen/out/failed ] && echo "all identical"
