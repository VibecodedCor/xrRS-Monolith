// Test-rig stand-in for xrCore.h: just enough for the engine's own vector.h to compile with g++.
#pragma once
#include <math.h>
#include <algorithm>
#include <cfloat>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <list>

#define _M_AMD64 // the engine is x64 only: picks the 64-bit negative() and positive()
#define M_VISUAL
#define __int64 long long
#define _MAX_PATH 260
#define __cdecl
#define __declspec(x)
#define __forceinline inline
#define IC inline
#define ICF inline
#define ICN __attribute__((noinline))
#define XRCORE_API
typedef unsigned char BYTE;

// As in a Release build.
#define VERIFY(...) do {} while (0)
#define CopyMemory(d, s, n) memcpy((void*)(d), (s), (n))

#define _FPCLASS_SNAN 0x0001
#define _FPCLASS_QNAN 0x0002
#define _FPCLASS_NINF 0x0004
#define _FPCLASS_ND 0x0010
#define _FPCLASS_PD 0x0080
#define _FPCLASS_PINF 0x0200
inline int _fpclass(double x)
{
	if (x != x) return _FPCLASS_QNAN;
	if (std::isinf(x)) return x < 0 ? _FPCLASS_NINF : _FPCLASS_PINF;
	if (std::fpclassify(x) == FP_SUBNORMAL) return x < 0 ? _FPCLASS_ND : _FPCLASS_PD;
	return 0;
}
inline double _copysign(double a, double b) { return copysign(a, b); }

struct DeviceStub
{
	unsigned dwTimeDelta;
	template <class T> void hud_to_world(T&) {}
	template <class T> void cam_to_world(T&) {}
	template <class T> void world_to_hud(T&) {}
	template <class T> void hud_to_world_dir(T&) {}
	template <class T> void world_to_hud_dir(T&) {}
};
extern DeviceStub Device;

#include "vector.h"
#include "_vector3d_ext.h"

template <class T> using xr_list = std::list<T>;
