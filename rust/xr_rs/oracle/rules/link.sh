#!/bin/sh
# Builds the Rust side and links it to the C++ objects made by build.sh: ./link.sh <piece>
#   CRATE  xr_rs folder (default this one), RUSTLIB  the library if there is one already, RIG  program to write (default gen/<piece>/rig)
set -e
cd "$(dirname "$0")"
CRATE=${CRATE:-$(cd ../.. && pwd)}
../common/settings.sh "gen/$1/rust/settings.o"
TARGET=${CARGO_TARGET_DIR:-$CRATE/target}
LIB=${RUSTLIB:-$TARGET/release/libxr_rs.a}
[ -n "$RUSTLIB" ] || cargo build --release --quiet --lib --manifest-path "$CRATE/Cargo.toml"
# Stand-ins for ODE in a rig go before those that the crate has under the same names.
${CXX:-g++} $SAN -Wl,--allow-multiple-definition -o "${RIG:-gen/$1/rig}" "gen/$1"/rust/*.o "$LIB" -lpthread -ldl -lm
