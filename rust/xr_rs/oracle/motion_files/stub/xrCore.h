// Test rig stub of the engine core for SkeletonMotions.cpp: containers, names, shared memory and a
// reader that throws where the engine would stop the game or read past the end of its data.
#pragma once
#include <algorithm>
#include <atomic>
#include <cfloat>
#include <cmath>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <shared_mutex>
#include <string>
#include <vector>
#include <x86intrin.h>

typedef int8_t s8;
typedef uint8_t u8;
typedef int16_t s16;
typedef uint16_t u16;
typedef int32_t s32;
typedef uint32_t u32;
typedef int64_t s64;
typedef unsigned long long u64;
typedef float f32;
typedef int BOOL;
typedef const char* LPCSTR;
typedef char* LPSTR;
typedef char string64[64];
typedef char string128[128];
typedef char string_path[520];
#define IC inline
#define ICF inline
#define TRUE 1
#define FALSE 0
#define XRCORE_API
#define ENGINE_API
#define CopyMemory(d, s, n) memcpy(d, s, n)
#define EPS 0.0000100f
#define EPS_S 0.0000001f
// The game would have stopped, with a message. Or it would have read what is not there, in a build without VERIFY.
struct Stopped { std::string why; bool said = false; };
#define VERIFY(x) do { if (!(x)) throw Stopped{#x}; } while (0)
#define VERIFY2(x, ...) (void)0 // checked by the caller right after
#define VERIFY3(x, ...) (void)0 // debug builds only
#define R_ASSERT(x) do { if (!(x)) throw Stopped{#x, true}; } while (0)
#define R_ASSERT2(x, ...) R_ASSERT(x)
#define R_ASSERT3(x, ...) R_ASSERT(x)
#define DEBUG_INFO 0
struct DebugStub { template <class... A> void fatal(A...) { throw Stopped{"fatal", true}; } };
inline DebugStub Debug;

template <class T> struct Tvector2 { T x, y; };
template <class T> struct Tvector3 { T x, y, z; void mul(T s) { x *= s; y *= s; z *= s; } };
template <class T> struct Tvector4 { T x, y, z, w; };
typedef Tvector2<float> Fvector2;
typedef Tvector3<float> Fvector3;
typedef Fvector3 Fvector;
typedef Tvector4<float> Fvector4, Fquaternion, Fcolor;
typedef Tvector2<int> Ivector2;
typedef Tvector3<int> Ivector3;
typedef Tvector4<int> Ivector4;
typedef unsigned char BYTE;
#define PI_DIV_2 1.5707963267948966192313216916397514420985846996875529104874722961f
#define PI_MUL_2 6.2831853071795864769252867665590057683943387987502116419498891840f
inline void pvDecompress(Fvector&, u16) {}
template <class T> void clamp(T& v, T a, T b) { if (v < a) v = a; else if (v > b) v = b; }
#include "_bitwise.h"

typedef std::atomic<u32> xr_atomic_u32;
struct xrSRWLock { std::shared_mutex m; };
struct xrSRWLockGuard
{
	xrSRWLock& lock;
	bool shared;
	xrSRWLockGuard(xrSRWLock& l, bool s = false) : lock(l), shared(s) { s ? l.m.lock_shared() : l.m.lock(); }
	~xrSRWLockGuard() { shared ? lock.m.unlock_shared() : lock.m.unlock(); }
};
inline std::mutex g_stub_lock; // the engine's names, shared memory and log may be used by several threads

