#!/bin/sh
# Compares sectors and portals, which are in Rust, with the C++ that the engine had.
#
#     ./run.sh [levels per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
LEVELS=${1:-3000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -I{} sh -c './sector_rig '"$LEVELS"' {} > gen/out/{}.txt || echo "seed {}: FAILED" | tee gen/out/failed'
cat gen/out/[0-9]*.txt
[ ! -e gen/out/failed ] && echo "all identical"
