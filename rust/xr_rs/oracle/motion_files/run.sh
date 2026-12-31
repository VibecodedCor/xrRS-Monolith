#!/bin/sh
# Compares the store of motions in Rust, as the engine uses it, with the engine's old C++.
#
#     ./run.sh [scenes per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
SCENES=${1:-20000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -L1 sh -c './motions_rig '"$SCENES"' $0 > gen/out/$0.txt || echo "seed $0: FAILED" | tee -a gen/out/failed'
grep -h "DIFFERS\|comparisons" gen/out/*.txt
./motions_rig threads 300 || echo "threads: FAILED" | tee -a gen/out/failed
[ ! -e gen/out/failed ] && echo "all identical"
