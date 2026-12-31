#!/bin/sh
# Builds one piece of the game's rules from its real source files with g++, twice: `plain` is the C++
# alone, `rig` is what the game gets, with the Rust linked in. Both go to gen/<piece>. A piece with an
# ORIGINAL in pieces/<piece>.py has no C++ in the engine any more: `plain` is made from that commit.
#     ./build.sh living
# With a JOINED there, `rig` is made from that commit too: the engine's side has since become something the
# rig can't build, while the Rust that is linked in is always today's.
#   OLD    engine source from before the hook-up; adds `old`, to see that the C++ is still the same
#   CRATE  xr_rs folder to link (default this one)
#   RUSTLIB  the library to link `plain` with, if it needs one and there is one already
set -e
cd "$(dirname "$0")"
PIECE=$1
SRC=$(../common/last_layers.sh)
G=$PWD/gen/$PIECE
rm -rf "$G"
mkdir -p "$G"
# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build.
FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fno-access-control -ffp-contract=off -msse2 -mfpmath=sse -DNDEBUG $SAN"
objects() { # source tree, name, flags
	python3 prepare.py "$PIECE" "$1" "$G/$2"
	for f in "$G/$2"/game/*.cpp "$PIECE.cpp"; do echo "$f"; done | xargs -P "$(nproc)" -I{} sh -c '
		${CXX:-g++} '"$FLAGS $3 -I$G/$2/game -I$G/$2/xrCore"' -c -o "'"$G/$2"'/$(basename {} .cpp).o" {}' > "$G/$2.log" 2>&1 ||
		{ grep -A4 "error" "$G/$2.log" | head -${LINES_SHOWN:-60}; exit 1; }
}
unpack() { # commit, name
	mkdir -p "$G/$2"
	git -C "$(git rev-parse --show-toplevel)" archive "$1" src/xrGame src/xrServerEntities src/xrCDB src/xrCore src/xrEngine src/Include src/xrPhysics | tar xf - -C "$G/$2"
}
JOINED=$(python3 prepare.py "$PIECE" joined)
TODAY=$SRC
if [ -n "$JOINED" ]; then
	TODAY=$G/joined/src
	unpack "$JOINED" joined
fi
ORIGINAL=$(python3 prepare.py "$PIECE" original)
PLAIN=$TODAY
if [ -n "$ORIGINAL" ]; then
	PLAIN=$G/original/src
	unpack "$ORIGINAL" original
fi
objects "$PLAIN" cpp ""
RUST=
if [ -n "$(python3 prepare.py "$PIECE" plain)" ]; then
	[ -n "$RUSTLIB" ] || cargo build --release --quiet --lib --manifest-path ../../Cargo.toml
	RUST="${RUSTLIB:-../../target/release/libxr_rs.a} -lpthread -ldl -lm"
fi
${CXX:-g++} $SAN -Wl,--allow-multiple-definition -o "$G/plain" "$G"/cpp/*.o $RUST
if [ -n "$OLD" ]; then
	objects "$OLD" before ""
	${CXX:-g++} $SAN -o "$G/old" "$G"/before/*.o
fi
objects "$TODAY" rust "-DXR_USE_RUST"
./link.sh "$PIECE"
# What was unpacked is large, and only the compiler needs it.
rm -rf "$G/original" "$G/joined"
