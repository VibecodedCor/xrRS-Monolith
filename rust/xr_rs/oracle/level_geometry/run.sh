#!/bin/sh
# Compares how the geometry of a level is read in Rust with the engine's own C++.
#
#     ./run.sh [rounds per seed] [first seed] [seeds]
#
# BASE=<git commit> takes the C++ from there. Fails if anything differs.
set -e
cd "$(dirname "$0")"
ROUNDS=${1:-20000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
for s in $(seq "$SEED" $((SEED + SEEDS - 1))); do ./level_geometry_rig "$ROUNDS" "$s"; done
echo "all identical"
