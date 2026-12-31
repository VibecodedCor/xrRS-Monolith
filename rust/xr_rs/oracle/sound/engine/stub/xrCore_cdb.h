// Test-rig stand-in for xrCore.h: just enough for the real src/xrCDB files to compile unchanged
// with g++. All the math (vectors, planes, matrices, boxes) is the engine's own headers.
#pragma once
#include <algorithm>
#include <cassert>
#include <cfloat>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <new>
#include <utility>
#include <vector>

#define _M_AMD64 // the engine is x64 only: picks the 64-bit negative() and positive()
#define M_VISUAL
#define __int64 long long
#define __stdcall
#define __cdecl
#define __declspec(x)
#define _MM_ALIGN16 __attribute__((aligned(16)))
#define __forceinline inline
#define IC inline
#define ICF inline
#define XRCORE_API
#define _MAX_PATH 260
#define DLL_PROCESS_ATTACH 1
#define DLL_THREAD_ATTACH 2
#define DLL_THREAD_DETACH 3
#define DLL_PROCESS_DETACH 0
typedef void* HANDLE;
typedef void* LPVOID;
typedef unsigned int DWORD; // 32 bits on Windows
typedef long HRESULT;

// As in a Release build.
#define VERIFY(...) do {} while (0)
#define VERIFY2(...) do {} while (0)
#define NODEFAULT __builtin_unreachable()
#define R_ASSERT(e) do { if (!(e)) { fprintf(stderr, "R_ASSERT %s\n", #e); abort(); } } while (0)
#define CopyMemory(d, s, n) memcpy((void*)(d), (s), (n))
#define ZeroMemory(d, n) memset((void*)(d), 0, (n))
#define PROF_EVENT(...)
#define PROF_CAT(x) 0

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
	return 0;
}
inline int _finite(double x) { return std::isfinite(x); }
inline double _copysign(double a, double b) { return copysign(a, b); }

// ---- the engine's math ----
#include "_types.h"
class CRandom { public: float randF(float) { return 0; } float randFs(float) { return 0; } float randF(float, float) { return 0; } };
extern CRandom Random;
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

const float EPS_S = 0.0000001f;
const float EPS = 0.0000100f;
const float EPS_L = 0.0010000f;
#undef M_PI
const float M_PI = 3.1415926535897932384626433832795f;
const float PI = 3.1415926535897932384626433832795f;
#define PI PI
const float PI_MUL_2 = 6.2831853071795864769252867665590f;
const float PI_MUL_4 = 12.566370614359172953850573533118f;
const float PI_DIV_2 = 1.5707963267948966192313216916398f;
#include "_math_excerpt.h" // the comparison and clamp helpers of vector.h, cut out by build.sh

template <class T> struct _quaternion;
#pragma pack(push, 1)
#include "_vector3d.h"
#include "_vector2.h"
#include "_vector4.h"
#include "_matrix.h"
#include "_matrix33.h"
#include "_fbox.h"
#include "_obb.h"
#include "_plane.h"
#include "_sphere.h"
#pragma pack(pop)

// ---- containers and memory ----
template <class T> struct xr_vector : std::vector<T>
{
	void clear_not_free() { this->erase(this->begin(), this->end()); }
	void clear_and_free() { std::vector<T>().swap(*this); }
};
// Filled with junk, so that anything the engine reads without setting it shows up.
// Garbage, but zeros for large blocks, as Windows gives them. Only the cache of decoded sound is that large, and
// where a sound is shorter than its file says, that is what plays.
template <class T> T* xr_alloc(size_t n)
{
	const size_t bytes = n * sizeof(T);
	void* p = malloc(bytes + 1);
	memset(p, bytes >= 0x100000 ? 0 : 0xCD, bytes);
	return (T*)p;
}
template <class T> void xr_free(T*& p) { free((void*)p); p = nullptr; }
template <class T> void xr_delete(T*& p) { if (p) { p->~T(); free((void*)p); p = nullptr; } }
inline void* xr_malloc(size_t n) { return malloc(n); }

// ---- the rest ----
template <class T> struct is_polymorphic { enum { result = std::is_polymorphic<T>::value }; };
typedef u32 xr_atomic_u32;
struct xr_task_group { template <class F> void run(const F& f) { f(); } void wait() {} };
inline void Msg(const char*, ...) {}
inline void Log(const char*) {}
#define _CPU_FEATURE_SSE 0x0002
namespace CPU { struct IdStub { unsigned feature, n_threads; }; extern IdStub ID; inline u32 threads = 1; } // one: which of two files with the same name in other letters counts is up to the first thread
#include <thread>
inline int SwitchToThread() { std::this_thread::yield(); return 1; }
