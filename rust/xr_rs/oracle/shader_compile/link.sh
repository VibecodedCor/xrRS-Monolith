#!/bin/sh
# Builds the Rust side and links it to the C++ objects made by build.sh.
#   CRATE  xr_rs folder to test (default this one; mistakes.sh points it at damaged copies)
#   OUT    program to write (default ./shader_compile_rig)
set -e
cd "$(dirname "$0")"
CRATE=${CRATE:-$(cd ../.. && pwd)}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$CRATE/target}
(cd "$CRATE" && cargo build --release --quiet --lib)
${CXX:-g++} -o "${OUT:-shader_compile_rig}" gen/cpp/*.o "$CARGO_TARGET_DIR/release/libxr_rs.a" -lpthread -ldl -lm
