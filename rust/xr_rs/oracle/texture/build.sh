#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
#   BASE   git commit to take the original C++ from (default: before the values of shaders moved to Rust)
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)
G=$PWD/gen/cpp
BASE=${BASE:-05847d4e}
rm -rf ./gen
mkdir -p "$G/engine" "$G/plain" "$G/Layers/xrRender"
# The file reader and the core stub are those of the rig for motion files.
(cd ../motion_files && ./build.sh)
cp -rP ../motion_files/gen/cpp/xrCore "$G/"
ln -s "$PWD/../animation/stub/xr_rs.h" "$G/xrCore/"
# As in the game, where VERIFY does nothing. What the C++ reads behind the end is zero here, as in Rust.
sed -i 's/^#define VERIFY(x) .*/#define VERIFY(x) (void)0/' "$G/xrCore/xrCore.h"
sed -i 's/VERIFY(Pos >= 0 && cnt >= 0 && cnt <= left_in_file(pointer(), Size - Pos));/if (Pos < 0 || cnt > Size - Pos) { for (int i = 0; i < cnt; ++i) ((char*)p)[i] = Pos + i >= 0 \&\& Pos + i < Size ? data[Pos + i] : 0; Pos += cnt; return; }/' "$G/xrCore/_reader.inc"
grep -q 'Pos += cnt; return;' "$G/xrCore/_reader.inc"
mkdir -p "$G/xrCDB"
ln -s "$SRC/xrCDB/xr_rs_check.h" "$G/xrCDB/"
ln -s "$SRC/Layers/xrRender/xr_rs_texture.h" "$G/Layers/xrRender/"

excerpt() # git commit or nothing, folder
{
	show() { if [ -n "$1" ]; then git show "$1:src/Layers/xrRender/$2"; else cat "$SRC/Layers/xrRender/$2"; fi | grep -v '#include *"[^x]\|#include "\.\./\|#pragma hdrstop'; }
	[ -z "$1" ] || {
		show "$1" ETextureParams.h > "$2/ETextureParams.h"
		show "$1" ETextureParams.cpp | sed -n '/^void STextureParams::Load/,/^}/p' > "$2/params.inc"
	}
	[ -z "$1" ] || show "$1" TextureDescrManager.h | sed 's/static struct/struct/' > "$2/TextureDescrManager.h"
	[ -z "$1" ] || show "$1" TextureDescrManager.cpp > "$2/manager.inc"
	cp side.inc "$2/" # next to the files it includes
}
excerpt "" "$G/engine"
excerpt "$BASE" "$G/plain"

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
for f in side_plain.cpp side_engine.cpp main.cpp; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -I"'"$G"'/Layers/xrRender" -I"'"$G"'/xrCore" -I"'"$G"'/xrCDB" -I"'"$G"'" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
../common/settings.sh gen/cpp/settings.o
./link.sh
