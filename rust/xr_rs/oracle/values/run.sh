#!/bin/sh
# Compares what shaders are told by name in Rust with the C++ that was there before.
#
#     ./run.sh [rounds per seed] [first seed] [seeds]
#
# Fails if anything differs.
set -e
cd "$(dirname "$0")"
ROUNDS=${1:-15000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
seq "$SEED" $((SEED + SEEDS - 1)) |
	xargs -P "$(nproc)" -I{} sh -c './values_rig '"$ROUNDS"' {} > gen/out/{}.txt || echo "seed {}: FAILED" | tee gen/out/failed'
grep -h "DIFFERS\|DIFFERENT\|never" gen/out/*.txt
[ ! -e gen/out/failed ] && echo "all identical"
