#!/bin/sh
# Builds the test rig from ODE's own files and from the physics world of the engine. See ../physics_ode/common.sh for CXX and QUICK.
set -e
cd "$(dirname "$0")"
. ../physics_ode/common.sh
. ../common/physics_last.sh
MORE="PHDefs SpaceUtils xr_rs_ph_joint"; EMPTY=; REAL=; DEFINES=
. ../common/physics_sides.sh
../common/settings.sh gen/cpp/now/settings.o
./link.sh
