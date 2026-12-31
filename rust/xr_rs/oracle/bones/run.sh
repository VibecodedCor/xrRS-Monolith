#!/bin/sh
# Compares all bones of whole models, calculated in Rust in one call, with the engine's own C++.
#
#     ./run.sh [models per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
MODELS=${1:-600}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -L1 sh -c './bones_rig '"$MODELS"' $0 > gen/out/$0.txt || echo "seed $0: FAILED" | tee -a gen/out/failed'
./bones_rig 20000 "$SEED" threads || echo "two threads: FAILED" | tee -a gen/out/failed
./bones_rig 100000 "$SEED" hiding || echo "bones hidden meanwhile: FAILED" | tee -a gen/out/failed
./bones_rig 50000 "$SEED" callbacks || echo "callbacks changed meanwhile: FAILED" | tee -a gen/out/failed
grep -h "DIFFERS\|comparisons" gen/out/*.txt
[ ! -e gen/out/failed ] && echo "all identical"
