#!/bin/sh
# Builds the rig: the engine's films as they were in C++, with libogg and libtheora of the sdk, and those in Rust.
#     CRATE  the folder src with films (default: the real one), RIG  the program (default ./rig)
set -e
cd "$(dirname "$0")"
GEN=${GEN:-gen}; RIG=${RIG:-./rig}; CRATE=${CRATE:-../../src}; REAL=$PWD/../../src
if [ ! -f "$GEN/old.a" ]; then
	mkdir -p "$GEN/o"
	for f in Stream Surface; do for e in h cpp; do
		git show "a80a0f32b^:src/xrEngine/xrTheora_$f.$e" | tr -d '\r' > "$GEN/xrtheora_$(echo $f | tr S s).$e"
	done; done
	# A film with only one key picture was a division by zero.
	sed -i -e '/Stream_Reader.h/d' -e 's/t_frame % key_rate/(key_rate ? t_frame % key_rate : t_frame)/' "$GEN"/xrtheora_*
	# Without a single good picture it read from nowhere.
	sed -i 's/^\tVERIFY(m_rgb);$/	if (!m_rgb->CurrentFrame()->y || (m_alpha \&\& !m_alpha->CurrentFrame()->y)) throw 1;/' "$GEN/xrtheora_surface.cpp"
	# At the end of a film that lost pictures it waited for more for ever.
	perl -0pi -e 's/(yet for somebody\. Grab another page\s*if \(ReadData\(\)\)\s*\{.*?\n\t*\})/$1 else throw 2;/s' "$GEN/xrtheora_stream.cpp"
	grep -q 'throw 2' "$GEN/xrtheora_stream.cpp"
	grep -q 'throw 1' "$GEN/xrtheora_surface.cpp"
	cp stdafx.h "$GEN/"
	S=$(bash ../xiph.sh)
	mkdir -p "$GEN/ogg" # what configure would write
	printf "#include <stdint.h>\ntypedef int16_t ogg_int16_t; typedef uint16_t ogg_uint16_t; typedef int32_t ogg_int32_t; typedef uint32_t ogg_uint32_t; typedef int64_t ogg_int64_t; typedef uint64_t ogg_uint64_t;\n" > "$GEN/ogg/config_types.h"
	(cd "$GEN/o" && ls "$S"/theora/lib/*.c "$S"/ogg/src/*.c | grep -v 'encoder_disabled\|info.c$'  | xargs -P "$(nproc)" -n 4 gcc -O2 -w -c -I.. -I"$S" -I"$S/theora/lib" -I"$S/theora")
	for f in info decinfo encinfo; do sed '/^[a-z].*th_comment_/s/,char/,const char/g' "$S/theora/lib/$f.c" > "$GEN/$f.c"; gcc -O2 -w -c -I"$GEN" -I"$S" -I"$S/theora/lib" -o "$GEN/o/$f.o" "$GEN/$f.c"; done
	for f in "$GEN/xrtheora_stream.cpp" "$GEN/xrtheora_surface.cpp" main.cpp; do
		g++ -std=c++20 -O1 -fno-lifetime-dse -w -fpermissive -include cmath -c -I"$GEN" -I"$S" -o "$GEN/o/$(basename "$f").o" "$f"
	done
	ar rcs "$GEN/old.a" "$GEN"/o/*.o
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
rustc --edition 2021 --crate-type staticlib -C opt-level=3 -C debug-assertions=${ASSERT:-on} -A warnings -o "$RIG.a" "$RIG.src/lib.rs"
# libtheora hands out a picture from anywhere when none was good yet: from nowhere here, which the rig sees.
g++ -o "$RIG" -Wl,--wrap=malloc -Wl,--whole-archive "$GEN/old.a" -Wl,--no-whole-archive "$RIG.a" -lpthread -ldl -lm
