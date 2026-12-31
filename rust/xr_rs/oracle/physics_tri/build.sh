#!/bin/sh
# Builds the test rig. The C++ collider comes from the history of the repository.
#   CXX    compiler (default g++)
#   QUICK  set: keep the maths headers copied last time
set -e
cd "$(dirname "$0")"
SRC=$(cd ../../../../src && pwd)
MATHS=$(../common/maths.sh)
[ -d ../math/gen/cpp ] && [ -n "$QUICK" ] || ../math/build.sh # for its copy of the engine's maths headers
G=gen/cpp
rm -rf "$G"
mkdir -p "$G/xrCore" "$G/xrCDB" "$G/xrEngine" "$G/xrPhysics/dcylinder" "$G/xrPhysics/tri-colliderknoopc" "$G/3rd party"

# The engine's files as they are, by link. Its includes do not care about upper and lower case,
# so every header also gets a lower-case name.
link_lower() { ln -sf "$1" "$2/$(basename "$1")"; l=$(basename "$1" | tr A-Z a-z); [ -e "$2/$l" ] || ln -s "$1" "$2/$l"; }
P=$G/xrPhysics
mkdir "$G/original"
git -C "$SRC" archive 8b49064a xrPhysics "3rd party/ode/include" | tar -x -C "$G/original"
OLD=$PWD/$G/original
T=$P/tri-colliderknoopc
for f in "$OLD"/xrPhysics/tri-colliderknoopc/*; do link_lower "$f" "$T"; done
ln -s dcTriListCollider.h "$T/dcTrilistCollider.h"
# Only Microsoft's compiler glues a name and a bracket together, and lets a variable have the name
# of a template parameter.
rm "$T/dTriBox.cpp" "$T/dSortTriPrimitive.h"
sed 's/template <class T>/template <class P>/; s/T primitive,/P primitive,/' "$OLD/xrPhysics/tri-colliderknoopc/dSortTriPrimitive.h" > "$T/dSortTriPrimitive.h"
sed 's/spoint##\[/spoint[/' "$OLD/xrPhysics/tri-colliderknoopc/dTriBox.cpp" > "$T/dTriBox.cpp"
for f in MathUtils.h MathUtilsOde.h ode_redefine.h ode_include.h console_vars.h ExtendedGeom.h PhysicsCommon.h PhysicsExternalCommon.h DisablingParams.h; do
	link_lower "$OLD/xrPhysics/$f" "$P"
done
link_lower "$OLD/xrPhysics/dcylinder/dCylinder.h" "$P/dcylinder"
ln -s dcylinder "$P/dCylinder"
ln -s "$OLD/3rd party/ode" "$G/3rd party/"
ln -s ../../../../math/gen/cpp "$G/xrCore/math"
ln -s "$MATHS/_flags.h" "$G/xrCore/"
ln -s "$PWD/stub/stdafx.h" "$P/stdafx.h"
ln -s "$PWD/stub/stdafx.h" "$T/stdafx.h"
# Not needed, or in stub/stdafx.h
ln -s xrCDB "$G/xrcdb"
for f in xrPhysics/PHObject.h xrPhysics/phworld.h xrCDB/xr_area.h xrEngine/gamemtllib.h xrEngine/cl_intersect.h; do : > "$G/$f"; done
git -C "$SRC" show eaa070691:src/xrCDB/xrCDB.h | sed -n '/class XRCDB_API TRI/,/^	};/p' > "$P/tri_excerpt.h"
cp "$P/tri_excerpt.h" "$T/"

# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build.
FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-access-control -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse $SAN"
for f in main side_cpp side_rust; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -I"'"$T"'" -I"'"$G"'/xrCore" -I. -c -o "'"$G"'/{}.o" {}.cpp' > "$G/log.txt" 2>&1 || { cat "$G/log.txt"; exit 1; }
./link.sh
