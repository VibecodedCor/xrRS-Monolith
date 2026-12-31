// A level made of sectors and portals, and the two sides that are compared.
#pragma once
// Before the engine's headers, which pack structures tighter from somewhere on.
#include <map>
#include <stdexcept>
#include <memory>
#include <set>
#include <mutex>
#include <atomic>
#include "xrCore.h"
#define DEBUG_INFO 0
#define XR_RS_CALL(kind)
#define ZeroMemory(p, n) memset((void*)(p), 0, n)
struct Fatal {}; // the engine stops the game
#define FATAL(x) throw Fatal()
#define R_ASSERT(x) do { if (!(x)) throw Fatal(); } while (0)
#define R_ASSERT2(x, ...) R_ASSERT(x)
#define VERIFY2(...) do {} while (0)
#define VIEWPORT_NEAR Camera.near_plane
#define __fastcall
#define __stdcall
struct xr_allocator
{
	template <class T> struct helper { typedef std::allocator<T> result; };
	static void* alloc(size_t n) { return malloc(n); }
	static void dealloc(void* p) { free(p); }
};
#include "FixedMap.h"

#include "level_data.h"
#define Device Camera // for the engine's code

// Everything that came out of a step, as numbers.
struct Answer
{
	std::vector<u32> n;
	void add(u32 x) { n.push_back(x); }
	void add(const float* f, size_t count);
};

struct Side
{
	Answer out;
	virtual ~Side() {}
	virtual int load(const LevelData& level) = 0; // how many sectors, or -1 if the engine says it cannot use it
	virtual void unload() = 0;
	virtual void look(const Fvector& P) = 0; // the camera is there for a picture
	virtual int detect(int what, const Fvector& P, const Fvector& dir, float range, int sector) = 0;
};
Side* new_side_plain();
Side* new_side_engine();
