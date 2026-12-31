#!/bin/sh
# Builds the Rust side and links it to the C++ object made by build.sh.
#   CRATE  xr_rs folder to test (default this one; mistakes.sh points it at damaged copies)
#   OUT    program to write (default ./cylinder_rig)
set -e
cd "$(dirname "$0")"
CRATE=${CRATE:-$(cd ../.. && pwd)}
(cd "$CRATE/oracle/physics_cylinder/leaves" && cargo build --release --quiet --lib)
# The stand-ins for ODE in main.cpp go before those that the crate has under the same names.
${CXX:-g++} $SAN -Wl,--allow-multiple-definition -o "${OUT:-cylinder_rig}" gen/cpp/*.o "$CRATE/oracle/physics_cylinder/leaves/target/release/libcylinder_rig_leaves.a" -lpthread -ldl -lm
