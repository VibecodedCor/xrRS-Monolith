#!/bin/sh
# Builds the rig: the engine's reader before Rust with the giflib that it had, both from old commits, and the Rust reader.
#     CRATE  the folder src that has graphics/gif.rs (default: the real one), RIG  the program (default ./rig)
set -e
cd "$(dirname "$0")"
GEN=${GEN:-gen}; RIG=${RIG:-./rig}; CRATE=${CRATE:-../../src}
if [ ! -f "$GEN/old.a" ]; then
	mkdir -p "$GEN"
	for f in dgif_lib.c gif_err.c gifalloc.c gif_hash.c gif_hash.h gif_lib.h gif_lib_private.h openbsd-reallocarray.c; do
		git show "d04de7473:src/3rd party/giflib/$f" > "$GEN/$f"
	done
	git show 54bace475^:src/xrEngine/GIFResource.cpp > "$GEN/GIFResource.cpp"
	git show 54bace475^:src/xrEngine/GIFResource.h > "$GEN/GIFResource.h"
	# Numbers without a color were read from behind the palette. Rust leaves the pixel.
	# Words about a picture that are too short or too long were taken for a repetition of the last ones. Rust skips them.
	# Words about a picture that are too short or too long were taken for a repetition of the last ones. Rust skips them.
	sed -i -e 's/VERIFY(idx < colorMap->ColorCount);/if (idx >= colorMap->ColorCount) continue;/' -e '/Stream_Reader.h/d' \
		-e 's/code == GRAPHICS_EXT_FUNC_CODE/& \&\& ext[0] == 4/' "$GEN/GIFResource.cpp"
	[ "$(grep -c 'ColorCount) continue' "$GEN/GIFResource.cpp")" = 2 ]
	cp stdafx.h "$GEN/"
	(cd "$GEN" && gcc -O1 -w -c -I. dgif_lib.c gif_err.c gifalloc.c gif_hash.c openbsd-reallocarray.c && g++ -std=c++20 -O1 -w -c -I. GIFResource.cpp ../main.cpp && ar rcs old.a ./*.o)
fi
rm -rf "$RIG.src"; mkdir -p "$RIG.src"
cp "$CRATE/graphics/gif.rs" "$RIG.src/gif.rs"
echo "pub mod gif; pub mod file_system { #[path = \"$PWD/../../src/file_system/game.rs\"] pub mod game; }" > "$RIG.src/lib.rs"
rustc --edition 2021 --crate-type staticlib -O -C debug-assertions=on -A warnings -o "$RIG.a" "$RIG.src/lib.rs"
g++ -o "$RIG" -Wl,--whole-archive "$GEN/old.a" -Wl,--no-whole-archive "$RIG.a" -lpthread -ldl
