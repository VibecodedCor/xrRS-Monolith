#!/bin/sh
# Proves that the rig notices mistakes: puts those of the file `mistakes`, one at a time, into a copy of the Rust code.
#     ./mistakes.sh [only those with this text]
cd "$(dirname "$0")" && ./build.sh || exit 1
export WORK=${WORK:-/tmp/avi-mistakes} FILMS=${FILMS:-6000}
mkdir -p "$WORK"
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" mistakes); file=avi.rs; what=${line%%|*}; expr=${line#*|}; at=$WORK/$1
mkdir -p "$at"
cp -r ../../src/films "$at/"
sed "$expr" "../../src/films/$file" > "$at/films/$file"
if [ -n "$expr" ] && cmp -s "../../src/films/$file" "$at/films/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$at RIG=$at/rig ./build.sh 2> "$at/log"; then echo "NOT BUILT    $what"; exit; fi
found=; seed=1
while [ $seed -le "$FILMS" ] && [ -z "$found" ]; do
	timeout 90 "$at/rig" 2000 $seed > "$at/out" 2> /dev/null; code=$?
	[ $code = 0 ] || found=$(grep -m1 DIFFERENT: "$at/out" || echo "ended with $code")
	seed=$((seed + 2000))
done
if [ -z "$expr" ]; then [ -z "$found" ] && echo "caught       nothing in an undamaged copy" || echo "BAD RIG      $found"
elif [ -n "$found" ]; then echo "caught       $what ($(echo "$found" | cut -c1-90))"; else echo "MISSED       $what"; fi
rm -rf "$at"
ONE
grep -nF -- "${1:-|}" mistakes | cut -d: -f1 | xargs -P "$(nproc)" -n1 sh "$WORK/one.sh" | tee "$WORK/all"
! grep -qv '^caught' "$WORK/all"
