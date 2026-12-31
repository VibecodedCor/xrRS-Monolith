// Test-rig stand-in for what xrCore includes.
#pragma once
#include "common.h"
typedef unsigned char BYTE;
typedef unsigned short WORD;
typedef void *LPVOID, *HANDLE;
typedef int BOOL;
typedef unsigned long long CLASS_ID; // as in clsid.h
#define __cdecl
#define __forceinline inline
#define VOID void
#define WINAPI
#define CopyMemory memcpy
void note(LPCSTR f, ...); // to what the runs are compared by
bool xr_rs_early_option(LPCSTR name);
inline int strncpy_s(char* d, size_t, const char* s, size_t n) { strncpy(d, s, n); return 0; }

namespace CPU
{
	extern u64 qpc_freq, qpc_overhead;
	u64 QPC();
}
namespace FPU { inline void m24r() {} inline void m64r() {} }

#include "_compressed_normal.h"
#include "clsid.h"
#include "FTimer.h"

inline u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return u; }
