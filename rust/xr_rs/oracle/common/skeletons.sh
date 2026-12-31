#!/bin/sh
# Prints a folder src with the engine as it was when C++ could still move models with bones by itself. That is not in
# the engine any more (see ../../plan/skeleton_takeover.md), so it comes out of the history, once.
#     SRC=$(../common/skeletons.sh)
set -e
BASE=d96e02ba8e8744eafc670fe1ffcac83fc55e9f90
TOP=$(git rev-parse --show-toplevel)
OUT=$TOP/rust/xr_rs/target/original/$BASE
if [ ! -d "$OUT/src" ]; then
	git -C "$TOP" cat-file -e "$BASE^{commit}" 2> /dev/null || git -C "$TOP" fetch -q --depth 1 origin "$BASE" >&2
	mkdir -p "$OUT" "$OUT.$$"
	git -C "$TOP" archive "$BASE" src/xrCore src/xrCDB/xr_rs_check.h src/xrEngine src/Include src/Layers/xrRender | tar -x -C "$OUT.$$"
	mv -T "$OUT.$$/src" "$OUT/src" 2> /dev/null || true # another rig was faster
	rm -rf "$OUT.$$"
fi
echo "$OUT/src"
