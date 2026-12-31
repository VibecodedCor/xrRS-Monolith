# What the rigs that build most of xrPhysics share (physics_world, physics_objects). They source this in their folder, after
# ../physics_ode/common.sh. MORE has more files of xrPhysics that they need, without their
# endings, STUBS more stand-ins, NOT those of ../physics_world that are not wanted, FILES what is compiled by itself on both sides (or on one, if the other has none), FIXED headers that g++ does not take
# as they are, NAMES headers that are asked for in one more spelling, EMPTY has headers that they include but do not need, REAL those that they
# need from other folders of the engine, GAME files of xrGame (as they were if they are in original/xrGame already) and GAME_EMPTY what those include but do not need, DEFINES goes to the compiler, REPAIRS has patches for crashes that the C++ had.
MATHS=$(../common/maths.sh)
git -C "$SRC" archive $THEN xrPhysics xrGame/xr_rs_random.h xrGame/xr_rs_rules_answer.h xrGame/xr_rs_rules.h xrCDB/xr_rs_caught.h xrCDB/xr_rs_tape.h xrCDB/xr_rs_check.h | tar -x -C "$G/original"
for f in $REPAIRS; do patch -s -p1 -d "$G/original" < "$f"; done
# Nobody asks these any more, and SPHNetState has lost what they call.
sed -i 's/state\.net_Export(P)/P.w(\&state, sizeof state)/; s/state\.net_Import(P)/P.r(\&state, sizeof state)/' "$G/original/xrPhysics/PHElementNetState.cpp"
# Only Microsoft's compiler glues a name and a bracket together, and lets a variable have the name of a template parameter.
T="$G/original/xrPhysics/tri-colliderknoopc"
sed -i 's/template <class T>/template <class P>/; s/T primitive,/P primitive,/' "$T/dSortTriPrimitive.h"
sed -i 's/^static enum/enum/' "$G/original/xrPhysics/GeometryBits.cpp"
sed -i 's/spoint##\[/spoint[/' "$T/dTriBox.cpp"
sed -i 's/tri-colliderKNoOPC\\/tri-colliderknoopc\//' "$G/original/xrPhysics"/*.cpp
sed -i "1i #pragma once" "$T/dTriList.h" "$G/original/xrPhysics/PHElementInline.h"

# side <then or now> <folder with xrPhysics' files> <folder with ODE>: what the C++ of one side sees
side() {
	S=$G/side_$1
	P=$S/xrPhysics
	mkdir -p "$P" "$S/xrCore" "$S/xrCDB" "$S/xrEngine" "$S/xrGame" "$S/xrServerEntities" "$S/3rd party" "$S/Include/xrRender"
	ln -s "$3" "$S/3rd party/ode"
	[ "$1" = now ] || ln -s "$PWD/$G/original/xrCDB/xr_rs_check.h" "$S/xrCDB/"
	ln -s ../../../../../math/gen/cpp "$S/xrCore/math"
	ln -s "$PWD/../cdb/stub/xr_rs.h" "$S/xrCore/xr_rs.h"
	ln -s "$MATHS/_flags.h" "$S/xrCore/"
	for f in PHObject PHWorld PHIsland Physics PHCollideValidator PHContactBodyEffector PHBaseBodyEffector BlockAllocator PHItemList PHUpdateObject \
		PHMoveStorage ph_rules ExtendedGeom PhysicsCommon PhysicsExternalCommon IPHWorld DisablingParams ICollideValidator dRayMotions MathUtils \
		MathUtilsOde ode_redefine ph_valid_ode console_vars physics_scripted xr_rs_ph_world xr_rs_ph_rules xr_rs_bodies xr_rs_elements xr_rs_ph_part \
		xr_rs_ph_shell xr_rs_ph_shapes xr_rs_answer xr_rs_island xr_rs_ph_geometry CalculateTriangle ode_include Geometry GeometryBits PHGeometryOwner PHDynamicData xr_rs_ph_rest xr_rs_movement $MORE; do
		for e in h cpp; do [ ! -e "$2/$f.$e" ] || ln -s "$2/$f.$e" "$P/$f.$e"; done
	done
	# Microsoft's compiler looks for names in templates only when they are used.
	if [ -L "$P/BlockAllocator.h" ]; then
		ln -sfn "$PWD/$G/BlockAllocator.h" "$P/BlockAllocator.h"
		ln -sfn "$PWD/$G/PHItemList.h" "$P/PHItemList.h"
		sed 's/xr_vector<T\*>::iterator/typename &/' "$2/BlockAllocator.h" > "$G/BlockAllocator.h"
		sed '/^class CPHItemStack/,$s/\([^a-z_>]\)size\([^a-z_]\)/\1this->size\2/g' "$2/PHItemList.h" > "$G/PHItemList.h"
	fi
	sed 's/\(^	\)\(xr_vector<geometry_type\*>::const_iterator\)/\1typename \2/' "$2/PHGeometryOwner.h" > "$G/owner_$1.h"
	ln -sfn "$PWD/$G/owner_$1.h" "$P/PHGeometryOwner.h"
	: > "$S/xrCDB/xr_collide_defs.h" # engine.h has them
	[ "$1" = now ] || ../common/ph_rules.sh "$S" "$PWD/$G/original" # the headers around the rules of its time
	# g++ takes no body for a pure virtual destructor inside the class.
	sed 's/virtual ~iphysics_scripted_class() *=0/virtual ~iphysics_scripted_class()/' "$2/iphysics_scripted.h" > "$P/iphysics_scripted.h"
	# Nor for any other class, and it knows no "static enum" without a variable
	for f in $FIXED; do
		[ -e "$2/$f.h" ] || continue # one side has none
		rm -f "$P/$f.h"
		sed 's/^static enum/enum/; /virtual ~/s/= *0//' "$2/$f.h" > "$P/$f.h"
	done
	for f in $REAL; do
		ln -s "$LAST/$f" "$S/$f"
		l=$(dirname "$f")/$(basename "$f" | tr A-Z a-z)
		[ -e "$S/$l" ] || ln -s "$LAST/$f" "$S/$l"
	done
	# What else they include: stub/engine.h has what they need of it.
	for f in PHInterpolation.h phvalide.h params.h PhysicsShell.h ../xrEngine/cl_intersect.h ../xrEngine/bone.h \
		../xrCore/_noncopyable.h ../xrCore/_cylinder.h ../xrCore/fs_internal.h ../xrCDB/ispatial.h ../xrCDB/xr_area.h ../xrEngine/gamemtllib.h ../xrEngine/pure.h \
		../xrEngine/device.h ../xrEngine/defines.h ../xrServerEntities/PHSynchronize.h ../xrServerEntities/phnetstate.h $EMPTY; do [ -e "$P/$f" ] || : > "$P/$f"; done
	ln -s xrCDB "$S/xrcdb"; ln -s xrCore "$S/xrcore"; ln -s xrEngine "$S/xrengine"; ln -s xrServerEntities "$S/xrserverentities"
	ln -s "$LAST/xrEngine/IPhysicsGeometry.h" "$S/xrEngine/iphysicsgeometry.h"
	ln -s "$LAST/xrEngine/IPhysicsShell.h" "$S/xrEngine/iphysicsshell.h"
	: > "$S/Include/xrRender/Kinematics.h"
	sed -n '/^struct ECORE_API SBoneShape/,/^};/p' "$LAST/xrEngine/bone.h" > "$P/shape_excerpt.h"
	for f in ../physics_world/stub/*.h ../common/physics_everybody.h $STUBS stub/*.h; do case " $NOT " in *" $(basename "$f") "*) continue; esac; ln -sfn "$PWD/$f" "$P/"; done
	ln -s stdafx.h "$P/StdAfx.h"
	# Windows does not care for the case of names.
	for f in "$P"/*.h; do
		l=$(basename "$f" | tr A-Z a-z)
		[ -e "$P/$l" ] || ln -s "$(basename "$f")" "$P/$l"
	done
	ln -sf IPhysicsShellHolder.h "$P/iPhysicsShellHolder.h"
	for f in $NAMES; do ln -sf "$(echo "$f" | tr A-Z a-z)" "$P/$f"; done
	[ -z "$GAME" ] || ln -s xrPhysics "$S/xrphysics"
	for f in $GAME; do
		[ ! -e "$2/../xrGame/$f" ] || { ln -s "$2/../xrGame/$f" "$S/xrGame/$f"; ln -s "$f" "$S/xrGame/$(echo "$f" | tr A-Z a-z)" 2> /dev/null || true; }
	done
	for f in $GAME_EMPTY; do mkdir -p "$S/xrGame/$(dirname "$f")"; : > "$S/xrGame/$f"; done
	ln -s "$PWD/side.cpp" "$PWD/side.h" "$PWD/../physics_world/colliders.cpp" "$P/"
	for d in dcylinder tri-colliderknoopc; do
		[ "$1" = then ] || continue
		mkdir "$P/$d"
		for f in "$2/$d"/*; do
			ln -s "$f" "$P/$d/"
			l=$(basename "$f" | tr A-Z a-z)
			[ -e "$P/$d/$l" ] || ln -s "$f" "$P/$d/$l"
		done
		ln -s ../stdafx.h "$P/$d/"
	done
	[ "$1" = then ] || ln -s ../../../../../common/now/matrix_utils.h ../../../../../common/now/PHMoveStorage.h "$P/"
	# What the game no longer asks, but the rigs still do: now/ph has it, a file for each class.
	for f in ../common/now/ph/*; do
		h=$(basename "${f%.*}").h
		[ "$1" = now ] && [ -s "$P/$h" ] || continue
		case $(readlink "$P/$h") in */stub/*) continue; esac # the stand-in of a rig
		awk -v class="${f##*.}" -v asks="$f" '{print} $0 ~ "^class (XRPHYSICS_API )?" class "($|[ :\r])" && !/;/ {in_it = 1}
			in_it && /^{/ {print "public:"; while ((getline line < asks) > 0) print line; print "private:"; in_it = 0}' "$P/$h" > "$P/$h.asks"
		mv -f "$P/$h.asks" "$P/$h"
	done
	[ "$1" = now ] || { ln -s dcylinder "$P/dCylinder"; ln -s dcTriListCollider.h "$P/tri-colliderknoopc/dcTrilistCollider.h"; }
}
side then "$PWD/$G/original/xrPhysics" "$PWD/$OLD_O"
side now "$LAST/xrPhysics" "$O"
# The same source twice: in the first everything gets "then_" in front, with ODE as it was.
flags() { echo "$DEFINES -w -fno-access-control -fno-operator-names -include $G/xrCore/math/xrCore.h -include $COMMON/stub/ode.h -I$G/side_$1/xrPhysics -I$G/side_$1/xrCore"; }
set --
for f in $FILES; do
	for t in then now; do
		[ ! -e "$G/side_$t/xrPhysics/$f.cpp" ] || set -- "$@" "$G/$t/PH_$f.o|$G/side_$t/xrPhysics/$f.cpp|$([ $t = then ] || echo -DXR_USE_RUST) $(flags $t)"
	done
done
compile "$@" "$G/then/PHWorld.o|$G/side_then/xrPhysics/side.cpp|-DTHEN $(flags then)" \
	"$G/then/PHcolliders.o|$G/side_then/xrPhysics/colliders.cpp|$(flags then)" "$G/then/PHcylinder.o|$G/side_then/xrPhysics/dcylinder/dCylinder.cpp|$(flags then)" \
	"$G/now/PHWorld.o|$G/side_now/xrPhysics/side.cpp|-DXR_USE_RUST $(flags now)"
