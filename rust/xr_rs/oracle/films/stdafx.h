// Stand-in for what xrTheora_Stream.cpp and xrTheora_Surface.cpp include
#pragma once
#include <cstdint>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <string>
#include <vector>
typedef uint8_t u8;
typedef uint32_t u32;
typedef int BOOL;
typedef char string_path[260];
typedef char* pstr;
#define TRUE 1
#define FALSE 0
#define ENGINE_API
#define VERIFY(x)
#define R_ASSERT(x) do { if (!(x)) throw 1; } while (0)
#define FATAL(x) throw 1
#define exit(x) throw 1
#define CopyMemory(p, from, n) memcpy(p, from, n)
// What the C++ left unset is nothing here, or it would read from anywhere.
template <class T> T* xr_new() { return new (memset(operator new(sizeof(T)), 0, sizeof(T))) T(); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
#define xr_strcpy strcpy
inline char* strext(char* s) { return strrchr(s, '.'); }
inline void strconcat(int, char* to, const char* a, const char* b, const char* c) { std::string s = std::string(a) + b + c; strcpy(to, s.c_str()); }
inline int iFloor(float x) { return (int)floorf(x); }
template <class T> T clampr(T v, T a, T b) { return v < a ? a : v > b ? b : v; }
#define color_rgba(r, g, b, a) ((u32)((((a) & 0xff) << 24) | (((r) & 0xff) << 16) | (((g) & 0xff) << 8) | ((b) & 0xff)))
inline u32 subst_alpha(u32 c, u32 a) { return color_rgba(c >> 16, c >> 8, c, a); }
inline u32 btwPow2_Ceil(u32 v) { u32 n = 1; while (n < v) n <<= 1; return n; }
struct RigMemory { void mem_fill(void* p, int v, size_t n) { memset(p, v, n); } };
extern RigMemory Memory;
class CStreamReader
{
public:
	const std::vector<u8>* file;
	size_t at = 0;
	bool eof() const { return at >= file->size(); }
	u32 elapsed() const { return u32(file->size() - at); }
	void seek(u32 to) { at = to; }
	void r(void* to, u32 n) { memcpy(to, file->data() + at, n); at += n; }
};
typedef CStreamReader IReader;
struct RigFiles
{
	std::map<std::string, std::vector<u8>> all;
	bool exist(const char* name) { return all.count(name); }
	CStreamReader* rs_open(int, const char* name) { auto* r = new CStreamReader; r->file = &all.at(name); return r; }
	void r_close(CStreamReader*& r) { xr_delete(r); }
};
extern RigFiles FS;
struct RigRender { bool HWSupportsShaderYUV2RGB() { return true; } };
struct RigDevice { RigRender* m_pRender; };
extern RigDevice Device;
