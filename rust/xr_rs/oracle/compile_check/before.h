// Read before every file: headers that Visual Studio's own ones bring along
#pragma once
#include <malloc.h>
#include <float.h>
#include <math.h>
#include <cmath>
#include <algorithm>
#include <functional>
#ifndef MCW_RC
#define MCW_RC _MCW_RC
#define MCW_EM _MCW_EM
#define MCW_PC _MCW_PC
#endif
#define __in_range(low, high)
#ifndef D3D_SHADER_REQUIRES_64_UAVS
#define D3D_SHADER_REQUIRES_64_UAVS 0x00000008
#endif
#ifndef __out_ecount_opt
#define __out_ecount_opt(count)
#endif
