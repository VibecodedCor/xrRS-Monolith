#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the scenes to differ. Fails if any mistake gets through. One copy stays undamaged, to
# see that the rig does not find fault with everything.
#
#     ./mistakes.sh <piece> [only the mistakes in mistakes.<piece> whose line has this text]
set -e
cd "$(dirname "$0")"
export PIECE=$1 WORK=${WORK:-/tmp/$1-mistakes} SCENES=${SCENES:-300} STEPS=300
# The folder with the mistakes, and what else of the crate it needs
rust=$(python3 prepare.py "$PIECE")
export DIR=${rust%% *} NEEDS=${rust#* }
PLAYS="rust check"; [ -z "$(python3 prepare.py "$PIECE" original)" ] || PLAYS=rust
export PLAYS
rm -rf "$WORK"
mkdir -p "$WORK"
[ -n "$BUILT" ] || ./build.sh "$PIECE"

# A star behind it: the game would go on just the same, so only the check mode can tell.
# One mistake: file | what is changed | sed expression. A file with a folder is one of src, without it is one of the piece.
# A line such as @items/finder.rs|pub fn read|cfg(test) stands for all that ../mutants.py makes up from there to there, one with @@
# for all that it asks of sounds, particles and lights.
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
file=${line%%|*}; line=${line#*|}; what=${line%%|*}; expr=${line#*|}
case $file in ../*) path=${file#../} ;; */*) path=$file ;; *) path=$DIR/$file ;; esac
# Each worker keeps its copy, so that only what changed is built again.
crate=$WORK/worker$SLOT
if [ ! -d "$crate" ]; then
	mkdir -p "$crate/scenes"
	cp -r ../../Cargo.toml ../../Cargo.lock ../../src "$crate/"
	# Only what this code needs, to build faster.
	printf 'pub mod %s;\n' $(python3 ../modules.py math num $NEEDS $DIR) > "$crate/src/lib.rs"
	sed -n '/^pub const .*ABI/p; /^#\[no_mangle\]/{N; /xr_rs_abi_version/{:more; N; /\n}/!b more; p}}' "$crate/src/ffi.rs" >> "$crate/src/lib.rs"
fi
rm -f "$crate/rig"
sed "$expr" "../../src/$path" > "$crate/src/$path"
trap 'cp "../../src/$path" "$crate/src/$path"' EXIT
if [ -n "$expr" ] && cmp -s "../../src/$path" "$crate/src/$path"; then echo "NOT APPLIED  $file: $what"; exit; fi
if ! CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 \
	CARGO_PROFILE_RELEASE_INCREMENTAL=true CRATE=$crate RIG=$crate/rig ./link.sh "$PIECE" 2> "$crate/log"; then echo "NOT BUILT    $file: $what"; exit; fi
# The mode that plays with the Rust, and the one that compares inside the game, must both notice.
result=; missed=
for mode in $PLAYS; do
	seed=0; found=
	while [ $seed -lt "$SCENES" ] && [ -z "$found" ]; do
		seed=$((seed + 1))
		found=$(OUT=$crate/scenes RIG=$crate/rig MODES=$mode timeout 20 sh scene.sh $seed) || found="DIFFERENT seed $seed: it hangs"
		case $found in
		same* | crash*) found= ;;
		DIFFERENT*) ;;
		*) echo "BAD RIG      $file: $what: $found"; exit ;;
		esac
	done
	rm -rf "$crate/scenes/"*
	[ -n "$found" ] && result="$result, $mode in scene $seed" || missed="$missed, $mode"
done
if [ -z "$expr" ]; then
	if [ -z "$result" ]; then echo "caught       nothing in an undamaged copy, as it should be"; else echo "BAD RIG      $what:$result"; fi
elif [ -z "$missed" ]; then echo "caught       $file: $what (${result#, })"
elif [ "$missed" = ", rust" ] && [ "${what%\*}" != "$what" ]; then echo "caught       $file: $what (${result#, })"
elif [ "$missed" = ", check" ] && [ "${what%+}" != "$what" ]; then echo "caught       $file: $what (${result#, })"
elif [ -n "$result" ]; then echo "caught once  $file: $what (${result#, }; not by${missed#,})"
else echo "MISSED       $file: $what"; fi
ONE
while IFS= read -r line; do
	case $line in
	@*) case $line in @@*) kind=--doors; line=${line#@} ;; *) kind=--texts ;; esac
		IFS='|' read -r file from to <<-LINES
			${line#@}
			LINES
		python3 ../mutants.py "$file" "$from" "$to" $kind ;;
	*) printf '%s\n' "$line" ;;
	esac
done < "mistakes.$PIECE" > "$WORK/list"
[ -z "$2" ] || { { head -1 "$WORK/list"; tail -n +2 "$WORK/list" | grep -F -- "$2"; } > "$WORK/list2" || true; mv "$WORK/list2" "$WORK/list"; }
total=$(wc -l < "$WORK/list")
seq "$total" | xargs --process-slot-var=SLOT -P "${WORKERS:-$(nproc)}" -I{} sh "$WORK/one.sh" {} | tee "$WORK/result"
caught=$(grep -c '^caught  ' "$WORK/result" || true)
echo "$caught of $total copies answered as they should (one of them undamaged)"
[ "$caught" -eq "$total" ]
