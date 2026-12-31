#!/bin/sh
# Prints a folder with src/xrCore as it was before the functions of its headers that the engine has no use for went out. The old
# C++ of the rigs needs some of them. It comes out of git once.
set -e
cd "$(dirname "$0")"
commit=ca51038d2
to=gen/maths_$commit
mkdir -p gen
exec 9> gen/lock_maths; flock 9 # a rig may build its two sides at once
if [ ! -d "$to" ]; then
	rm -rf "$to.new"
	mkdir -p "$to.new"
	git -C "$(git rev-parse --show-toplevel)" archive "$commit" src/xrCore > "$to.tar"
	tar -xf "$to.tar" -C "$to.new"
	rm "$to.tar"
	mv "$to.new/src/xrCore" "$to"
	rm -r "$to.new"
fi
echo "$PWD/$to"
