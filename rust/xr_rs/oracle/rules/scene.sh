#!/bin/sh
# Plays one scene in all modes: ./scene.sh <seed>, with PIECE, OUT and STEPS set by run.sh.
#   MODES  rust, check, off, old (default: what is there)
RIG=${RIG:-gen/$PIECE/rig}
base=$OUT/$1
gen/$PIECE/plain "$1" "$STEPS" > "$base.plain" 2> /dev/null
code=$?
# A crash of the original that crashes.<piece> explains
[ $code -ne 139 ] || [ ! -f "crashes.$PIECE" ] || { echo "crash $1"; exit; }
[ $code -eq 0 ] || { echo "BROKEN seed $1: the plain C++ ended with $code"; exit; }
[ -n "$MODES" ] || { MODES="rust check off"; [ ! -x gen/$PIECE/old ] || MODES="$MODES old"; }
for mode in $MODES; do
	case $mode in
	rust) "$RIG" "$1" "$STEPS" ;;
	check) "$RIG" "$1" "$STEPS" -xr_rs_${PIECE}_check ;;
	off) "$RIG" "$1" "$STEPS" -xr_rs_${PIECE}_off ;;
	old) gen/$PIECE/old "$1" "$STEPS" ;;
	esac > "$base.out" 2> "$base.$mode"
	if ! cmp -s "$base.plain" "$base.out"; then
		echo "DIFFERENT seed $1, $mode: line $(cmp "$base.plain" "$base.out" 2>&1 | sed 's/.*line //')"
		exit
	fi
	if grep -q "DIFFERS" "$base.$mode"; then
		echo "DIFFERENT seed $1, $mode: $(grep -m1 DIFFERS "$base.$mode")"
		exit
	fi
done
rm -f "$base.plain" "$base.out"
echo "same $1"
