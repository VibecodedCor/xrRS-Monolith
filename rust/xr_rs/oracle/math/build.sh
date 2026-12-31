#!/bin/sh
# Builds the test rig from the engine's own headers.
#   CXX    compiler (default g++)
set -e
cd "$(dirname "$0")"
SRC=$(../common/maths.sh)
G=gen/cpp
rm -rf gen
mkdir -p "$G"
for f in vector.h _types.h _color.h _vector3d.h _vector3d_ext.h _vector2.h _vector4.h _matrix.h _quaternion.h _fbox2.h \
	_cylinder.h _random.h _compressed_normal.h _plane.h _plane2.h; do
	ln -s "$SRC/$f" "$G/$f"
done
ln -s "$PWD/stub/xrCore.h" "$PWD/stub/stdafx.h" "$G/"
: > "$G/_math.h" # processor detection
: > "$G/_flags.h" # no maths in it
# Things that only Microsoft's compiler lets through: a parameter named like the template type,
# three _valid() that name members of nothing, _sphere.h, which names the finished float sphere
# inside its own template, and const functions that give out a changeable matrix.
sed 's/const Tvector& T)/const Tvector\& V)/; s/ T\.\([xyz]\)/ V.\1/; /) const$/s/SelfRef/SelfCRef/' "$SRC/_matrix33.h" > "$G/_matrix33.h"
sed 's/return _valid(m_rotate).*/return TRUE;/' "$SRC/_obb.h" > "$G/_obb.h"
sed 's/return _valid(min) && _valid(max);/return TRUE;/' "$SRC/_fbox.h" > "$G/_fbox.h"
sed 's/Fsphere:://g' "$SRC/_sphere.h" > "$G/_sphere.h"
sed 's/return lt._valid() .*/return TRUE;/' "$SRC/_rect.h" > "$G/_rect.h"
# A long has 32 bits on Windows.
sed '/apx_InvSqrt/,/^}/s/long/int/g' "$SRC/_bitwise.h" > "$G/_bitwise.h"
# The generic and float functions, up to the strings.
{ echo '#pragma once'; awk '/^\/\/ generic$/ {p=1} /^IC u32 xr_strlen/ {exit} p' "$SRC/_std_extensions.h"; } > "$G/_std_extensions.h"
# The Rust that this file is hooked up to has other rigs.
ln -s "$(../common/old_source.sh)/xrCore/_compressed_normal.cpp" "$G/"
# The smallest sphere around points is only in Rust, and there only for later use.
ln -s "$(../common/old_source.sh)/xrCore/_sphere.cpp" "$G/"
echo 'void Fsphere_compute(Fsphere& dest, const Fvector* verts, int count);' >> "$G/_sphere.h"
: > "$G/xr_rs_core_math.h"
# The packers of the network packet and of the readers and writers.
{
	sed -n '/^static u16 pack16_cpp/,/^static float unpack16/{/^static float unpack16/!p}' "$(../common/old_source.sh)/xrCore/NET_utils.cpp"
	echo 'struct EngineWriter { u32 at = 0; u8 bytes[16]; void w(const void* p, u32 n) { memcpy(bytes + at, p, n); at += n; }'
	echo 'void w_float_q16(float a, float min, float max) { u16 v = pack16_cpp(a, min, max); w(&v, 2); }'
	echo 'void w_float_q8(float a, float min, float max) { u8 v = pack8_cpp(a, min, max); w(&v, 1); }'
	sed -n '/IC void w_angle16/,/^	IC void w_stringZ/{/w_stringZ/!p}' "$SRC/net_utils.h"
	echo '}; struct EngineFile { u32 at = 0; u8 bytes[16]; void w(const void* p, u32 n) { memcpy(bytes + at, p, n); at += n; }'
	echo 'void w_u8(u8 a) { w(&a, 1); } void w_u16(u16 a) { w(&a, 2); }'
	sed -n '/IC void w_float_q16/,/IC void w_dir/p' "$SRC/FS.h"
	echo '}; struct EngineReader { const u8* p; u8 r_u8() { return *p; } u16 r_u16() { u16 v; memcpy(&v, p, 2); p += 2; return v; }'
	echo 'float r_float() { float v; memcpy(&v, p, 4); return v; }'
	sed -n '/IC float r_float_q16/,/Set file pointer/{/Set file/!p}' "$SRC/FS.h"
	echo '};'
} > "$G/pack_excerpt.h"

# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build.
FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse $SAN"
for f in main.cpp ops_vector.cpp ops_matrix.cpp ops_shape.cpp ops_number.cpp "$G/_sphere.cpp" "$G/_compressed_normal.cpp"; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -I"'"$G"'" -I. -c -o "'"$G"'/$(basename {} .cpp).o" {}' > "$G/log.txt" 2>&1 || { cat "$G/log.txt"; exit 1; }
./link.sh
