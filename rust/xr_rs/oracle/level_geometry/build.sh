#!/bin/sh
# Takes the reading of level.geom from the engine as it was and builds the rig around it.
#   CXX    compiler (default g++)
#   BASE   git commit to take the original C++ from (default: the one before the Rust came in)
set -e
cd "$(dirname "$0")"
BASE=${BASE:-393507fdf}
G=$PWD/gen
rm -rf "$G"
mkdir -p "$G"
git show "$BASE:src/Layers/xrRenderPC_R4/r4_loader.cpp" | sed 's/\r$//' > "$G/loader.txt"
{
	sed -n '/^void CRender::LoadBuffers/,/^}/p' "$G/loader.txt"
	sed -n '/^void CRender::LoadSWIs/,/^}/p' "$G/loader.txt"
} > "$G/plain.inc"
${CXX:-g++} -std=c++17 -O1 -g -w -fpermissive -I. -c -o "$G/main.o" main.cpp
[ -n "$NO_LINK" ] || ./link.sh
