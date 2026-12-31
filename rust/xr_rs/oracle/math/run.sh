#!/bin/sh
# Compares the Rust maths with the engine's own headers on random input.
#
#     ./run.sh [cases per function] [first seed] [seeds]
#
# Seeds run side by side, one per CPU core. Fails if anything differs. Needs g++ and cargo.
set -e
cd "$(dirname "$0")"
COUNT=${1:-200000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) | xargs -P "$(nproc)" -I{} sh -c './math_rig '"$COUNT"' {} > gen/out/{}.txt || echo "seed {} failed"'
grep -h DIFFERS gen/out/*.txt | sort | uniq -c | sort -rn | head -40 || true
tail -qn 1 gen/out/*.txt
[ "$(grep -l '^identical' gen/out/*.txt | wc -l)" -eq "$SEEDS" ]
