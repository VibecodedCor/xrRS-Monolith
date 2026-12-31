#!/bin/sh
# Compares volumes of fog in Rust, as the engine calls it, with the C++ from before.
#
#     ./run.sh [levels per seed] [first seed] [seeds]
set -e
cd "$(dirname "$0")"
LEVELS=${1:-300}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -I{} sh -c './fog_volume_rig '"$LEVELS"' {} > gen/out/{}.txt || echo "seed {}: FAILED" | tee gen/out/failed'
cat gen/out/[0-9]*.txt
[ ! -e gen/out/failed ] && echo "all identical"
