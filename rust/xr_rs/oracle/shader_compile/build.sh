#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
#   BASE   git commit to take the original C++ from (default: the last one that had it)
#   HAVE_SECTOR  if set, the rig for sectors is built already
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)
BASE=${BASE:-a88fd639}
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G/engine" "$G/plain"
# The core stub is that of the rig for sectors.
[ -n "$HAVE_SECTOR" ] || (cd ../sector && ./build.sh)
for f in xrCore xrCDB xrEngine Include Layers; do cp -rP "../sector/gen/cpp/$f" "$G/"; done
ln -s xrCore "$G/xrcore"
part() { tr -d '\r' | sed -n '/^class includer/,$p'; }
R4=Layers/xrRenderPC_R4/r4.cpp
now() { tr -d '\r' < "$SRC/$1"; }
{
	now Layers/xrRender/xr_rs_options.h | sed -n '/^struct XrRsRendererOptions/,/^};/p'
	now Layers/xrRender/xr_rs_shaders.h | sed -n '/^struct XrRsShaderText/,/^};/p'
	now Layers/xrRender/xr_rs_shader_compile.h | sed '/^#pragma once/d'
	now $R4 | sed -n '/^static const XrRsShaderHost shader_host/,$p'
} > "$G/engine/shader.inc"
grep -q "^HRESULT compile_shader" "$G/engine/shader.inc"
git show "$BASE:src/$R4" | part > "$G/plain/shader.inc"
grep -q "^HRESULT CRender::shader_compile" "$G/plain/shader.inc"
cp side.inc "$G/engine/"
cp side.inc "$G/plain/"

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse $EXTRA_FLAGS"
for f in side_plain.cpp side_engine.cpp main.cpp; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -include scene.h -I. -I"'"$G"'/xrCore" -I"'"$G"'/xrCDB" -I"'"$G"'/xrEngine" -I"'"$G"'" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
./link.sh