typedef std::string xr_string;
// Stops at a wrong index, and at sizes that only a damaged file can ask for.
template <class T> struct xr_vector : std::vector<T>
{
	using std::vector<T>::vector;
	T& operator[](size_t i) { return this->at(i); }
	const T& operator[](size_t i) const { return this->at(i); }
	void resize(size_t n) { if (n > 0x10000) throw Stopped{"size"}; std::vector<T>::resize(n); }
	u32 size() const { return u32(std::vector<T>::size()); }
	void clear_not_free() { this->clear(); }
	void reserve(size_t n) { if (n < 70000) std::vector<T>::reserve(n); } // the engine asks for one less than no files
};
template <class K, class V, class P = std::less<K>> using xr_map = std::map<K, V, P>;
#define DEFINE_VECTOR(T, N, I) typedef xr_vector<T> N; typedef N::iterator I;
#define DEFINE_MAP(K, T, N, I) typedef xr_map<K, T> N; typedef N::iterator I;
typedef xr_vector<u16> U16Vec;
#define mk_pair std::make_pair
template <class T> T* xr_new() { return new T(); }
template <class T, class... A> T* xr_new(A... a) { return new T(a...); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
#define xr_free free
#define _strlwr strlwr
inline char* strlwr(char* s) { for (char* p = s; *p; ++p) if (*p >= 'A' && *p <= 'Z') *p += 32; return s; }
#define xr_strlen(s) u32(strlen(s))
#define xr_strcpy(d, n, s) strcpy(d, s)
inline void xr_strcat(char* to, int, const char* s) { strcat(to, s); }
inline void xr_strcat(char* to, const char* s) { strcat(to, s); }
#define xr_sprintf snprintf_any
template <size_t N> void snprintf_any(char (&d)[N], const char* f, const char* a) { snprintf(d, N, f, a); }
inline void snprintf_any(char* d, size_t n, const char* f, int a) { snprintf(d, n, f, a); }
#define strext(s) strrchr(s, '.')
#define IsBadReadPtr(p, n) false
#define strncpy_s(d, dn, s, n) strncpy(d, s, n)

// One copy per text, compared by address, null for no text. As maps by name are sorted by address
// in the engine, their order is not part of the comparison.
class shared_str
{
	const std::string* p = nullptr;
public:
	shared_str() {}
	shared_str(const char* s) { std::lock_guard<std::mutex> g(g_stub_lock); static std::set<std::string> all; if (s) p = &*all.insert(s).first; }
	const char* c_str() const { return p ? p->c_str() : nullptr; }
	const char* operator*() const { return c_str(); }
	u32 size() const { return p ? u32(p->size()) : 0; }
	bool operator==(const shared_str& b) const { return p == b.p; }
	bool operator<(const shared_str& b) const { return p < b.p; }
};
inline int xr_strcmp(const shared_str& a, const shared_str& b) { return strcmp(a.c_str() ? a.c_str() : "", b.c_str() ? b.c_str() : ""); }

u32 crc32(const void* p, u32 len);
#include "whole_file.h"
// Shared memory: one block for the same checksum and bytes.
template <class T> class ref_smem
{
	struct Block { u32 crc; std::string bytes; bool operator<(const Block& b) const { return crc != b.crc ? crc < b.crc : bytes < b.bytes; } };
	const Block* p = nullptr;
public:
	void create(u32 crc, u32 length, T* from)
	{
		if (size_t(length) * sizeof(T) > size_t(g_file_end - (const char*)from)) throw Stopped{"keys past the end"};
		std::lock_guard<std::mutex> g(g_stub_lock);
		static std::set<Block> all; p = &*all.insert({crc, std::string((const char*)from, size_t(length) * sizeof(T))}).first;
	}
	const void* _get() const { return p; }
	u32 crc() const { return p ? p->crc : 0; }
	const std::string& bytes() const { static const std::string none; return p ? p->bytes : none; }
	u32 size() const { return p ? u32(p->bytes.size() / sizeof(T)) : 0; }
	u32 ref_count() { return 1; }
};
template <class T> bool operator==(const ref_smem<T>& a, const ref_smem<T>& b) { return a._get() == b._get(); }
template <class T> bool operator!=(const ref_smem<T>& a, const ref_smem<T>& b) { return a._get() != b._get(); }

inline std::vector<std::string> g_messages; // the engine's log
inline void Msg(const char* format, ...)
{
	char text[4096];
	va_list args;
	va_start(args, format);
	vsnprintf(text, sizeof text, format, args);
	va_end(args);
	g_messages.push_back(text);
}
inline void Log(const char* s) { Msg("%s", s); }

#define CFS_CompressMark (1ul << 31)
inline void _decompressLZ(u8**, unsigned*, void*, u32) { throw Stopped{"packed"}; }
#include "_reader.h"
struct CTempReader : IReader { CTempReader(void* d, int n, int i) : IReader(d, n, i) {} };

// The files of the game: whole ones as main.cpp made them, and the settings beside a model.
struct CInifile
{
	struct Item { shared_str first, second; };
	struct Sect { xr_vector<Item> Data; };
	typedef xr_vector<Item>::iterator SectCIt;
	typedef std::map<std::string, Sect> Sections;
	static inline std::map<std::string, Sections> files;
	Sections own;
	CInifile(const char* path, bool, bool, bool) { auto i = files.find(path); if (i != files.end()) own = i->second; }
	Sections& sections() { return own; }
	bool section_exist(const char* s) { return own.count(s); }
	Sect r_section(const char* s) { return own[s]; }
};
struct FS_File { std::string name; };
struct Earlier { bool operator()(const FS_File& a, const FS_File& b) const { return a.name < b.name; } };
typedef std::set<FS_File, Earlier> FS_FileSet;
enum { FS_ListFiles = 1 };
struct FsStub
{
	std::map<std::string, std::string> files; // with 16 zeros after the end
	void update_path(char* to, const char* root, const char* name) { sprintf(to, "%s%s", root, name); }
	bool exist(char* to, const char* root, const char* name) { update_path(to, root, name); return files.count(to); }
	IReader* r_open(const char* path)
	{
		std::string& f = files.at(path);
		g_file_begin = f.data(), g_file_end = f.data() + f.size() - 16;
		return new IReader(&f[0], int(f.size()) - 16);
	}
	void r_close(IReader*& r) { delete r; r = nullptr; }
	// Only for folder\*.end
	void file_list(FS_FileSet& to, const char* root, u32, const char* mask)
	{
		const std::string start = std::string(root) + std::string(mask, strchr(mask, '*')), end = strchr(mask, '*') + 1;
		for (auto& f : files)
			if (f.first.size() >= start.size() + end.size() && !f.first.compare(0, start.size(), start) && !f.first.compare(f.first.size() - end.size(), end.size(), end))
				to.insert({f.first.substr(strlen(root))});
	}
};
inline FsStub FS;
inline shared_str current_player_hud_sect = "arms";
template <class... A> shared_str make_string(A...) { return ""; }
inline void strconcat(int, char* to, const char* a, const char* b) { strcpy(to, a), strcat(to, b); }
inline u32 _GetItemCount(const char* s) { u32 n = *s ? 1 : 0; for (; *s; ++s) n += *s == ','; return n; }
inline char* _GetItem(const char* s, int n, char* to)
{
	for (; n; --n) s = strchr(s, ',') + 1;
	while (*s && *s != ',') *to++ = *s++;
	return *to = 0, to;
}
