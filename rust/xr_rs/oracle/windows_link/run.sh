#!/bin/bash
# Links all of Rust with its unit tests as one Windows program, as `cargo check` does not: a name that Rust has twice, or one that it
# asks for and that is nowhere in the C++, shows up here and not first in Visual Studio.
# Needs: g++-mingw-w64-x86-64-posix, rustup target add x86_64-pc-windows-gnu
set -e -o pipefail
cd "$(dirname "$0")/../.."
OUT=$(mktemp -d /tmp/windows_link.XXXX)
trap 'rm -rf "$OUT"' EXIT
# What Rust still asks of C++ and of libraries gets bodies that fail, once the linker has named it.
STUBS=$PWD/target/windows_link_stubs.o
[ -e "$STUBS" ] || echo | x86_64-w64-mingw32-as -o "$STUBS"
names() { x86_64-w64-mingw32-nm "$STUBS" | sed 's/.* //; /^\./d'; }
build() { cargo rustc --lib --profile test --target x86_64-pc-windows-gnu -- -C link-arg="$STUBS" > "$OUT/build.txt" 2>&1; }
build || {
	asked=$(sed -n "s/.*undefined reference to \`\([^']*\)'.*/\1/p" "$OUT/build.txt")
	[ -n "$asked" ] && { names; echo "$asked"; } | sort -u | sed '1i .text
		s/.*/.globl "&"\n"&": ud2/' | x86_64-w64-mingw32-as -o "$OUT/stubs.o" && mv "$OUT/stubs.o" "$STUBS" && build
} || { grep -m5 -A5 "^error" "$OUT/build.txt" | cut -c1-300; exit 1; }
names | grep -v "ImGui\|ImPlot\|ImFont\|ImDraw" > "$OUT/names"
# (The names of Visual Studio are those that ../compile_check looks for.)
failed=0
for name in $(grep '^xr_\|^XR_' "$OUT/names"); do
	grep -rqw --include=*.cpp --include=*.c -- "$name" ../../src || { echo "FAILED: no C++ has $name"; failed=1; }
done
echo "Rust links. It asks for $(names | wc -l) names: $(grep -c '^xr_\|^XR_' "$OUT/names") functions of our C++, the rest from libraries and Dear ImGui"
exit $failed
