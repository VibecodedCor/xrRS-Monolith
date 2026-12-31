# What the build scripts of the rigs for ODE (physics_ode_*) share. They source this in their folder.
#   CXX    compiler (default g++, version 12 or later)
#   QUICK  set: keep the maths headers copied last time
#
# ODE as it was when all of it was still C++ (commit $THEN) is compiled with "then_" in front of every name. The names
# without that are in Rust.
THEN=8b49064a
SRC=$(cd ../../../../src && pwd)
[ -d ../math/gen/cpp ] && [ -n "$QUICK" ] || ../math/build.sh # for its copy of the engine's maths headers
G=gen/cpp
O="$PWD/$G/faces/3rd party/ode" # its headers as the last C++ of the engine saw them
COMMON=$(cd ../physics_ode && pwd)
rm -rf "$G"
mkdir -p "$G/xrCDB" "$G/xrCore" "$G/xrPhysics" "$G/3rd party" "$G/then" "$G/now"
mkdir "$G/original" "$G/faces"
git -C "$SRC" archive 87174b844 "3rd party/ode" | tar -x -C "$G/faces"
ln -s "$O" "$G/3rd party/"
git -C "$SRC" archive $THEN "3rd party/ode/ode/src" "3rd party/ode/include" | tar -x -C "$G/original"
OLD_O="$G/original/3rd party/ode"
ln -s "$SRC/xrCDB/xr_rs_check.h" "$G/xrCDB/"
ln -s ../../../../math/gen/cpp "$G/xrCore/math"
ln -s "$PWD/../cdb/stub/xr_rs.h" "$G/xrCore/xr_rs.h"
ln -s "$COMMON/stub/stdafx.h" "$COMMON/rig.h" "$COMMON/rig_main.h" "$COMMON/outside.h" "$G/xrPhysics/"

# functions <file> <names>: these functions of a file that needs too much of the engine, all that have the name
functions() {
	file=$1; shift
	awk -v names="$*" 'BEGIN {n = split(names, name, " ")}
		!on && /\/\*/ {comment = 1}
		/\*\// {comment = 0}
		!on && !comment && /^[A-Za-z]/ && !/;$/ {for (i = 1; i <= n; i++) if (match($0, "(^|[^A-Za-z0-9_])" name[i] "\\(")) {on = 1; found += !(i in seen); seen[i]}}
		on {print}
		on && /^}/ {on = 0; print ""}
		END {exit found != n}' "$file" || { echo "not all found in $file" >&2; exit 1; }
}

# compile [lines "object|source|flags"]: the old ODE, the rig's main.cpp and what the lines say
compile() {
	# No fused multiply-add and no x87: the same arithmetic as the engine's x64 build. ode.h is what
	# ODE gets from Microsoft's compiler and project file. Rust has 0 where cullPoints() reads a
	# number that it never set.
	FLAGS="-O2 -g -w -fno-strict-aliasing -fwrapv -ffp-contract=off -ffunction-sections -msse2 -mfpmath=sse -ftrivial-auto-var-init=zero $SAN"
	ODE="$FLAGS -include $COMMON/stub/ode.h"
	export FLAGS ODE G O OLD_O
	{
		for f in mass.cpp rotation.cpp odemath.cpp matrix.cpp fastdot.c fastldlt.c fastlsolve.c fastltsolve.c \
			collision_std.cpp collision_util.cpp memory.cpp lcp.cpp \
			step.cpp quickstep.cpp util.cpp ode.cpp joint.cpp obstack.cpp \
			collision_kernel.cpp collision_space.cpp collision_transform.cpp collision_quadtreespace.cpp; do
			echo "$G/then/$f.o|$OLD_O/ode/src/$f|"
		done
		echo "$G/now/main.o|main.cpp|-DXR_USE_RUST -fno-operator-names -I$G/xrPhysics -I$G/xrCore"
		for line; do echo "$line"; done
	} > "$G/files.txt"
	seq "$(wc -l < "$G/files.txt")" | xargs -P "$(nproc)" -n 1 sh -c '
		IFS="|"; line=$(sed -n "$1p" "$G/files.txt"); set -- $line; unset IFS
		case $1 in */main.o|*/PH*.o) flags=$FLAGS;; *) flags=$ODE;; esac
		case $2 in *.c) language="-x c";; *) language="-std=c++17 -fpermissive";; esac
		case $2 in "$O"*) ;; "$OLD_O"*) O=$OLD_O;; *) O=$G;; esac # only ODE itself finds <ode/...>
		${CXX:-g++} $flags $language $3 -I"$O/include" -I"$G" -c -o "$1" "$2"' sh
	# Without groups: else the linker takes a class's inline functions from only one of the two.
	ld -r --force-group-allocation -o "$G/then.o" "$G"/then/*.o
	nm --defined-only -g "$G/then.o" | awk '{print $3 " then_" $3}' > "$G/names"
	objcopy --redefine-syms="$G/names" "$G/then.o"
}
