#!/bin/sh
# Builds the test program from the engine's real source files with Microsoft's compiler.
# Run it in Git Bash. Set VCVARS if Visual Studio is somewhere else.
set -e
cd "$(dirname "$0")"
SRC=../../../../src
MATHS=$(../common/maths.sh)
OLD=$(../common/original.sh) # for reading files, which is only in Rust now
VCVARS=${VCVARS:-C:\\Program Files\\Microsoft Visual Studio\\18\\Community\\VC\\Auxiliary\\Build\\vcvars64.bat}
rm -rf gen; mkdir gen
# whole files, unchanged; copied so that they pick up stub/stdafx.h and stub/sound.h
for f in SoundRender_Environment.cpp SoundRender_Environment.h SoundRender.h; do
	git show 8b49064a:src/xrSound/$f > gen/$f # the last commit that has them
done
cp $SRC/xrCore/LzHuf.cpp $SRC/xrCore/xr_rs.h $OLD/xrCore/FS_impl.h gen/
cp stub/*.h main.cpp gen/
# cut out of larger files, unchanged
awk '/^template <typename implementation_type>/ {p=1} /^class XRCORE_API CVirtualFileRW/ {exit} p' $OLD/xrCore/FS.h > gen/ireader.inc
awk '/^IC void clamp\(T& val/ {print "template <class T>"; p=1} p {print} p && /^}/ {exit}' $MATHS/vector.h > gen/clamp.inc
{
	echo '#include "stdafx.h"'
	echo '#include "FS_impl.h"'
	awk '/^IReader\* IReader::open_chunk\(u32 ID\)/ {p=1} /^#include "FS_impl.h"/ {p=0}
	     /^u32 IReader::find_chunk/ {p=1} /^IReader\* IReader::open_chunk_iterator/ {p=0}
	     /^void IReader::r\(void/ {p=1} /^IC BOOL is_term/ {p=0}
	     /^void IReader::r_stringZ\(shared_str/ {p=1} /^void IReader::r_stringZ\(xr_string/ {p=0} p' $OLD/xrCore/FS.cpp
} > gen/ireader.cpp
# The flags of xrSound.vcxproj, Release-AVX|x64 (what the DX11-AVX build uses), without /GL
cat > gen/build.bat <<BAT
@echo off
call "$VCVARS" >nul || exit /b 1
cl /nologo /O2 /Ob3 /Oi /Ot /Oy /GT /GF /Gy /GS- /MD /arch:AVX /fp:precise /std:c++17 /EHsc /w /DNDEBUG /DWIN32 /D_WINDOWS /D_CRT_SECURE_NO_WARNINGS /D_CRT_NONSTDC_NO_WARNINGS /I. "/I..\\..\\..\\..\\..\\src\\3rd party\\OpenAL-new\\include" main.cpp SoundRender_Environment.cpp LzHuf.cpp ireader.cpp /Fe:..\\oracle.exe
BAT
cd gen && cmd //c ".\\build.bat"
