// The engine's IRenderVisual, IKinematics and IKinematicsAnimated, and what the models in Rust ask for, for rigs that have the
// engine's maths. The rig's build.sh puts them there with common/visuals.sh.
#pragma once
#include <algorithm>
#include <cstddef>
#ifndef RIG_D3D // the rig has its own
struct ID3DVertexBuffer; struct ID3DIndexBuffer; struct D3DVERTEXELEMENT9;
#endif
class CRandom;
#ifndef _BCL
#define _BCL
#endif
#ifndef ENGINE_API
#define ENGINE_API
#endif
#ifndef ECORE_API
#define ECORE_API
#endif
#include "models/Layers/xrRender/xr_rs_model.h"
#include "models/Include/xrRender/KinematicsAnimated.h"
