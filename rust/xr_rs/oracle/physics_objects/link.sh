#!/bin/sh
# Builds the Rust side and links it to the C++ objects made by build.sh.
#   CRATE  xr_rs folder to test (default this one; mistakes.sh points it at damaged copies)
#   OUT    program to write (default ./objects_rig)
set -e
cd "$(dirname "$0")"
CRATE=${CRATE:-$(cd ../.. && pwd)}
(cd "$CRATE" && cargo build --release --quiet --lib)
${CXX:-g++} $SAN -Wl,--gc-sections,--allow-multiple-definition -o "${OUT:-objects_rig}" gen/cpp/then.o gen/cpp/now/*.o "$CRATE/target/release/libxr_rs.a" -lpthread -ldl -lm
