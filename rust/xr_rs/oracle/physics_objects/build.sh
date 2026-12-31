#!/bin/sh
# Builds the test rig from ODE's own files, the physics world and the objects of the engine. See ../physics_ode/common.sh for CXX and QUICK.
set -e
cd "$(dirname "$0")"
. ../physics_ode/common.sh
. ../common/physics_last.sh
DEFINES=-DREAL_OBJECTS
REPAIRS=$PWD/repairs.patch
MORE="PHShell PHShellActivate PHShellNetState PHSplitedShell PHShellSplitter PHFracture PHJoint PHJointDestroyInfo PHElement PHElementInline PHElementNetState
	PHDisabling PHInterpolation PhysicsShellAnimator PhysicsShellAnimatorBoneData PhysicsShell SpaceUtils PHShellBuildJoint ShellHit PHImpact PHDefs
	phvalide CycleConstStorage matrix_utils IPhysicsShellHolder xr_rs_ph_joint xr_rs_ph_holders xr_rs_ph_figure xr_rs_character_state xr_rs_breaking"
EMPTY="../xrServerEntities/alife_space.h ../xrEngine/xr_object.h ../Include/xrRender/KinematicsAnimated.h debug_output.h iclimableobject.h phcharacter.h"
REAL="xrServerEntities/PHSynchronize.h xrServerEntities/PHNetState.h"
# Of bone.h what the bones are like
awk '/^#ifndef BoneH/ {n = 3} n > 0 {--n; next} /^class CBoneData/ {exit} {print}' "$LAST/xrEngine/bone.h" > "$G/bone_excerpt.h"
git -C "$SRC" show c7702a17~1:./xrEngine/bone.h | tr -d '\r' | sed -n '/^class IBoneData/,/^};/p' >> "$G/bone_excerpt.h" # as the physics had them
STUBS=objects.h
. ../common/physics_sides.sh
[ -n "$NO_LINK" ] || ./link.sh
