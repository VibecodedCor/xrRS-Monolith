#!/bin/sh
# Builds the test rig from ODE's own files. See ../physics_ode/common.sh for CXX and QUICK.
set -e
cd "$(dirname "$0")"
. ../physics_ode/common.sh
compile
./link.sh
