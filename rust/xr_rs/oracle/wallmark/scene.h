// A level to put marks on, and the two sides that are compared.
#pragma once
// Before the engine's headers, which pack structures tighter from somewhere on.
#include <map>
#include <memory>
#include <set>
#include <mutex>
#include <atomic>
#include <unordered_map>
#include "xrCore.h"
#define DEBUG_INFO 0
#define ZeroMemory(p, n) memset((void*)(p), 0, n)
struct Fatal {}; // the engine stops the game
#define R_ASSERT(x) do { if (!(x)) throw Fatal(); } while (0)
#define R_ASSERT2(x, ...) R_ASSERT(x)
#define VERIFY2(...) do {} while (0)
#define ECORE_API
#define PROF_EVENT(...)
#define VPUSH(a) ((a).x), ((a).y), ((a).z)
#define D3DFVF_XYZ 2
#define D3DFVF_DIFFUSE 0x40
#define D3DFVF_TEX1 0x100
#define D3DFVF_TEX2 0x200
#define D3DFVF_TEX4 0x400
#define D3DFVF_XYZRHW 4
#define D3DFVF_TEXCOORDSIZE2(x) 0

struct LevelData
{
	std::vector<Fvector> verts;
	std::vector<u32> tris; // three corners and TRI::dummy each
	u32 seed;
	float lasts; // ps_r__WallmarkTTL
};
struct Shot
{
	u32 tri, texture;
	Fvector at;
	float size, lasts, turned;
};
struct LookData
{
	Fmatrix xform;
	Fvector eye;
	float discard;
	u32 sectors; // a bit for each that is visible
	bool quiet; // what is drawn is not noted
};

// Everything that came out of a step, as numbers.
struct Answer
{
	std::vector<u32> n;
	std::vector<std::pair<size_t, const char*>> parts; // what starts where
	void part(const char* name) { parts.push_back({n.size(), name}); }
	void add(u32 x) { n.push_back(x); }
	void add(const float* f, size_t count);
};
struct Counts { u64 made, missed, replaced, over, drawn, corners, most; };
struct Side
{
	Answer out;
	Counts counts = {};
	float now = 0;
	virtual ~Side() {}
	virtual void shoot(const Shot& s) = 0;
	virtual void update(bool quiet = false) = 0;
	virtual void look(const LookData& l) = 0;
	virtual void clear() = 0;
};
Side* new_side_plain(const LevelData& level);
Side* new_side_engine(const LevelData& level);
u32 hash_of(const void* p, size_t bytes, u32 seed);
