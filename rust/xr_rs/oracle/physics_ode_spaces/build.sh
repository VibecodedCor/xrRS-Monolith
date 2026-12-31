#!/bin/sh
# Builds the test rig from ODE's own files. See ../physics_ode/common.sh for CXX and QUICK.
set -e
cd "$(dirname "$0")"
. ../physics_ode/common.sh
git -C "$SRC" archive $THEN xrPhysics/dcylinder xrPhysics/ode_include.h xrPhysics/ode_redefine.h | tar -x -C "$G/original"
ln -s ../stdafx.h "$G/original/xrPhysics/dcylinder/stdafx.h"
ln -s "$COMMON/stub/stdafx.h" "$G/original/xrPhysics/"
compile "$G/then/PHcylinder.o|cylinder.cpp|-include $G/xrCore/math/xrCore.h -include $COMMON/stub/ode.h -fno-operator-names -DVERIFY2(...)= -I$G/original/xrPhysics -I$G/xrCore"
./link.sh
