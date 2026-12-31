#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
set -e
cd "$(dirname "$0")"
SRC=$(../common/skeletons.sh) # the old C++
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G/plain"
# The maths, the core stub and the keys are those of the rig for animation.
[ -n "$HAVE_ANIMATION" ] || (cd ../animation && ./build.sh)
for f in xrCore xrCDB xrEngine Include Layers; do cp -rP "../animation/gen/cpp/$f" "$G/"; done
cp ../animation/gen/cpp/motion_excerpt.h ../animation/gen/cpp/table_excerpt.h ../animation/gen/cpp/bone_excerpt.h "$G/"

../common/visuals.sh "$(../common/last_layers.sh)" "$G"

excerpt() # folder
{
	to=$1; show() { cat "$SRC/Layers/xrRender/$1" | tr -d '\r'; }
	show AnimationKeyCalculate.h | grep -v '#include\|#pragma once' > "$to/AnimationKeyCalculate.h"
	{ show Animation.h | grep -v '#include\|#pragma once'; show Animation.cpp | grep -v '#include'; } > "$to/Animation.h"
	show SkeletonAnimated.cpp > "$to/full_animated"
	show SkeletonRigid.cpp > "$to/full_rigid"
	{
		awk '/^[a-zA-Z]+ CKinematicsAnimated::(LL_BuldBoneMatrixDequatize|LL_BoneMatrixBuild|DequatizeCpp|BoneMatrixBuildCpp|BuildBoneMatrix)\(/ {p=1}
			p; /^}/ {p=0}' "$to/full_animated"
		sed -n '/^void CKinematics::BuildBoneMatrix/,$p' "$to/full_rigid"
		show SkeletonCustom.cpp | sed -n '/^void CKinematics::HideBone/,/^}/p'
	} > "$to/methods.inc"
	rm "$to"/full_*
	cp side.inc "$to/" # next to the files it includes
}
excerpt "$G/plain"

# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build.
FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-access-control -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
for f in side_plain side_engine main; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -I. -I"'"$G"'/Layers/xrRender" -I"'"$G"'/xrCore" -I"'"$G"'" -c -o "'"$G"'/{}.o" {}.cpp' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh
