// A model without bones to show: names, parts, motions, and what plays.
#pragma once
// Before the engine's headers, which pack structures tighter from somewhere on.
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <set>
#include "stdafx.h"
template <class K, class V, class P> using xr_map = std::map<K, V, P>;
#define DEFINE_VECTOR(T, N, I) typedef xr_vector<T> N; typedef N::iterator I;
#define _DBG_SINGLE_USE_MARKER
#define BI_NONE (u16(-1))
#define DEBUG_INFO 0
#define R_ASSERT2(x, ...) (void)0
#define R_ASSERT3(x, ...) (void)0
#define stricmp strcasecmp
template <class T> T* xr_new() { return new T(); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
#define ZeroMemory(p, n) memset((void*)(p), 0, n)
#define mk_pair std::make_pair
struct Fatal {}; // the engine stops the game
struct DebugStub { template <class... A> void fatal(A...) { throw Fatal(); } };
inline DebugStub Debug;
template <class... A> std::string make_string(A...) { return ""; }

class shared_str
{
	const std::string* p = nullptr;
public:
	shared_str() {}
	shared_str(const char* s) { static std::set<std::string> all; if (s) p = &*all.insert(s).first; }
	const char* c_str() const { return p ? p->c_str() : nullptr; }
	const char* operator*() const { return c_str(); }
	bool operator==(const shared_str& b) const { return p == b.p; }
};
inline int xr_strcmp(const char* a, const char* b) { return strcmp(a, b); }
inline int xr_strcmp(const shared_str& a, const shared_str& b) { return strcmp(*a, *b); }

#ifdef NOW
#undef BI_NONE
#define RIG_SHARED_STR
#include "../common/boned.h"
#define CKey KeyWas
#include "motion_excerpt.h"
#undef CKey
struct motion_marks {};
#include "defs_excerpt.h"
#else
class CBlend;
typedef void (*PlayCallback)(CBlend* P); // as in SkeletonMotions.h
struct motion_marks {};
#include "../../xrEngine/SkeletonMotionDefs.h"
#include "motion_excerpt.h"
#include "defs_excerpt.h"
#include "../../Include/xrRender/animation_blend.h"
#include "KinematicAnimatedDefs.h"
#include "table_excerpt.h"
#endif
typedef xr_vector<CMotion> MotionVec;
typedef xr_vector<MotionVec*> BoneMotionsVec;
#ifndef NOW
#define MAX_BONE_PARAMS 4
class CBoneInstance;
typedef void (*BoneCallback)(CBoneInstance*);
#include "bone_excerpt.h"
#endif

// One motion file
struct FileData
{
	accel_map all, cycles, fx;
	std::vector<CMotionDef> defs;
	std::vector<shared_str> names; // of the defs
	MotionVec motions; // the same for every bone
};
struct ModelData
{
	std::vector<int> parents; // of the bones; the first has none
	std::vector<std::vector<u32>> parts;
	std::vector<FileData> files;
};

struct State
{
	std::vector<u8> pool; // as bytes
	std::vector<std::vector<int>> lists; // parts, effects, bones
	std::vector<int> events; // what the game was told
	bool operator==(const State& b) const;
};

struct Side
{
	std::vector<int> events;
	virtual ~Side() {}
	virtual CBlend* pool() = 0;
	// All return the number of a motion in the pool, -1 for none, -2 if the game would stop.
	virtual int play_name(const char* name, bool mix, PlayCallback c, u8 channel) = 0;
	virtual int play_part(int part, MotionID id, bool mix, PlayCallback c, u8 channel) = 0;
	virtual int play_own(int part, MotionID id, bool mix, float accrue, float falloff, float speed, bool once, PlayCallback c, u8 channel) = 0;
	virtual int play_fx(MotionID id, float power) = 0;
	virtual int play_fx_at(int bone, MotionID id, float power) = 0;
	virtual void fade(int part, float falloff, u8 channels) = 0;
	virtual void close(int part, u8 channels) = 0;
	virtual void update(float dt, bool force, bool leave, bool done) = 0; // the game moves the motions on itself
	virtual u32 find(int kind, const char* name) = 0; // 0 all, 1 cycles, 2 effects, 3 cycles by shared_str
	virtual u32 playing(int part) = 0; // how many motions
	virtual void restart() = 0;
	virtual State state() = 0;
};
// Leaves out what is not the same on both sides.
inline void tidy(State& s)
{
	for (size_t i = 0; i < s.pool.size(); i += sizeof(CBlend))
	{
		CBlend& b = *(CBlend*)&s.pool[i];
		if (b.CallbackParam) b.CallbackParam = (void*)1; // this side
		memset(&b.channel + 1, 0, 1); // unused bytes between the members
		memset(&b.dwFrame + 1, 0, 4);
	}
}
Side* new_side_plain(const ModelData& data);
Side* new_side_engine(const ModelData& data);
void on_destroy(Side* side, CBlend* blend);

#ifndef NOW
class IKinematicsAnimated {};
#include "callbacks_excerpt.h"
struct CBoneData
{
	u16 id;
	std::vector<CBoneData*> children;
	u16 GetSelfID() const { return id; }
};
typedef std::vector<CBoneData*> vecBones;
typedef vecBones::iterator vecBonesIt;
#endif
struct Destroyed : IBlendDestroyCallback { Side* side; void BlendDestroy(CBlend& b) override { on_destroy(side, &b); } };
// The game moves the motions on itself, or not.
struct Moved : IUpdateTracksCallback
{
	std::function<void()> step;
	bool done, busy = false;
	bool operator()(float dt, IKinematicsAnimated& k) override
	{
		if (busy) return done; // a motion that has ended has started another
		busy = true;
		seconds = dt;
		step();
		busy = false;
		return done;
	}
	float seconds = 0;
};
#ifndef NOW
struct shared_motions
{
	const FileData* file;
	accel_map* motion_map() const { return const_cast<accel_map*>(&file->all); }
	accel_map* cycle() const { return const_cast<accel_map*>(&file->cycles); }
	accel_map* fx() const { return const_cast<accel_map*>(&file->fx); }
	CMotionDef* motion_def(u16 i) const { return const_cast<CMotionDef*>(&file->defs[i]); }
};
#endif
