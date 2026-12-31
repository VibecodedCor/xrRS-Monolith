#!/bin/sh
# Prints a src folder of the engine as it was when src/Layers was still there, for the rigs that show the C++ of the renderer next to Rust. It
# comes out of git once.
set -e
cd "$(dirname "$0")"
commit=9ae0e9bcf
to=gen/last_$commit
mkdir -p gen
exec 9> gen/lock; flock 9 # a rig may build its two sides at once
if [ ! -e "$to/src" ]; then
	top=$(git rev-parse --show-toplevel)
	rm -rf "$to.new"
	mkdir -p "$to.new"
	git -C "$top" archive "$commit" src ':(exclude)src/3rd party' > "$to.tar"
	tar -xf "$to.tar" -C "$to.new"
	rm "$to.tar"
	# What Rust has changed since
	sed -i '/^	void (\*\(before\|after\))();/d; s/sizeof(XrRsCard) == 48/sizeof(XrRsCard) == 32/' "$to.new/src/Layers/xrRender/xr_rs_binding.h"
	sed -i 's/sizeof(CBackend) == 8784/sizeof(CBackend) == 8752/' "$to.new/src/Layers/xrRender/R_Backend_Runtime.cpp"
	ln -s "$top/src/3rd party" "$to.new/src/3rd party"
	mv "$to.new" "$to"
fi
echo "$PWD/$to/src"
