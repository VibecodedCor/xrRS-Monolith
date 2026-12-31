#!/bin/sh
# The rules of bodies (ph_rules.h, ph_rules.cpp), which much of xrPhysics asks, for rigs that compile parts of it.
#     ph_rules.sh <folder with xrPhysics, xrGame and xrCDB> [src folder to take them from]
# Then include "ph_rules_all.h" where the functions are wanted, after the types of the engine.
set -e
HERE=$(cd "$(dirname "$0")/.." && pwd)
SRC=${2:-$(cd "$HERE/../../../src" && pwd)}
mkdir -p "$1/xrPhysics" "$1/xrGame" "$1/xrCDB"
for f in xrPhysics/ph_rules.h xrPhysics/xr_rs_ph_rules.h xrGame/xr_rs_random.h xrGame/xr_rs_rules_answer.h xrGame/xr_rs_rules.h xrCDB/xr_rs_caught.h; do
	[ -e "$1/$f" ] || ln -s "$SRC/$f" "$1/$f"
done
[ -e "$1/xrCDB/xr_rs_tape.h" ] || sed 's/#include <intrin.h>/#include <x86intrin.h>/' "$SRC/xrCDB/xr_rs_tape.h" > "$1/xrCDB/xr_rs_tape.h"
# What the tape of check mode knows of rays, which no rule asks about
[ -e "$1/xrCDB/xr_collide_defs.h" ] || ln -s "$HERE/navigation/stub/collide_defs.h" "$1/xrCDB/xr_collide_defs.h"
{
	echo '#include "ph_rules.h"'
	# The classes that two bodies have for each other
	echo 'struct ph_rule_classes {'
	tr -d '\r' < "$SRC/xrPhysics/PHCollideValidator.h" | sed -n '/enum ETypeFlags/,/};/p'
	echo '};'
	for f in ERP_S CFM_S; do echo "#ifndef $f"; tr -d '\r' < "$SRC/xrPhysics/PhysicsCommon.h" | grep "^#define $f("; echo '#endif'; done
	tr -d '\r' < "$SRC/xrPhysics/ph_rules.cpp" | grep -v '^#include' | sed 's/CPHCollideValidator/ph_rule_classes/g'
} > "$1/xrPhysics/ph_rules_all.h"
