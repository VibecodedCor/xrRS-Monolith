// Test-rig stand-in for what IKAN includes: only numbers.
#pragma once
#include "common.h"
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
#undef M_PI // glibc has it in double precision
const float M_PI = 3.1415926535897932384626433832795f;
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_quaternion.h"
#pragma pack(pop)
#include "_rotation_excerpt.h"
#include "_angles_excerpt.h"

inline u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; } // the sign of a NaN is up to the compiler
#define HX3(v) hx((v).x), hx((v).y), hx((v).z)
#define XRPHYSICS_API
#define CopyMemory memcpy
#define ZeroMemory(p, n) memset(p, 0, n)
using std::swap;
