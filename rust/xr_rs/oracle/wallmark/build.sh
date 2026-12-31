#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
#   ROOM   how many triangles are drawn at once (default 50)
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G/engine" "$G/plain"
# The maths, the core stub and CFrustum are those of the rig for sectors.
[ -n "$HAVE_SECTOR" ] || (cd ../sector && ./build.sh)
for f in xrCore xrCDB xrEngine Include Layers cdb_excerpt.h; do cp -rP "../sector/gen/cpp/$f" "$G/"; done
ln -s xrCore "$G/xrcore"
rm "$G/xrCDB/xrCDB.h"
ln -s "$PWD/collision.h" "$G/xrCDB/xrCDB.h"
OLD_CDB=$(../common/old_source.sh)/xrCDB
sed -n '/^	class XRCDB_API Collector$/,/^	};/p' "$OLD_CDB/xrCDB.h" >> "$G/cdb_excerpt.h"
awk -f ../common/without_rust.awk "$OLD_CDB/xrCDB_Collector.cpp" | grep -v '#include' |
	sed '/^	CollectorPacked::CollectorPacked/,$d' > "$G/collector.inc"
echo "}" >> "$G/collector.inc"
ln -s "$SRC/Layers/xrRender/xr_rs_wallmark.h" "$G/Layers/xrRender/"
git show "1af58a607:src/Layers/xrRender/FVF.h" > "$G/Layers/xrRender/FVF.h" # with what only the old C++ needs

OLD=$(../common/old_source.sh)/Layers/xrRender
for f in WallmarksEngine.h WallmarksEngine.cpp; do
	grep -v '#[[:space:]]*include *["<][^x]\|#pragma hdrstop' "$OLD/$f" | sed "s/^private:/public:/; s/MAX_TRIS = 1024 \* 16;/MAX_TRIS = ${ROOM:-50};/" > "$G/plain/$f"
done
mv "$G/plain/WallmarksEngine.cpp" "$G/plain/WallmarksEngine.inc"
grep -q 'MAX_TRIS = ' "$G/plain/WallmarksEngine.inc" # many marks must not fit at once
for side in engine plain; do cp side.inc "$G/$side/"; done # next to the files it includes

FLAGS="-DROOM=${ROOM:-50} -std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
for f in side_plain.cpp side_engine.cpp main.cpp "$G/xrCDB/Frustum.cpp"; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -include scene.h -I. -I"'"$G"'/Layers/xrRender" -I"'"$G"'/xrCore" -I"'"$G"'/xrCDB" -I"'"$G"'/xrEngine" -I"'"$G"'" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
../common/settings.sh gen/cpp/settings.o
[ -n "$NO_LINK" ] || ./link.sh
