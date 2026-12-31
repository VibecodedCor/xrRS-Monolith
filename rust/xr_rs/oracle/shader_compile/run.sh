#!/bin/sh
# Compares the compiling of shaders in Rust, as hooked into the engine, with the engine's own C++.
#
#     ./run.sh [rounds per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
ROUNDS=${1:-60000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -I{} sh -c './shader_compile_rig '"$ROUNDS"' {} > gen/out/{}.txt || echo "seed {}: FAILED" | tee gen/out/failed'
grep -h "DIFFERS\|compared" gen/out/*.txt
[ ! -e gen/out/failed ] && echo "all identical"
