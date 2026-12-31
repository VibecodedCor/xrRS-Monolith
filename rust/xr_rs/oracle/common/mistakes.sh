#!/bin/sh
# Used by the mistakes.sh of some rigs. Proves that a rig notices mistakes: puts one small mistake at
# a time into a copy of the Rust code and expects the rig to fail in both modes. Fails if any gets
# through. MODES: "only" for a rig without modes.
#
#     common/mistakes.sh <folder of the rig> <program> "<arguments>" "<modules of src/lib.rs>" [numbers of mistakes]
#
# A rig with a trim.sh takes out of the copy itself what it does not use, which builds faster.
# WORKERS: how many at the same time, if there is little memory (default: one per core)
# The rig's file "mistakes" has one per line: file in src|what|sed expression
set -e
RIG=$(cd "$1" && pwd); PROGRAM=$2; ARGS=$3; MODULES=$4; shift 4
export RIG PROGRAM ARGS MODULES WORK="${WORK:-/tmp/$(basename "$RIG")-mistakes}"
rm -rf "$WORK"
mkdir -p "$WORK"
cd "$RIG"
MODULES=$(python3 ../modules.py $MODULES) # with those that they use
./build.sh
# Without a mistake there must be no difference, or every mistake would look noticed.
program="./$PROGRAM"
[ -e "$program" ] || { program=$WORK/unchanged; OUT=$program ./link.sh; } # some rigs make it only for this
for mode in ${MODES:-rust check}; do
	"$program" $([ "$mode" = only ] || echo $mode) $ARGS > "$WORK/unchanged.log" 2>&1 || { tail -5 "$WORK/unchanged.log"; echo "The rig fails without a mistake (mode $mode)"; exit 1; }
done
rm -f "$WORK"/unchanged*
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" mistakes)
file=${line%%|*}; line=${line#*|}; what=${line%%|*}; expr=${line#*|}
# Each worker keeps its copy and what it has built, and puts back the file that the last mistake was in. The file is written
# anew, so that cargo sees it.
crate=$WORK/worker$SLOT
if [ -e "$crate/last" ]; then
	last=$(cat "$crate/last"); cp "../../src/$last" "$crate/src/$last"
else
	mkdir -p "$crate"
	cp -r ../../Cargo.toml ../../Cargo.lock ../../src "$crate/"
	# Only what the rig uses: the rest takes long to build.
	{ printf 'pub mod %s;\n' $MODULES; case " $MODULES " in *" ffi "*) ;; *) echo '#[no_mangle] pub extern "C" fn xr_rs_abi_version() -> u32 { 0 }';; esac; } > "$crate/src/lib.rs"
	rm -rf "$crate/src/bin"
	[ ! -e trim.sh ] || ./trim.sh "$crate"
fi
echo "$file" > "$crate/last"
export CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 CARGO_PROFILE_RELEASE_DEBUG=0
sed -i "$expr" "$crate/src/$file"
if cmp -s "../../src/$file" "$crate/src/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CARGO_TARGET_DIR=$crate/target CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
for mode in ${MODES:-rust check}; do
	# In check mode the game goes on with what the C++ made.
	# And some results only check mode looks at.
	case "$mode $what" in "check default mode only:"*|"rust check mode only:"*) continue;; esac
	result=0; STOP=1 timeout "${SECONDS_EACH:-100}" "$crate/rig" $([ "$mode" = only ] || echo $mode) $ARGS > "$crate/$mode.txt" 2>&1 || result=$?
	case $result in 0) echo "MISSED       $what (mode $mode)";; 124) echo "caught       $what (mode $mode, it did not end)";; *) echo "caught       $what (mode $mode)";; esac
done
rm -f "$crate/rig"
ONE
{ [ $# -gt 0 ] && printf '%s\n' "$@" || seq "$(wc -l < mistakes)"; } | xargs -P "${WORKERS:-$(nproc)}" --process-slot-var=SLOT -I{} sh "$WORK/one.sh" {} | tee "$WORK/result"
rm -rf "$WORK"/worker*/target
! grep -v "^caught" "$WORK/result" > /dev/null
