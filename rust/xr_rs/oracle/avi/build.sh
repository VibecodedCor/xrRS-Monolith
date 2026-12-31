#!/bin/sh
# Builds the rig: AVI films as they were played in C++, and those in Rust. Windows is a stand-in.
#     CRATE  the folder src with films (default: the real one), RIG  the program (default ./rig)
set -e
cd "$(dirname "$0")"
GEN=${GEN:-gen}; RIG=${RIG:-./rig}; CRATE=${CRATE:-../../src}; REAL=$PWD/../../src
if [ ! -f "$GEN/main.o" ] || [ main.cpp -nt "$GEN/main.o" ] || [ stdafx.h -nt "$GEN/main.o" ]; then
	mkdir -p "$GEN"
	for e in h cpp; do git show "b6f6b833:src/xrEngine/tntQAVI.$e" | tr -d '\r' > "$GEN/tntQAVI.$e"; done
	: > "$GEN/vfw.h"; : > "$GEN/mmsystem.h"
	# A packed format longer than 40 bytes went over what follows it.
	sed -i 's/BITMAPINFOHEADER m_biInFormat;/union { BITMAPINFOHEADER m_biInFormat; BYTE rig_room[64]; };/' "$GEN/tntQAVI.h"
	cp stdafx.h "$GEN/"
	# The C++ gives mmioDescend the names of parts where those of lists belong. As far as is known Windows then takes
	# whatever part comes next, which is the right one in ordinary files. The stand-in looks for what was meant.
	for f in "$GEN/tntQAVI.cpp" main.cpp; do g++ -std=c++20 -O1 -g -w -fpermissive -include cmath -include algorithm -c -I"$GEN" -o "$GEN/$(basename "$f" .cpp).o" "$f"; done
fi
rm -rf "$RIG.src"; mkdir -p "$RIG.src"
cp -r "$CRATE/films" "$RIG.src/films"
cat > "$RIG.src/lib.rs" <<END
#[path = "$REAL/math/mod.rs"] pub mod math;
#[path = "$REAL/windows_api.rs"] pub mod windows_api;
pub mod file_system { #[path = "$REAL/file_system/game.rs"] pub mod game; }
pub mod films;
pub mod sound { pub mod vorbis { #[path = "$REAL/sound/vorbis/ogg.rs"] pub mod ogg; } }
END
rustc --edition 2021 --crate-type staticlib -C opt-level=2 -C debug-assertions=on -A warnings -o "$RIG.a" "$RIG.src/lib.rs"
g++ -rdynamic -o "$RIG" "$GEN/main.o" "$GEN/tntQAVI.o" "$RIG.a" -lpthread -ldl -lm
