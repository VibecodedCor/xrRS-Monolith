#!/bin/sh
# Prints a folder src with the engine's original C++ for files, configs and XML. It is not in the engine any more (see
# ../../plan/files_in_rust_only.md), so it comes out of the history, once. ORIGINAL: another commit.
#     OLD=$(../common/original.sh)
set -e
BASE=${ORIGINAL:-6cfb80e6eea544e48147b42dfd4eade38916cc68}
TOP=$(git rev-parse --show-toplevel)
OUT=$TOP/rust/xr_rs/target/original/$BASE
if [ ! -d "$OUT/src" ]; then
	git -C "$TOP" cat-file -e "$BASE^{commit}" 2> /dev/null || git -C "$TOP" fetch -q --depth 1 origin "$BASE" >&2
	mkdir -p "$OUT.$$"
	git -C "$TOP" archive "$BASE" src/xrCore src/xrXMLParser src/xrCDB/xr_rs_check.h | tar -x -C "$OUT.$$"
	mv "$OUT.$$/src" "$OUT.src$$"
	mkdir -p "$OUT"
	mv "$OUT.src$$" "$OUT/src" 2> /dev/null || true # another rig was faster
	rmdir "$OUT.$$"
fi
echo "$OUT/src"
