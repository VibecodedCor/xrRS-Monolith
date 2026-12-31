#!/bin/sh
# Builds libogg and libvorbis from the repository (decoder and encoder) with gcc, and the rig with the
# Rust linked in.
#   CRATE  xr_rs folder to link (default this one; mistakes.sh points it at damaged copies)
#   RIG    the program to write (default ./rig)
#   ONLY_RUST=1  keeps the C as it is
set -e
cd "$(dirname "$0")"
SDK=$(bash ../xiph.sh)
G=$PWD/gen
CRATE=${CRATE:-$(cd ../.. && pwd)}
RIG=${RIG:-$PWD/rig}
# The same arithmetic as the engine's x64 build: no fused multiply-add, no x87. Strict C99, because
# there, as with the Microsoft headers, math.h has no M_PI, and os.h brings its own.
FLAGS="-O2 -g -w -ffp-contract=off -msse2 -mfpmath=sse -fno-strict-aliasing $SAN"
if [ -z "$ONLY_RUST" ]; then
	rm -rf "$G"
	mkdir -p "$G"
	python3 prepare.py "$SDK" "$G"
	for f in "$G"/lib/*.c "$G"/ogg/*.c; do echo "$f"; done |
		G="$G" FLAGS="$FLAGS" xargs -P "$(nproc)" -I{} sh -c 'gcc -std=c99 -DHAVE_ALLOCA_H $FLAGS -I"$G/inc" -I"$G/lib" -c -o "$G/$(basename "$1" .c).o" "$1"' - {}
	g++ -std=c++17 $FLAGS -I"$G/inc" -c -o "$G/main.o" main.cpp
fi
# Only the decoder, to build faster. It uses nothing else of the crate.
T=${TARGET:-$G/crate}
mkdir -p "$T/src"
cp "$CRATE/Cargo.toml" "$CRATE/Cargo.lock" "$T/"
printf '\n[workspace]\n' >> "$T/Cargo.toml"
rm -rf "$T/src/vorbis"
cp -r "$CRATE/src/sound/vorbis" "$CRATE/src/sound/vorbis.rs" "$T/src/"
cp ffi.rs "$T/src/"
printf 'pub mod ffi;\npub mod vorbis;\n' > "$T/src/lib.rs"
cargo build --release --quiet --lib --manifest-path "$T/Cargo.toml" --target-dir "$T/target" < /dev/null
g++ $SAN -o "$RIG" "$G"/*.o "$T/target/release/libxr_rs.a" -lpthread -ldl -lm
