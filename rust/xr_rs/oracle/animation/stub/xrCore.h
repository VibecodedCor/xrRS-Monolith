// Test-rig stand-in for xrCore.h: the engine's own vector.h, and what
// the animation code needs besides.
#pragma once
#include <math.h>
#include <algorithm>
#include <cfloat>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cstdarg>
#include <limits>
#include <list>
#include <string>
#include <vector>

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
	unsigned dwTimeDelta, dwFrame, dwTimeGlobal;
	template <class T> void hud_to_world(T&) {}
	template <class T> void cam_to_world(T&) {}
	template <class T> void world_to_hud(T&) {}
	template <class T> void hud_to_world_dir(T&) {}
	template <class T> void world_to_hud_dir(T&) {}
};
extern DeviceStub Device;
#define RDEVICE Device

#include "vector.h"
#define __max(a, b) (((a) > (b)) ? (a) : (b))
#undef _min
#define _min(a, b) (((a) < (b)) ? (a) : (b))
#define NODEFAULT __builtin_unreachable()
#define ENGINE_API
#define _BCL
#define PROF_EVENT(...)
#define PROF_CAT(x) 0
typedef int BOOL;
typedef void* LPVOID;
#define TRUE 1
#define FALSE 0
template <class T, class A = std::allocator<T>> using xr_vector = std::vector<T, A>;
#include "FixedVector.h"
// One thread: a lock only notes that it is held.
struct xrSRWLock { u64 held; void AcquireExclusive() { held += held + 1; } void ReleaseExclusive() { held -= 1; } };
struct xrSRWLockGuard { xrSRWLockGuard(xrSRWLock*, bool) {} };
// Memory shared between models: here just an array.
template <class T> struct ref_smem
{
	T* p = nullptr;
	T* operator*() const { return p; }
	const T& operator[](size_t i) const { return p[i]; }
	T& operator[](size_t i) { return p[i]; }
	u32 size() { return 0; }
	u32 ref_count() { return 1; }
};
#pragma pack(pop)
inline std::vector<std::string> g_messages; // the engine's log
inline void Msg(const char* format, ...)
{
	char text[1024];
	va_list args;
	va_start(args, format);
	vsnprintf(text, sizeof text, format, args);
	va_end(args);
	g_messages.push_back(text);
}
