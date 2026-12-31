#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)
OLD=$(../common/original.sh) # for reading files, which is only in Rust now
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G/engine" "$G/plain" "$G/stub"
# The maths and the core stub are those of the rig for animation, the file reader that of the rig for motion files.
(cd ../animation && ./build.sh)
(cd ../motion_files && ./build.sh)
for f in xrCore xrCDB xrEngine Include Layers; do cp -rP "../animation/gen/cpp/$f" "$G/"; done
# A read outside the file stops both sides.
cp ../common/whole_file.h "$G/xrCore/"
for f in _reader.h FS_impl.h; do sed "s/\bVERIFY(/R_ASSERT(/" "../motion_files/gen/cpp/xrCore/$f" > "$G/xrCore/$f"; done
sed -n "/^u32 IReader::find_chunk/,/^}/p; /^void IReader::r(void/,/^}/p" "$OLD/xrCore/FS.cpp" | awk -f ../common/without_rust.awk | sed "s/\bVERIFY(Pos + cnt <= Size)/R_ASSERT(Pos >= 0 \&\& cnt >= 0 \&\& cnt <= left_in_file(pointer(), Size - Pos))/" > "$G/xrCore/_reader.inc"
git show "90911e14f^:src/xrCore/FixedMap.h" > "$G/xrCore/FixedMap.h" # the last one with everything the old C++ calls
WAS=$(../common/old_source.sh)
OLD_CDB=$WAS/xrCDB
ln -s "$OLD_CDB/Frustum.h" "$G/xrCDB/"
ln -s xrCore "$G/xrcore"
ln -s FixedVector.h "$G/xrCore/fixedvector.h"
ln -s "$SRC/Layers/xrRender/xr_rs_sector.h" "$G/Layers/xrRender/"
{ echo "namespace FVF {"; sed -n '/^	struct L$/,/^	};/p' "$SRC/Layers/xrRender/FVF.h"; echo "}"; } > "$G/fvf_excerpt.h"
echo '#include "scene.h"' > "$G/xrCDB/stdafx.h"
ln -s "$PWD/../wallmark/collision.h" "$G/xrCDB/xrCDB.h"
grep -v '#include "stdafx.h"' "$OLD_CDB/Frustum.cpp" > "$G/xrCDB/Frustum.cpp"
git -C "$SRC" show eaa070691:src/xrCDB/xrCDB.h > "$G/last_xrCDB.h" # the last one with all of it
{ sed -n '/^	class .*TRI/,/^	};/p; /^	struct .*RESULT/,/^	};/p' "$G/last_xrCDB.h"
  sed -n '/^	enum/,/^	};/p' "$G/last_xrCDB.h"; } | sed 's/XRCDB_API//; /^	class.*MODEL/d' > "$G/cdb_excerpt.h"
git -C "$SRC" show aa18dd7fc^:src/xrEngine/xrLevel.h | sed -n '/^enum fsL_Chunks/,/^};/p; /^enum fsESectorChunks/,/^};/p' > "$G/chunks_excerpt.h" # with those that only the old C++ reads

excerpt() # src folder, folder
{
	R=$1/Layers/xrRender
	show() { grep -v '#include "[^x]\|#pragma hdrstop' "$1"; }
	show "$R/r__sector.h" > "$2/r__sector.h"
	show "$R/r__sector.cpp" > "$2/r__sector.inc"
	[ "$1" = "$WAS" ] || sed -i '/^struct HomHost/,/^};/d; /^void \(CRender\|IRender_interface\)::LoadOccluders/,/^}/d; /^void \(CRender\|IRender_interface\)::Calculate/,/^}/d' "$2/r__sector.inc" # the rig in ../occlusion
	cp side.inc "$2/" # next to the files it includes
}
excerpt "$SRC" "$G/engine"
excerpt "$WAS" "$G/plain"
sed -n '/^struct PortalTraverseDebugStats/,/^};/p' "$WAS/Layers/xrRender/r__dsgraph_manager.h" | tr -d '\r' > "$G/plain/stats.inc"
# What was in other files
{ sed -n '/^struct b_portal/,/^};/p; /^void CRender::LoadSectors/,/^}/p' "$WAS/Layers/xrRenderPC_R4/r4_loader.cpp"
  echo 'void CRender::Calculate() {'; sed -n '/Detect camera-sector/,/^	}/p' "$WAS/Layers/xrRender/R_calculate.cpp" | tr -d '\r'; echo '}'
  grep -v '#include "[^x]' "$WAS/Layers/xrRender/r__sector_detect.cpp"; } >> "$G/plain/r__sector.inc"
{ echo 'namespace CDB {'
  sed -n '/^	class XRCDB_API Collector$/,/^	};/p' "$OLD_CDB/xrCDB.h"
  awk -f ../common/without_rust.awk "$OLD_CDB/xrCDB_Collector.cpp" | awk '/^	(static u32 find_similar|u32 Collector::VPack|void Collector::add_face_packed_D)/ {p=1} p {print} /^	}/ {p=0}'
  echo '}'; } > "$G/plain/collector.inc"

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
for f in side_plain.cpp side_engine.cpp main.cpp "$G/xrCDB/Frustum.cpp"; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -include scene.h -I. -I"'"$G"'/Layers/xrRender" -I"'"$G"'/xrCore" -I"'"$G"'/xrCDB" -I"'"$G"'" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh
