// Test-rig stand-in for xrCore.h: the collision rig's one, plus what xrSound needs on top.
#pragma once
#include "xrCore_cdb.h"
#include <map>
#include <mutex>
#include <set>
#include <string>
#include <unordered_map>
#include <x86intrin.h>

typedef const char* LPCSTR;
typedef char* LPSTR;
typedef unsigned char BYTE;
typedef BYTE* LPBYTE;
typedef unsigned short WORD;
typedef char string16[16];
typedef char string64[64];
typedef char string128[128];
typedef char string256[256];
typedef char string512[512];
typedef char string1024[1024];
typedef char string_path[520];
typedef std::string xr_string;
template <class K, class V> using xr_map = std::map<K, V>;
template <class K, class V> using xr_unordered_map = std::unordered_map<K, V>;
#define DEFINE_VECTOR(T, N, I) typedef xr_vector<T> N; typedef N::iterator I;
#define UNUSED(x) (void)(x)
#define PROF_TAG(...)
struct xr_token { const char* name; int id; };

// Failing ends the run on both sides at the same point.
[[noreturn]] void rig_fail(const char* what);
#undef R_ASSERT
#define R_ASSERT(e) do { if (!(e)) rig_fail(#e); } while (0)
#define R_ASSERT2(e, a) R_ASSERT(e)
#define R_ASSERT3(e, a, b) R_ASSERT(e)
#define CHECK_OR_EXIT(e, a) R_ASSERT(e)
#define FATAL(m) rig_fail(m)
inline const char* make_text(const char* f, ...) { return f; }

// New objects start as zeros, so that fields the constructors forget have a known value.
template <class T, class... A> T* xr_new(A&&... a)
{
	void* p = calloc(1, sizeof(T));
	return new (p) T(std::forward<A>(a)...);
}

// ---- strings ----
inline char* xr_strdup(const char* s) { return strcpy((char*)malloc(strlen(s) + 1), s); }
inline xr_string UTF8_to_CP1251(const xr_string& s) { return s.substr(0, s.find('\xd0')); } // enough to see that it is asked
#define _TRUNCATE size_t(-1)
inline void strncpy_s(char* d, size_t size, const char* s, size_t) { snprintf(d, size, "%s", s); }
#define xr_sprintf(d, ...) snprintf(d, sizeof(d), __VA_ARGS__)
template <size_t N> void xr_strcpy(char (&d)[N], const char* s) { R_ASSERT(strlen(s) < N); strcpy(d, s); }
inline int xr_strcmp(const char* a, const char* b) { return strcmp(a, b); }
inline u32 xr_strlen(const char* s) { return (u32)strlen(s); }
template <class A, class B> std::pair<A, B> mk_pair(A a, B b) { return std::make_pair(a, b); }
inline void strlwr(char* s) { for (; *s; ++s) if (*s >= 'A' && *s <= 'Z') *s += 32; }
inline void xr_strlwr(char* s) { strlwr(s); }
inline char* strext(const char* s) { return (char*)strrchr(s, '.'); }
#define stricmp strcasecmp
#define _stricmp strcasecmp
inline void strconcat(int n, char* d, const char* a, const char* b) { snprintf(d, n, "%s%s", a, b); }
class shared_str
{
	const std::string* p = nullptr; // never freed, like the engine's string pool
public:
	shared_str() {}
	shared_str(const char* s) { *this = s; }
	shared_str& operator=(const char* s);
	const char* operator*() const { return p ? p->c_str() : nullptr; }
	const char* c_str() const { return **this; }
	u32 size() const { return p ? (u32)p->size() : 0; }
};

