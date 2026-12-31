#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
set -e
cd "$(dirname "$0")"
SRC=$(../common/skeletons.sh) # with the C++ that could do it by itself
NOW=$(../common/last_layers.sh) # with only a thin face on what is in Rust
OLD=$(../common/original.sh) # for reading files, which is only in Rust now
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G/plain" "$G/xrEngine"
# The maths, the core stub and most of the reader are those of the rig for sectors.
[ -n "$HAVE_SECTOR" ] || (cd ../sector && ./build.sh)
for f in xrCore xrCDB; do cp -rP "../sector/gen/cpp/$f" "$G/"; done
# xr_vector with just what the engine's has
{ sed '/^template <class T, class A = std::allocator<T>> using xr_vector/,$d' ../sector/gen/cpp/xrCore/xrCore.h; echo '#include "../../../xr_vector.h"'
  sed '1,/^template <class T, class A = std::allocator<T>> using xr_vector/d' ../sector/gen/cpp/xrCore/xrCore.h; } > "$G/xrCore/xrCore.h.new"
rm "$G/xrCore/xrCore.h"; mv "$G/xrCore/xrCore.h.new" "$G/xrCore/xrCore.h"
# Where the C++ reads past the end of a file or a chunk it goes on with whatever is there: nothing to compare.
sed 's/R_ASSERT(\(Pos >= 0.*cnt <= left_in_file(.*, Size - Pos)\))/if (!(\1)) throw Past()/' ../sector/gen/cpp/xrCore/_reader.inc > "$G/xrCore/_reader.inc"
grep -q "throw Past" "$G/xrCore/_reader.inc"
sed -n '/is_term(char/p; /^IReader\* IReader::open_chunk(u32 ID)/,/^}/p; /^void IReader::close/,/^}/p; /^void IReader::r_string(char\* dest/,/^}/p; /^void IReader::r_stringZ(char\*/,/^}/p; /^void IReader::r_stringZ(shared_str/,/^}/p; /^[IiCcFf]* *u32 IReader::advance_term_string/,/^}/p' "$OLD/xrCore/FS.cpp" > "$G/reader_more.inc"
# A chunk that goes on after the end of the file: the engine would read whatever is there.
sed -i 's/^\tif (dwSize != 0)$/\tif (elapsed() < int(dwSize)) throw Past();\n&/' "$G/reader_more.inc"
grep -q "throw Past" "$G/reader_more.inc"
sed -n '/^enum OGF_Chuncks/,/^};/p' "$SRC/xrEngine/Fmesh.h" > "$G/fmesh_excerpt.h"
{
	sed -n '/^class ENGINE_API CBoneInstance$/,/^};/p; /^enum EJointType/,/^\/\/static const Fobb/p; /^class CBoneData;/,$p' "$SRC/xrEngine/bone.h"
} | sed '/^	void Export(IWriter/,/^	}/d; /^#ifdef/,/^#endif/d; /^#endif/d; s/^struct ECORE_API SJointLimit/#pragma pack(push,1)\n&/' > "$G/bone_excerpt.h"
awk '/^#ifdef XR_USE_RUST/ {exit} /^unsigned textsize/ {p=1} p' "$OLD/xrCore/LzHuf.cpp" > "$G/lzhuf.inc"
# As it was before its hook
git show cf1f3957:src/xrEngine/bone.cpp | sed -n '/CBoneData::CalculateM2B/,/^}/p' > "$G/bone.inc"

show() { cat "$SRC/Layers/xrRender/$1"; }
{
	show SkeletonCustom.cpp | awk '/^bool pred_N/ {p=1} /^void BuildMatrix/ {p=0} /^int CKinematics::LL_GetBoneGroups/ {p=1} /^bool CKinematics::BonesBox/ {skip=1} /^CKinematics::~CKinematics/ {skip=1} /^#ifdef DEBUG/ {debug=1} p && !skip && !debug {print} /^}/ {skip=0} /^#endif/ {debug=0}'
} | sed 's/::Render->/Render->/g; s/std::sort(bone_map/std::stable_sort(bone_map/' > "$G/plain/skeleton.inc" # up to 32 bones the sort of the game is stable
show SkeletonCustom.h | sed -n '/^	IC bool BonesBoxCpp/,/^	}/p' > "$G/plain/box.inc"
show() { cat "$SRC/Layers/xrRender/$1"; }
# The engine does not have this any more, but it tells whether each part went to the right list.
git show 054d3ba78^:src/Layers/xrRender/SkeletonX.cpp | sed -n '/^BOOL CSkeletonX::has_visible_bones/,/^}/p' > "$G/plain/seen.inc"
show SkeletonX.h | sed -n '/^	const u16\* moved_by/,/^	}/p' > "$G/plain/moved_by.inc"
cp side_plain.inc "$G/plain/" # next to the files it includes
../common/visuals.sh "$NOW" "$G"

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-access-control -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse"
for f in side_plain side_engine main pack; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' $([ {} = pack ] || echo -include scene.h) $([ {} = side_engine ] && echo -DNOW) -I. -I"'"$G"'/xrCore" -I"'"$G"'" -c -o "'"$G"'/{}.o" {}.cpp' \
	> "$G/log.txt" 2>&1 || { grep -m20 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh
