#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
set -e
cd "$(dirname "$0")"
NOW=$(../common/last_layers.sh)
SRC=$(../common/skeletons.sh) # the old C++
MATHS=$(../common/maths.sh)
OLD=$(../common/original.sh) # for reading files, which is only in Rust now
G=gen/cpp
rm -rf gen/cpp
mkdir -p "$G/xrCore" "$G/xrEngine" "$G/plain"
cp stub/xrCore.h "$G/xrCore/"
cp stub/bone.h "$G/xrEngine/"
ln -s "$SRC/xrEngine/SkeletonMotionDefs.h" "$G/xrEngine/skeletonmotiondefs.h"
# A long has 32 bits on Windows. iFloor and iCeil shift by a negative number, of which the processor takes the lowest five bits.
sed '/apx_InvSqrt/,/^}/s/long/int/g; s/(1 << (exponent))/(1 << ((exponent) \& 31))/' "$MATHS/_bitwise.h" > "$G/xrCore/_bitwise.h"
cp "$OLD/xrCore/FS_impl.h" "$G/xrCore/"
# The engine's IReader; behind() came with Rust, see ../common/whole_file.h
cp ../common/whole_file.h "$G/xrCore/"
{ echo '#include "whole_file.h"'
sed -n '/^template <typename implementation_type>/,/^class XRCORE_API CVirtualFileRW/{/^class XRCORE_API CVirtualFileRW/!p}' "$OLD/xrCore/FS.h" | awk -f ../common/without_rust.awk |
	# In the game a position past the end is no problem before something is read there. Going back
	# in the file, as a size of 2 GiB or more makes it do, may never end.
	sed '/IC void advance(int cnt)/,/}/s/Pos += cnt;/VERIFY(cnt >= 0); Pos += cnt;/; s/VERIFY((Pos <= Size) && (Pos >= 0));//; s/IC int length() const.*/&\n\tIC int behind() const { return left_in_file(pointer(), Size - Pos); }/'; } > "$G/xrCore/_reader.h"
grep -q "behind()" "$G/xrCore/_reader.h"
awk '/^IReader\* IReader::open_chunk\(u32 ID\)/ {p=1} /^IReader\* IReader::open_chunk_iterator/ {p=0} /^void IReader::r\(void/ {p=1} /^\/\/ temp stream/ {exit} p' \
	"$OLD/xrCore/FS.cpp" | awk -f ../common/without_rust.awk |
	# The engine writes past the end of a buffer that is too small; stop instead.
	sed 's/VERIFY(Pos + cnt <= Size)/VERIFY(Pos >= 0 \&\& cnt >= 0 \&\& cnt <= left_in_file(pointer(), Size - Pos))/; s/&& (!eof())) \*dest++ = src\[Pos++\];/\&\& (!eof())) { VERIFY(--tgt_sz); *dest++ = src[Pos++]; }/' > "$G/xrCore/_reader.inc"
grep -q "VERIFY(--tgt_sz)" "$G/xrCore/_reader.inc"
{ sed -n '/^enum ESMFlags/,/^};/p' "$SRC/xrEngine/motion.h"
  grep -h "OGF_S_[A-Z0-9_]* =" "$SRC/xrEngine/Fmesh.h" | sed 's/^/enum {/; s/,.*/};/'
  grep "xrOGF_SMParamsVersion" "$SRC/xrEngine/Fmesh.h"; } > "$G/xrEngine/motion_excerpt.h"
engine() # sources, folder
{
	for f in SkeletonMotions.h SkeletonMotions.cpp; do
		# VERIFY is for debug builds. But without a file the engine reads at address 0 right after it.
		sed '/VERIFY(p_)/!s/VERIFY(/VERIFY2(/' "$1/xrEngine/$f" |
			# With too many parts the engine asks for a new one forever; stop instead.
			sed 's/> MAX_PARTS) return nullptr;/> MAX_PARTS) throw Stopped{"parts"};/' |
			grep -v '#include "\(stdafx\|SkeletonMotions\|Fmesh\|motion\|bone\|skeletonmotiondefs\|\.\.\)\|#pragma hdrstop\|^class IKinematics;' > "$2/$f"
	done
	sed -n '/^void CKinematicsAnimated::Load\(Bones\)*(/,/^}/p' "$1/Layers/xrRender/SkeletonAnimated.cpp" > "$2/load.inc"
}
engine "$SRC" "$G/plain"
# The old C++ looks at a part after the last, in memory that it has reserved but not written, and makes one if there is a 0.
sed -i '/#include "xr_rs_motions.h"/d; s/while (!P\[i\]) create();/while (P.size() <= i) create();/' "$G/plain/SkeletonMotions.cpp"
grep -q "P.size() <= i" "$G/plain/SkeletonMotions.cpp"

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-access-control -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
# The models of today have the engine's maths and a small core instead: those of the rig for animation
[ -n "$HAVE_ANIMATION" ] || (cd ../animation && ./build.sh)
A=../animation/gen/cpp
${CXX:-g++} $FLAGS -fno-operator-names -I"$A/Layers/xrRender" -I"$A/xrCore" -I"$A" -c -o "$G/models.o" models.cpp > "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
for f in side_plain side_engine main threads; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -I"'"$G"'/xrEngine" -I"'"$G"'/xrCore" -I"'"$G"'" -c -o "'"$G"'/{}.o" {}.cpp' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh
