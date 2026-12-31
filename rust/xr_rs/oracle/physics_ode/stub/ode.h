// What ODE gets from Microsoft's compiler and from its project file, for g++.
#pragma once
#include <math.h>
#include <stdint.h>
// glibc has these as doubles. Microsoft's math.h has none, and ODE then makes them floats.
#undef M_PI
#undef M_SQRT1_2
#define dSINGLE
#define dNODEBUG
#define __forceinline inline __attribute__((always_inline))
#define _copysign copysign
#define _cdecl
#define __cdecl

#ifdef __cplusplus
#include <random>
// So that both sides begin with the same random numbers
namespace std { struct not_random { unsigned operator()() const { return 1; } }; }
#define random_device not_random

#ifndef _FPCLASS_SNAN // the other stub has it too
enum { _FPCLASS_SNAN = 1, _FPCLASS_QNAN = 2, _FPCLASS_NINF = 4, _FPCLASS_ND = 16, _FPCLASS_NN = 8, _FPCLASS_NZ = 32, _FPCLASS_PZ = 64, _FPCLASS_PD = 128, _FPCLASS_PN = 256, _FPCLASS_PINF = 512 };
inline int _fpclass(double x)
{
	const bool minus = __builtin_signbit(x);
	switch (__builtin_fpclassify(0, 1, 2, 3, 4, x)) // NaN, infinity, normal, denormal, zero
	{
	case 0: return _FPCLASS_QNAN;
	case 1: return minus ? _FPCLASS_NINF : _FPCLASS_PINF;
	case 2: return minus ? _FPCLASS_NN : _FPCLASS_PN;
	case 3: return minus ? _FPCLASS_ND : _FPCLASS_PD;
	default: return minus ? _FPCLASS_NZ : _FPCLASS_PZ;
	}
}
#endif
#endif
