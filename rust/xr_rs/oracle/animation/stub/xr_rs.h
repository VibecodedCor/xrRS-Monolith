// Stand-in for what the hook-ups use of xrCore/xr_rs.h and Windows. Defined in side_engine.cpp.
#pragma once
#include <ctime>
#include <x86intrin.h>
#define XR_RS_ABI_VERSION xr_rs_abi_version()
extern "C" unsigned xr_rs_abi_version(); // in Rust
void xr_rs_add_exit_report(void (*report)());
typedef const char* LPCSTR;
struct CoreStub { const char* Params; };
extern CoreStub Core;
union LARGE_INTEGER { long long QuadPart; };
inline void QueryPerformanceCounter(LARGE_INTEGER* t) { timespec s; clock_gettime(CLOCK_MONOTONIC, &s); t->QuadPart = s.tv_sec * 1000000000ll + s.tv_nsec; }
inline void QueryPerformanceFrequency(LARGE_INTEGER* t) { t->QuadPart = 1000000000; }
typedef char string64[64];
#define xr_sprintf(buffer, ...) snprintf(buffer, sizeof buffer, __VA_ARGS__)
