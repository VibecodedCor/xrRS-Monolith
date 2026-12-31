#!/bin/sh
# Compares the Rust animation with the engine's old C++.
#
#     ./run.sh [models per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
MODELS=${1:-2000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -L1 sh -c './anim_rig '"$MODELS"' $0 > gen/out/$0.txt || echo "seed $0: FAILED" | tee -a gen/out/failed'
grep -h "DIFFERS\|comparisons" gen/out/*.txt
[ ! -e gen/out/failed ] && echo "all identical"
