// Test-rig stand-in for the engine's precompiled header: just enough for the real
// SoundRender_Environment.cpp, LzHuf.cpp and the IReader parts of FS.h / FS.cpp.
#pragma once
#define NOMINMAX
#include <windows.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <string>
#include <vector>
#include <algorithm>

typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef unsigned __int64 u64;
typedef signed char s8; typedef short s16; typedef int s32; typedef __int64 s64;
typedef const char* str_c;
#define IC __forceinline
#define ICF __forceinline
#define XRCORE_API

#define R_ASSERT(e) do { if (!(e)) { printf("R_ASSERT %s\n", #e); exit(3); } } while (0)
#define R_ASSERT2(e, m) R_ASSERT(e)
#define R_ASSERT3(e, m, n) R_ASSERT(e)
#define VERIFY(e) do {} while (0)
#define EPS_S 0.0000001f
#define PI_MUL_2 6.2831853071795864769252867665590f
inline void Msg(const char*, ...) {}

#define xr_malloc malloc
#define xr_realloc realloc
#define xr_free(p) do { free((void*)(p)); (p) = 0; } while (0)
#define xr_strlen (u32)strlen
template <class T> using xr_vector = std::vector<T>;
typedef std::string xr_string;
// memory is filled first, so fields the constructor leaves alone have a known value
template <class T, class... A> T* xr_new(A&&... a)
{ void* p = malloc(sizeof(T)); memset(p, 0, sizeof(T)); return new (p) T(std::forward<A>(a)...); }
template <class T> void xr_delete(T*& p) { if (p) { p->~T(); free((void*)p); p = 0; } }
#define DEFINE_VECTOR(T, N, I) typedef xr_vector<T> N; typedef N::iterator I;

struct Fvector { float x, y, z; void mul(float s) { x *= s; y *= s; z *= s; } };
typedef Fvector Fvector3;
struct Fvector4 { float x, y, z, w; }; struct Fvector2 { float x, y; };
struct Ivector4 { int v[4]; }; struct Ivector3 { int v[3]; }; struct Ivector2 { int v[2]; };
struct Fcolor { float r, g, b, a; };
inline void pvDecompress(Fvector&, u16) {}

// the engine's clamp, cut from xrCore/vector.h
#include "clamp.inc"

class shared_str
{
	std::string* p = 0; // never freed, like the engine's string pool
public:
	shared_str& operator=(str_c s) { p = s ? new std::string(s) : 0; return *this; }
	str_c operator*() const { return p ? p->c_str() : 0; }
	u32 size() const { return p ? (u32)p->size() : 0; }
};

#define CFS_CompressMark (1ul << 31ul)
// IReaderBase and IReader, cut from xrCore/FS.h
#include "ireader.inc"

class CTempReader : public IReader
{
public:
	CTempReader(void* d, int s, int i) : IReader(d, s, i) {}
	virtual ~CTempReader() { free(data); }
};

void _compressLZ(u8** dest, unsigned* dest_sz, void* src, unsigned src_sz);
void _decompressLZ(u8** dest, unsigned* dest_sz, void* src, unsigned src_sz);

class IWriter
{
public:
	std::vector<u8> d; size_t size_at = 0;
	void w(const void* p, u32 n) { d.insert(d.end(), (const u8*)p, (const u8*)p + n); }
	void w_u32(u32 v) { w(&v, 4); }
	void w_float(float v) { w(&v, 4); }
	void w_stringZ(const shared_str& s) { w(*s ? *s : "", s.size()); u8 z = 0; w(&z, 1); }
	void open_chunk(u32 id) { w_u32(id); size_at = d.size(); w_u32(0); }
	void close_chunk() { u32 n = u32(d.size() - size_at - 4); memcpy(&d[size_at], &n, 4); }
};

// "files" are memory blocks set by the test program
struct TestFS
{
	void* data = 0; int size = 0;
	IReader* r_open(LPCSTR) { return xr_new<IReader>(data, size, 0); }
	void r_close(IReader*& r) { xr_delete(r); }
	IWriter* w_open(LPCSTR) { return 0; }
	void w_close(IWriter*&) {}
};
extern TestFS FS;
