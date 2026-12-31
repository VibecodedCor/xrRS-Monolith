#!/bin/sh
# Compares texture descriptions in Rust, as hooked into the engine, with the engine's own C++.
#
#     ./run.sh [folders per seed] [first seed] [seeds]
#
# BASE=<git commit> takes the C++ from there instead of from the files as they are now.
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
FOLDERS=${1:-4000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -L1 sh -c './texture_rig '"$FOLDERS"' $0 > gen/out/seed-$0.txt || echo "seed $0: FAILED" | tee gen/out/failed'
grep -h "DIFFERS\|comparisons\|DIFFERENT" gen/out/*-*.txt
[ ! -e gen/out/failed ] && echo "all identical"
