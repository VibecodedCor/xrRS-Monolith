#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
#   BASE   git commit to take the original C++ from (default: the last one that had it)
#   HAVE_SECTOR  if set, the rig for sectors is built already
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)
BASE=${BASE:-fdad5ee6}
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G"
# The maths and the core stub are those of the rig for sectors.
[ -n "$HAVE_SECTOR" ] || (cd ../sector && ./build.sh)
for f in xrCore xrCDB xrEngine Include Layers; do cp -rP "../sector/gen/cpp/$f" "$G/"; done
ln -s xrCore "$G/xrcore"
bare() { sed 's/\r$//; /^[[:space:]]*#[[:space:]]*include/d; /^#pragma once/d; /^__interface .*;/d'; }
L=Layers/xrRender
O=Layers/xrRenderDX10/3DFluid
old() { git show "$BASE:src/$O/$1" | bare; }
{
	for f in Emitters Data Grid Obstacles Renderer Manager Volume; do old dx103DFluid$f.h; done
	echo 'extern dx103DFluidManager FluidManager;'
	old xr_rs_fog_volume.h
	for f in Data Grid Obstacles Renderer Manager; do old dx103DFluid$f.cpp; done
	# C++ does not say in which order it calculates these. The others come in this one.
	old dx103DFluidEmitters.cpp | sed 's/^	Fvector4 center;$/&\n	float lil[3]; for (float\& l : lil) l = 0;/' |
		awk '/::ApplyVelocity/ { v = 1 } v && /float lil/ { sub(/l = 0;/, "l = lilrand();") } v && /lilrand\(\),$/ { sub(/lilrand\(\)/, "lil[" n++ "]") } { print }'
	# It put the corners of a box into a buffer, but the line that drew them was a comment.
	old dx103DFluidVolume.cpp | sed '/^	u32 dwOffset, dwCount;$/,/^	\/\/	FluidManager.Update( m_FluidData, 1.0f\/30.0f);$/d; /m_Geom.create/d'
} > "$G/old.inc"
[ "$(grep -c 'lil\[[012]\],' "$G/old.inc")" = 3 ] && ! grep -q 'pv_start' "$G/old.inc"
# What C++ did for the volumes until Rust did that too. It calls the same functions of fog/mod.rs as the game does now.
{ for f in FogVolumes.h FogVolumes.cpp; do git show "293b2c230:src/$L/$f"; done; } | bare | grep -v "^struct XrRsTargetHost;\|^struct KeptTargets;" > "$G/new.inc"
bare < "$SRC/$L/xr_rs_blenders.h" | sed -n '/^enum class RenderEffect/,/^};/p' > "$G/effects.h"
grep -q FogDraw "$G/effects.h"

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse $EXTRA_FLAGS"
for f in side_plain.cpp side_engine.cpp main.cpp; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -include scene.h -I. -I"'"$G"'/Layers/xrRender" -I"'"$G"'/xrCore" -I"'"$G"'/xrCDB" -I"'"$G"'/xrEngine" -I"'"$G"'" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m30 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh
