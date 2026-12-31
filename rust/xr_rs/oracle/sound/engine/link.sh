#!/bin/sh
# Builds the Rust side and links it to the C++ objects made by build.sh.
#   CRATE  xr_rs folder (default this one), RIG  program to write (default ./rig)
set -e
cd "$(dirname "$0")"
CRATE=${CRATE:-$(cd ../../.. && pwd)}
cargo build --release --quiet --lib --manifest-path "$CRATE/Cargo.toml"
${CXX:-g++} $SAN -o "${RIG:-rig}" gen/rig/*.o "$CRATE/target/release/libxr_rs.a" -lpthread -ldl -lm
