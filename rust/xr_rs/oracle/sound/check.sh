#!/bin/sh
# Compares the Rust environment code with the engine's C++ on a large recording.
#
#     ./check.sh [first seed] [seeds] [library files] [blend calls] [real sEnvironment.xr]
set -e
cd "$(dirname "$0")"
FIRST=${1:-1}; SEEDS=${2:-1}; FILES=${3:-100000}; BLENDS=${4:-300000}; REAL=$5
CARGO=${CARGO:-$HOME/.cargo/bin/cargo.exe}
[ -x ./oracle.exe ] || ./build.sh
s=$FIRST
while [ $s -lt $((FIRST + SEEDS)) ]; do
	./oracle.exe big.bin $s $FILES $BLENDS ${REAL:+"$REAL"}
	echo "seed $s:"
	XR_SOUND_ORACLE="$(cygpath -m "$PWD")/big.bin" "$CARGO" test --release --quiet --manifest-path ../../Cargo.toml \
		--test sound_oracle -- --nocapture same_as_the_engine
	s=$((s + 1))
done
rm -f big.bin
