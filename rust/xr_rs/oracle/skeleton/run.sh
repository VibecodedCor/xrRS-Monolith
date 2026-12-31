#!/bin/sh
# Compares models with bones as Rust has them, behind the thin C++ of today, with the engine's old C++.
#
#     ./run.sh [models per seed] [first seed] [seeds]
set -e
cd "$(dirname "$0")"
MODELS=${1:-3000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -L1 sh -c './skeleton_rig '"$MODELS"' $0 > gen/out/$0.txt || echo "seed $0: FAILED" | tee -a gen/out/failed'
./skeleton_rig 60000 "$SEED" threads || echo "several threads: FAILED" | tee -a gen/out/failed
grep -h "DIFFERS\|comparisons" gen/out/*.txt
[ ! -e gen/out/failed ] && echo "all identical"
