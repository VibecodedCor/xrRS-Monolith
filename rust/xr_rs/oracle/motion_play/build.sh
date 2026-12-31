#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
set -e
cd "$(dirname "$0")"
SRC=$(../common/skeletons.sh) # the old C++
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G/plain"
# The maths, the core stub and the animation headers are those of the rig for animation.
[ -n "$HAVE_ANIMATION" ] || (cd ../animation && ./build.sh)
for f in xrCore xrCDB xrEngine Include Layers motion_excerpt.h table_excerpt.h bone_excerpt.h; do cp -rP "../animation/gen/cpp/$f" "$G/"; done
{ sed -n '/^const float fQuantizerRangeExt/,/^typedef xr_map<shared_str, u16/p' "$SRC/xrEngine/SkeletonMotions.h" | sed 's/	void Load(IReader.*//'
  sed -n '/^class ENGINE_API CPartDef/,/^\/\/ shared motions/p' "$SRC/xrEngine/SkeletonMotions.h" | sed 's/	void load(IKinematics.*//'; } > "$G/defs_excerpt.h"
sed -n '/^struct IterateBlendsCallback/,/^struct SKeyTable/{/^struct SKeyTable/!p}' "$SRC/Include/xrRender/KinematicsAnimated.h" > "$G/callbacks_excerpt.h"
sed -n '/^enum ESMFlags/,/^};/p' "$SRC/xrEngine/motion.h" >> "$G/defs_excerpt.h"

excerpt() # folder
{
	to=$1; show() { cat "$SRC/Layers/xrRender/$1"; }
	# Everything but the loading, the copying and the bones.
	show SkeletonAnimated.cpp | awk '
		/^using namespace animation;/ {p=1; next}
		/^void CKinematicsAnimated::Release\(/ {p=0}
		/^void CKinematicsAnimated::ChannelFactorsStartup/ {p=1}
		/^void CKinematicsAnimated::Load\(/ {exit}
		p' > "$to/methods.inc"
	{ show Animation.h; show Animation.cpp; } | grep -v '#include\|#pragma once' > "$to/Animation.h"
	sed -n '/^class CBlendInstance/,/^};/p' "$SRC/Layers/xrRender/SkeletonAnimated.h" > "$to/instance.inc"
	cp side.inc "$to/" # next to the files it includes
}
excerpt "$G/plain"
../common/visuals.sh "$(../common/last_layers.sh)" "$G"

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-access-control -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
for f in side_plain.cpp side_engine.cpp main.cpp; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -I"'"$G"'/Layers/xrRender" -I"'"$G"'/xrCore" -I"'"$G"'" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh
