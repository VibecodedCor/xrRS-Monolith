#!/bin/bash
# Prints the folder with libogg, libvorbis and libtheora in C, as the engine had them (sdk/include). Taken out of git once.
cd "$(dirname "$0")"
to=$PWD/../target/xiph
[ -d "$to/sdk/include/theora" ] || { mkdir -p "$to" && (cd ../../.. && git archive 87174b844 sdk/include/ogg sdk/include/vorbis sdk/include/theora) | tar x -C "$to"; }
echo "$to/sdk/include"