// ---- readers and files ----
inline void pvDecompress(Fvector&, u16) {}
struct Fcolor { float r, g, b, a; };
#define CFS_CompressMark (1u << 31)
#include "_reader.h"
struct CTempReader : public IReader
{
	CTempReader(void* d, int s, int i) : IReader(d, s, i) {}
	virtual ~CTempReader() { free(data); }
};
class IWriter
{
public:
	std::vector<u8> d;
	size_t size_at = 0;
	void w(const void* p, u32 n) { d.insert(d.end(), (const u8*)p, (const u8*)p + n); }
	void w_u32(u32 v) { w(&v, 4); }
	void w_float(float v) { w(&v, 4); }
	void w_stringZ(const shared_str& s) { w(*s ? *s : "", s.size() + 1); }
	void open_chunk(u32 id) { w_u32(id); size_at = d.size(); w_u32(0); }
	void close_chunk() { u32 n = u32(d.size() - size_at - 4); memcpy(&d[size_at], &n, 4); }
};
struct FS_File { std::string name; bool operator<(const FS_File& o) const { return name < o.name; } };
typedef std::set<FS_File> FS_FileSet;
enum { FS_ListFiles = 1 };
struct RigFS
{
	std::map<std::string, std::vector<u8>> files;
	IReader* r_open(const char* name);
	std::atomic<int> opened{0};
	void r_close(IReader*& r) { --opened; xr_delete(r); }
	IWriter* w_open(const char*) { return nullptr; }
	void w_close(IWriter*&) {}
	bool exist(const char* path) { return files.count(path) != 0; }
	bool exist(const char* folder, const char* name) { return exist((folder + std::string("/") + name).c_str()); }
	bool exist(char* fn, const char* folder, const char* name) { update_path(fn, folder, name); return exist(fn); }
	void update_path(char* d, const char* folder, const char* name) { strcpy(d, (folder + std::string("/") + name).c_str()); }
	int file_list(FS_FileSet& out, const char* folder, u32 flags, const char* mask);
};
extern RigFS FS;

// ---- engine state ----
namespace ECoreParams { enum { nosound, prefetch_sounds }; }
struct RigCore
{
	char Params[256];
	struct { bool prefetch; bool test(int p) const { return p == ECoreParams::prefetch_sounds && prefetch; } } ParamsData;
	bool isDebug() const { return true; }
};
extern RigCore Core;
struct RigMemory
{
	void mem_fill(void* d, int v, size_t n) { memset(d, v, n); }
	void mem_fill32(void* d, u32 v, size_t n) { for (size_t i = 0; i < n; ++i) ((u32*)d)[i] = v; }
	void mem_copy(void* d, const void* s, size_t n) { memcpy(d, s, n); }
};
extern RigMemory Memory;
struct Flags32
{
	u32 flags;
	bool test(u32 f) const { return flags & f; }
	void set(u32 f, bool on) { flags = on ? flags | f : flags & ~f; }
};
extern double rig_clock; // seconds; only main.cpp moves it
struct CTimer
{
	double from = 0;
	void Start() { from = rig_clock; }
	float GetElapsed_sec() const { return float(rig_clock - from); }
	u32 GetElapsed_ms() const { return 0; }
};
class Lock { std::mutex m; public: void Enter() { m.lock(); } void Leave() { m.unlock(); } };
struct ScopeLock { Lock* l; ScopeLock(Lock* x) : l(x) { l->Enter(); } ~ScopeLock() { l->Leave(); } };
template <class I, class F> void xr_parallel_foreach(I a, I b, F f) { for (; a != b; ++a) f(*a); }

// ---- Windows ----
struct WAVEFORMATEX { WORD wFormatTag, nChannels; DWORD nSamplesPerSec, nAvgBytesPerSec; WORD nBlockAlign, wBitsPerSample, cbSize; };
#define WAVE_FORMAT_PCM 1
union LARGE_INTEGER { long long QuadPart; };
inline void QueryPerformanceCounter(LARGE_INTEGER* p) { p->QuadPart = __rdtsc(); }
inline void QueryPerformanceFrequency(LARGE_INTEGER* p) { p->QuadPart = 1000000000; }
#include "xr_resource.h"
