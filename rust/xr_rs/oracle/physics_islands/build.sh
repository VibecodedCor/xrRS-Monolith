#!/bin/sh
# Builds the test rig from ODE's own files and from PHIsland as it was. See ../physics_ode/common.sh for CXX and QUICK.
set -e
cd "$(dirname "$0")"
. ../physics_ode/common.sh
MATHS=$(../common/maths.sh)
git -C "$SRC" archive $THEN xrPhysics | tar -x -C "$G/original"
OLD="$PWD/$G/original/xrPhysics"
ln -s "$OLD/PHIsland.h" "$OLD/ph_valid_ode.h" "$G/xrPhysics/"
sed -n '/^\/\/ 0: none, because/,$p' "$OLD/PHIsland.cpp" > "$G/xrPhysics/old_functions.h"
ln -s "$PWD"/stub/*.h "$G/xrPhysics/"
# Only the flags of the engine's _flags.h: the rest needs a library.
{ echo '#pragma once'; awk '/^template <class T>/ {on = 1} /^typedef _flags<u8>/ {print; exit} on' "$MATHS/_flags.h"; } > "$G/xrPhysics/flags.h"
compile "$G/now/PHIsland.o|island.cpp|-DXR_USE_RUST -fno-operator-names -include $G/xrPhysics/stdafx.h -include $COMMON/stub/ode.h -I$G/xrPhysics -I$G/xrCore"
./link.sh
