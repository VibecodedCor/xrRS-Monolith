#!/bin/sh
# Puts the engine's headers of models into the folder "models" of a rig's generated files, in the folders that they expect.
# For visuals.h.
#     common/visuals.sh <src of the engine> <folder>
set -e
G=$2/models
mkdir -p "$G/Layers/xrRender" "$G/Include/xrRender" "$G/xrEngine" "$G/xrCore"
ln -sf "$1/Layers/xrRender/xr_rs_model.h" "$1/Layers/xrRender/xr_rs_skin.h" "$1/Layers/xrRender/KinematicAnimatedDefs.h" "$G/Layers/xrRender/"
ln -sf "$(cd "$(dirname "$0")" && pwd)/xr_rs_skin_draw.h" "$G/Layers/xrRender/"
for f in RenderVisual Kinematics KinematicsAnimated animation_blend animation_motion; do ln -sf "$1/Include/xrRender/$f.h" "$G/Include/xrRender/"; done
for f in vis_common bone EnnumerateVertices SkeletonMotions SkeletonMotionDefs; do ln -sf "$1/xrEngine/$f.h" "$G/xrEngine/"; done
# Windows does not mind the case.
ln -sf SkeletonMotionDefs.h "$G/xrEngine/skeletonmotiondefs.h"
[ -e "$G/layers" ] || { ln -s Layers "$G/layers"; ln -s xrRender "$G/Layers/xrrender"; }
cat > "$G/xrCore/xrSyncronize.h" <<'X'
#pragma once
#include <mutex>
struct xrCriticalSection
{
	std::recursive_mutex mutex;
	int entered = 0;
	void Enter() { mutex.lock(), ++entered; }
	void Leave() { --entered, mutex.unlock(); }
};
struct xrCriticalSectionGuard
{
	xrCriticalSection& section;
	explicit xrCriticalSectionGuard(xrCriticalSection& s) : section(s) { section.Enter(); }
	~xrCriticalSectionGuard() { section.Leave(); }
};
X
