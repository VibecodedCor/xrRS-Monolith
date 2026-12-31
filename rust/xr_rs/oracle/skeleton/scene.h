// A file with bones, what is done with them, and the two sides that are compared.
#pragma once
// Before the engine's headers, which pack structures tighter from somewhere on.
#include <atomic>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <stdexcept>
#include <string>
#include <vector>
#include <thread>
#include <xmmintrin.h>
#include "xrCore.h"
struct Stopped {}; // the game would have stopped
struct Past {}; // the old C++ reads past the end of the file
#undef R_ASSERT
#undef R_ASSERT2
#define R_ASSERT(x) do { if (!(x)) throw Stopped(); } while (0)
#define R_ASSERT2(x, ...) R_ASSERT(x)
#define make_string(...) std::string()
#define VERIFY2(...) do {} while (0)
#define VERIFY3(...) do {} while (0)
#define ZeroMemory(p, n) memset((void*)(p), 0, n)
#define DEFINE_VECTOR(T, N, I) typedef xr_vector<T> N; typedef N::iterator I;
#define VPUSH(a) ((a).x), ((a).y), ((a).z)
#define ECORE_API
#ifndef NOW
#define MAX_BONE_PARAMS 4
#else
struct IWriter { void w_u32(u32) {} void w_float(float) {} };
#endif
#ifndef NOW
#define BI_NONE (u16(-1))
#endif
#define OUT
typedef const char* LPCSTR;
typedef char string256[256];
typedef xr_vector<u16> U16Vec;
using std::swap;
#define mk_pair std::make_pair

template <class T, class... A> T* xr_new(A&&... a) { return new T(std::forward<A>(a)...); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
template <class T> T* xr_alloc(u32 n) { return (T*)calloc(n + 1, sizeof(T)); }
template <class T> void xr_free(T*& p) { free((void*)p); p = nullptr; }

typedef std::string xr_string;
// Equal strings are the same string in memory, as in the engine.
inline std::set<std::string> g_strings;
struct shared_str
{
	const char* p = nullptr;
	void* other = nullptr; // as large as in the engine
	shared_str() {}
	shared_str(const char* s) { *this = s; }
	shared_str& operator=(const char* s) { p = s && *s ? g_strings.insert(s).first->c_str() : nullptr; return *this; }
	const char* operator*() const { return p; }
	const char* _get() const { return p; }
	bool operator!() const { return !p; }
	char operator[](size_t i) const { return p[i]; }
	u32 size() const { return p ? u32(strlen(p)) : 0; }
};
inline int xr_strcmp(const char* a, const char* b) { return strcmp(a ? a : "", b ? b : ""); }
inline int xr_strcmp(const shared_str& a, const char* b) { return xr_strcmp(*a, b); }
inline int xr_strcmp(const shared_str& a, const shared_str& b) { return xr_strcmp(*a, *b); }
inline u32 xr_strlen(const char* s) { return u32(strlen(s)); }
inline void xr_strcpy(char* to, size_t, const char* s) { strcpy(to, s); }
inline char* strext(char*) { return nullptr; }
inline void strncpy_s(char* to, size_t, const char* from, size_t n) { memcpy(to, from, n), to[n] = 0; }
inline void strlwr(char* s) { for (; *s; ++s) if (*s >= 'A' && *s <= 'Z') *s += 32; }
#define IsBadReadPtr(p, n) false

#define CFS_CompressMark (1ul << 31ul)
#include "_reader.h"
struct CTempReader : IReader
{
	CTempReader(void* data, int size, int iterpos) : IReader(data, size, iterpos) {}
	~CTempReader() { free(data); }
};
void _decompressLZ(BYTE** dest, unsigned* dest_sz, void* src, unsigned src_sz);
#include "fmesh_excerpt.h"
#ifndef NOW
class CBoneInstance;
typedef void (*BoneCallback)(CBoneInstance*);
#include "bone_excerpt.h"
#endif

// A part of the model: the bones that move it, and triangles of bones
struct PartData
{
	std::vector<u16> bones;
	std::vector<std::pair<u16, std::vector<u16>>> faces;
};
struct ModelData
{
	std::vector<u8> file; // with zeros behind it
	u32 size;
	std::vector<PartData> parts;
};

struct Side
{
	enum : u32 { Anything = u32(-1) };
	std::vector<u32> out; // everything that happened, as numbers
	virtual ~Side() {}
	virtual u32 load(u32 which, const ModelData& m) = 0; // returns the number of bones, or Anything
	virtual void unload() = 0;
	virtual void name(u32 which, const char* name) = 0;
	virtual void pose(u32 which, const std::vector<Fmatrix>& m) = 0;
	virtual void show(u32 which, u32 bone, int show, int branch) = 0;
	virtual void show_only(u32 which, u64 mask) = 0;
	virtual void bind(u32 which, u32 root) = 0;
	virtual void copy(u32 which, u32 from) = 0;
	virtual void parts(u32 which) = 0;
	virtual void depart(u32 which) = 0;
	virtual void bounds(u32 which) = 0;
	virtual bool threads(u32 frames, u32 seed) = 0; // hides bones while another thread sorts the parts
};
Side* new_side_plain();
Side* new_side_engine();
