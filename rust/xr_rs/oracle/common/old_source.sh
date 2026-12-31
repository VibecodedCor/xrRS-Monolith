#!/bin/sh
# Prints a src folder that has xrCDB, xrCore, cl_intersect.h, Layers/xrRender, r4.cpp, r4_loader.cpp, and the reading of materials in Level_load.cpp, as they were before Rust
# took them over, for the rigs that compare with them or need them for something else. They come out of git once.
set -e
cd "$(dirname "$0")"
commit=8b49064a
to=gen/old_$commit
mkdir -p gen
exec 9> gen/lock; flock 9 # a rig may build its two sides at once
if [ ! -e "$to/src/xrCore/xr_trims.cpp" ] || [ ! -e "$to/src/Layers/xrRenderPC_R4/r4_loader.cpp" ]; then
	rm -rf "$to" "$to.new"
	mkdir -p "$to.new"
	git -C "$(git rev-parse --show-toplevel)" archive "$commit" src/xrCDB src/xrCore src/xrEngine/cl_intersect.h src/xrGame/Level_load.cpp src/Layers/xrRender src/Layers/xrRenderPC_R4/r4.cpp src/Layers/xrRenderPC_R4/r4_loader.cpp > "$to.tar"
	tar -xf "$to.tar" -C "$to.new"
	rm "$to.tar"
	mv "$to.new" "$to"
fi
echo "$PWD/$to/src"
