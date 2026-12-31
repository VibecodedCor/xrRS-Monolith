#!/bin/sh
# Builds the Rust side and links it to the C++ objects made by build.sh.
#   CRATE  xr_rs folder to test (default this one; mistakes.sh points it at damaged copies)
#   OUT    program to write (default ./tri_rig)
set -e
cd "$(dirname "$0")"
CRATE=${CRATE:-$(cd ../.. && pwd)}
(cd "$CRATE/oracle/physics_tri/leaves" && cargo build --release --quiet --lib)
# The stand-ins for ODE in main.cpp go before those that the crate has under the same names.
${CXX:-g++} $SAN -Wl,--allow-multiple-definition -o "${OUT:-tri_rig}" gen/cpp/*.o "$CRATE/oracle/physics_tri/leaves/target/release/libtri_rig_leaves.a" -lpthread -ldl -lm
