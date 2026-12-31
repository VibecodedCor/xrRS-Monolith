#!/bin/sh
# Compares finding, starting and stopping motions in Rust with the engine's old C++.
#
#     ./run.sh [models per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
MODELS=${1:-10000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -L1 sh -c './play_rig '"$MODELS"' $0 > gen/out/$0.txt || echo "seed $0: FAILED" | tee -a gen/out/failed'
grep -h "DIFFERS\|comparisons" gen/out/*.txt
[ ! -e gen/out/failed ] && echo "all identical"
