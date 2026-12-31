#!/bin/sh
# Builds the sound engine with g++, twice: `plain` is the original C++ alone, from the commit in BASE and with the
# libvorbis of the repository. `rig` is what the game gets now, with the Rust linked in.
#   SRC        engine source for `rig` (default: the last one that has the C++ face of the Rust, FACE)
#   CRATE      xr_rs folder to link (default this one; mistakes.sh points it at damaged copies)
#   ONLY_RIG=1 keeps `plain`, the library and the sounds as they are
set -e
cd "$(dirname "$0")"
BASE=8b49064a # the last one before the C++ was deleted, piece by piece
FACE=abcd1cc87
G=$PWD/gen
REAL=$(cd ../../../../../src && pwd)
SDK=$(bash ../../xiph.sh)
[ -d "$G/base" ] && [ -x plain ] && [ -d pool ] || ONLY_RIG=
if [ -z "$ONLY_RIG" ]; then
	rm -rf "$G" pool
	mkdir -p "$G/base" "$G/plain" "$G/vorbis"
	git -C "$REAL" archive "$BASE" xrSound xrCore xrCDB xrEngine/xrLevel.h xrEngine/cl_intersect.h xrServerEntities/ai_sounds.h |
		tar -x -C "$G/base"
	python3 prepare.py "$G/base" "$G/plain"
	python3 ../../vorbis/prepare.py "$SDK" "$G/vorbis"
fi
if [ -z "$SRC" ]; then
	SRC=$G/face
	rm -rf "$SRC"
	mkdir -p "$SRC"
	git -C "$REAL" archive "$FACE" xrSound xrCore xrCDB xrEngine/xrLevel.h xrEngine/cl_intersect.h xrEngine/pure.h xrEngine/XR_IOConsole.h xrServerEntities/ai_sounds.h |
		tar -x -C "$SRC"
fi
rm -rf "$G/rig"
mkdir -p "$G/rig"
python3 prepare.py "$SRC" "$G/rig"

# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build.
MATH="-O2 -g -w -fno-strict-aliasing -ffp-contract=off -msse2 -mfpmath=sse $SAN"
export CC="gcc -std=c99 -DHAVE_ALLOCA_H $MATH -I$G/vorbis/inc -I$G/vorbis/lib"
export CXX="${CXX:-g++} -std=c++17 $MATH -fpermissive -DM_VISUAL -DAL_LIBTYPE_STATIC -DNDEBUG"
export AL="$REAL/3rd party/OpenAL-new/include"
{
	[ -n "$ONLY_RIG" ] || for f in "$G"/vorbis/lib/*.c "$G"/vorbis/ogg/*.c; do echo "$f|vorbis|"; done
	for p in plain rig; do
		[ $p = plain ] && [ -n "$ONLY_RIG" ] && continue
		T="$G/$p"
		INC="-I$T/inc -I$T/xrSound -I$T/xrCore"
		[ $p = plain ] && INC="$INC -I$G/vorbis/inc" || INC="$INC -DXR_USE_RUST"
		for f in "$T"/xrCDB/*.cpp "$T"/xrSound/*.cpp stub/*.cpp; do echo "$f|$p|$INC"; done
		# main.cpp looks into the engine's private parts
		echo "main.cpp|$p|$INC -fno-access-control"
	done
} | G="$G" xargs -P "$(nproc)" -I{} sh -c '
	IFS="|"; set -- $0; IFS=" "
	case $1 in *.c) $CC -c -o "$G/$2/$(basename "$1" .c).o" "$1" ;; *) $CXX $3 "-I$AL" -c -o "$G/$2/$(basename "$1" .cpp).o" "$1" ;; esac' {} > "$G/log.txt" 2>&1 ||
	{ grep -A3 "error" "$G/log.txt" | head -60; exit 1; }
if [ -z "$ONLY_RIG" ]; then
	$CXX -o plain "$G"/plain/*.o "$G"/vorbis/*.o -lpthread -lm
	$CXX -I"$G/vorbis/inc" -o "$G/sounds" sounds.cpp "$G"/vorbis/*.o -lm
	mkdir pool
	seq 0 10 399 | xargs -P "$(nproc)" -I{} "$G/sounds" pool {} 10
fi
./link.sh
