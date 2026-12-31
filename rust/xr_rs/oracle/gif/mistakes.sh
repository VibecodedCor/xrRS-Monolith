#!/bin/sh
# Proves that the rig notices mistakes: puts those of the file `mistakes`, one at a time, into a copy of gif.rs.
#     ./mistakes.sh [only those with this text]
cd "$(dirname "$0")" && ./build.sh || exit 1
export WORK=${WORK:-/tmp/gif-mistakes}
mkdir -p "$WORK"
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" mistakes); what=${line%%|*}; expr=${line#*|}; at=$WORK/$1
mkdir -p "$at/graphics"
sed "$expr" ../../src/graphics/gif.rs > "$at/graphics/gif.rs"
if [ -n "$expr" ] && cmp -s ../../src/graphics/gif.rs "$at/graphics/gif.rs"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$at RIG=$at/rig ./build.sh 2> "$at/log"; then echo "NOT BUILT    $what"; exit; fi
if timeout 60 "$at/rig" 1500 1 > "$at/out" 2>&1; then found=; else found=1; fi
if [ -z "$expr" ]; then [ -z "$found" ] && echo "caught       nothing in an undamaged copy" || echo "BAD RIG"
elif [ -n "$found" ]; then echo "caught       $what"; else echo "MISSED       $what"; fi
rm -rf "$at"
ONE
grep -nF -- "${1:-|}" mistakes | cut -d: -f1 | xargs -P "$(nproc)" -n1 sh "$WORK/one.sh" | sort | tee "$WORK/all"
! grep -qv '^caught' "$WORK/all"
