#!/bin/sh
# Builds the test rig. The C++ colliders come from the history of the repository.
#   CXX    compiler (default g++, version 12 or later)
#   QUICK  set: keep the maths headers copied last time
set -e
cd "$(dirname "$0")"
SRC=$(cd ../../../../src && pwd)
[ -d ../math/gen/cpp ] && [ -n "$QUICK" ] || ../math/build.sh # for its copy of the engine's maths headers
G=gen/cpp
rm -rf "$G"
mkdir -p "$G/xrCore"
P=$G/xrPhysics
git -C "$SRC" archive 8b49064a xrPhysics/dcylinder xrPhysics/ode_include.h xrPhysics/ode_redefine.h "3rd party/ode/include" | tar -x -C "$G"
ln -s ../../../../math/gen/cpp "$G/xrCore/math"
ln -s "$PWD/stub/stdafx.h" "$P/dcylinder/stdafx.h"

# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build. With NaN in
# every direction, C++ returns a normal it never set. Zeros there make that the same on both sides.
FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse -ftrivial-auto-var-init=zero $SAN"
${CXX:-g++} $FLAGS -I"$P/dcylinder" -I"$P" -I"$G/xrCore" -c -o "$G/main.o" main.cpp
./link.sh
