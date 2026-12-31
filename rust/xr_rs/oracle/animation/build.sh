#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
set -e
cd "$(dirname "$0")"
SRC=$(../common/skeletons.sh) # the old C++
MATHS=$(../common/maths.sh)
G=gen/cpp
rm -rf gen/cpp
mkdir -p "$G/xrCore" "$G/xrCDB" "$G/xrEngine" "$G/Include/xrRender" "$G/Layers/xrRender" "$G/plain"
for f in vector.h _types.h _color.h _vector3d.h _vector3d_ext.h _vector2.h _vector4.h _matrix.h _quaternion.h _fbox2.h \
	_cylinder.h _random.h _compressed_normal.h _plane.h _plane2.h FixedVector.h; do
	ln -s "$MATHS/$f" "$G/xrCore/$f"
done
ln -s "$PWD/stub/xr_rs.h" "$G/xrCore/"
# Memory that motions share, with its header in front, as in the game
sed '/^struct xrSRWLock /,/^struct xrSRWLockGuard/d; /^template <class T> struct ref_smem/,/^};/d' stub/xrCore.h > "$G/xrCore/xrCore.h"
echo "#include \"$PWD/../bones/shared.h\"" >> "$G/xrCore/xrCore.h"
echo '#include "../../xrCore/xrCore.h"' > "$G/Layers/xrRender/stdafx.h"
: > "$G/xrCore/_math.h" # processor detection
: > "$G/xrCore/dump_string.h"
sed '/magic_enum/d; /^#endif \/\/__FLAGS_H__/d; s/^#ifndef __FLAGS_H__/#pragma once/; /^#define __FLAGS_H__/d' "$MATHS/_flags.h" > "$G/xrCore/_flags.h"
# What only Microsoft's compiler lets through, as in ../math/build.sh
sed 's/const Tvector& T)/const Tvector\& V)/; s/ T\.\([xyz]\)/ V.\1/; /) const$/s/SelfRef/SelfCRef/' "$MATHS/_matrix33.h" > "$G/xrCore/_matrix33.h"
sed 's/return _valid(m_rotate).*/return TRUE;/' "$MATHS/_obb.h" > "$G/xrCore/_obb.h"
sed 's/return _valid(min) && _valid(max);/return TRUE;/' "$MATHS/_fbox.h" > "$G/xrCore/_fbox.h"
sed 's/Fsphere:://g' "$MATHS/_sphere.h" > "$G/xrCore/_sphere.h"
sed 's/return lt._valid() .*/return TRUE;/' "$MATHS/_rect.h" > "$G/xrCore/_rect.h"
# A long has 32 bits on Windows. iFloor and iCeil shift by a negative number, of which the processor takes the lowest five bits.
sed '/apx_InvSqrt/,/^}/s/long/int/g; s/(1 << (exponent))/(1 << ((exponent) \& 31))/' "$MATHS/_bitwise.h" > "$G/xrCore/_bitwise.h"
{ echo '#pragma once'; awk '/^\/\/ generic$/ {p=1} /^IC u32 xr_strlen/ {exit} p' "$MATHS/_std_extensions.h"; } > "$G/xrCore/_std_extensions.h"

ln -s "$SRC/xrEngine/SkeletonMotionDefs.h" "$G/xrEngine/"
ln -s "$SRC/Include/xrRender/animation_blend.h" "$SRC/Include/xrRender/animation_motion.h" "$G/Include/xrRender/"
ln -s "$SRC/Layers/xrRender/KinematicAnimatedDefs.h" "$G/Layers/xrRender/"
ln -s "$SRC/xrCDB/xr_rs_check.h" "$G/xrCDB/"
# The packed keys, and the table of keys of a bone.
sed -n '/^enum$/,/^class ENGINE_API motion_marks/{/^class ENGINE_API motion_marks/!p}' "$SRC/xrEngine/SkeletonMotions.h" > "$G/motion_excerpt.h"
sed -n '/^struct SKeyTable/,/^};/p' "$SRC/Include/xrRender/KinematicsAnimated.h" > "$G/table_excerpt.h"

sed -n '/^class ENGINE_API CBoneInstance$/,/^};/p' "$SRC/xrEngine/bone.h" > "$G/bone_excerpt.h"

../common/visuals.sh "$(../common/last_layers.sh)" "$G"

# The old C++
excerpt() # folder
{
	to=$1; show() { cat "$SRC/Layers/xrRender/$1"; }
	for f in AnimationKeyCalculate.h Animation.h Animation.cpp SkeletonAnimated.cpp SkeletonCustom.h SkeletonCustom.cpp; do show $f > "$to/full_$f"; done
	grep -v '#include\|#pragma once' "$to/full_AnimationKeyCalculate.h" > "$to/AnimationKeyCalculate.h"
	{ grep -v '#include\|#pragma once' "$to/full_Animation.h"; grep -v '#include' "$to/full_Animation.cpp"; } > "$to/Animation.h"
	{
		awk '/^static bool UpdateFxBlendCpp/ {p=1} p; /^}/ {p=0}' "$to/full_SkeletonAnimated.cpp"
		echo 'static bool UpdateBlend(CBlend& B, float dt) { return B.update(dt, B.Callback); }'
		echo 'static bool UpdateFxBlend(CBlend& B, float dt) { return UpdateFxBlendCpp(B, dt); }'
		awk '/^void CKinematicsAnimated::(LL_UpdateTracks|LL_UpdateFxTracks|LL_BuldBoneMatrixDequatize|LL_BoneMatrixBuild|DequatizeCpp|BoneMatrixBuildCpp|BuildBoneMatrix)\(/ {p=1}
			p; /^}/ {p=0}' "$to/full_SkeletonAnimated.cpp"
		awk '/^bool CKinematics::BonesBox/ {sub("CKinematics", "CKinematicsAnimated"); p=1} p {print} /^}/ {p=0}' "$to/full_SkeletonCustom.cpp"
	} > "$to/methods.inc"
	awk '/_BCL CalculateBBox/ {p=1} /LL_GetTransform_R/ {exit} p' "$to/full_SkeletonCustom.h" > "$to/box.inc"
	rm "$to"/full_*
	cp side.inc "$to/side.inc" # next to the files it includes
}
excerpt "$G/plain"
for f in LL_UpdateFxTracks LL_BuldBoneMatrixDequatize LL_BoneMatrixBuild BuildBoneMatrix; do
	grep -q "CKinematicsAnimated::$f(" "$G/plain/methods.inc" || { echo "$f not found"; exit 1; }; done

# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build.
FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-access-control -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
for f in side_plain.cpp side_engine.cpp main.cpp; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -I"'"$G"'/Layers/xrRender" -I"'"$G"'/xrCore" -I"'"$G"'" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh
