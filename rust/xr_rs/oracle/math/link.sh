#!/bin/sh
# Builds the Rust side and links it to the C++ objects made by build.sh.
#   CRATE  xr_rs folder to test (default this one; mistakes.sh points it at damaged copies)
#   OUT    program to write (default ./math_rig)
set -e
cd "$(dirname "$0")"
CRATE=${CRATE:-$(cd ../.. && pwd)}
(cd "$CRATE/oracle/math/leaves" && cargo build --release --quiet --lib)
${CXX:-g++} $SAN -o "${OUT:-math_rig}" gen/cpp/*.o "$CRATE/oracle/math/leaves/target/release/libmath_rig_leaves.a" -lpthread -ldl -lm
