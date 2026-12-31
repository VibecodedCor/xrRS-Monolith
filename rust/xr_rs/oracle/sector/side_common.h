#pragma once
#include "scene.h"
#include "xrCDB.h"
#include "Frustum.h"
typedef std::string xr_string;
struct shared_str;
#define CFS_CompressMark (1u << 31)
#define IsBadReadPtr(p, n) false
namespace FPU { inline void m24r() {} inline void m64r() {} } // nothing on x64
#include "_reader.h"
#include "FS_impl.h"
#include "fvf_excerpt.h"
#define CopyMemory memcpy
template <class T, class... A> T* xr_new(A&&... a) { return new T(std::forward<A>(a)...); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
