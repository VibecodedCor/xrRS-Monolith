// A model that both sides can play: bones, motions and blends, without the engine around them.
#pragma once
#include "stdafx.h"
#include <deque>
#ifdef NOW
#include "../common/boned.h"
#define CKey KeyWas
#include "motion_excerpt.h"
#undef CKey
#else
class CBlend;
typedef void (*PlayCallback)(CBlend* P); // as in SkeletonMotions.h
#include "../../xrEngine/SkeletonMotionDefs.h"
#include "motion_excerpt.h"
#include "../../Include/xrRender/animation_blend.h"
#include "KinematicAnimatedDefs.h"
#include "table_excerpt.h"

#define MAX_BONE_PARAMS 4
class CBoneInstance;
typedef void (*BoneCallback)(CBoneInstance*);
#include "bone_excerpt.h"
struct xrCriticalSectionGuard { template <class T> xrCriticalSectionGuard(T&&) {} };
#endif

struct Side;
const u32 POOL = 200; // how many motions the rig uses

// What both sides are given. They only read it.
struct ModelData
{
	std::vector<Fobb> boxes; // one per bone
	std::vector<int> parents;
	std::vector<std::vector<CMotion>> motions; // [motion][bone]
	std::vector<std::vector<u8>> memory; // of the keys
	~ModelData() {}
};

// What a side has in it, for the comparison. Blends are numbered by their place in the pool.
struct State
{
	std::vector<CBlend> pool;
	std::vector<int> cycles[MAX_PARTS], fx;
	std::vector<int> stopped; // bones or parts whose blend was taken away, in order
	std::vector<Fmatrix> transforms, hidden;
	Fbox box;
	Fsphere sphere;
};

struct Side
{
	virtual ~Side() {}
	virtual CBlend* pool() = 0;
	virtual void play_cycle(int part, int blend) = 0;
	virtual void play_fx(int blend) = 0;
	virtual void give(int bone, int blend) = 0; // puts a blend on a bone
	virtual void factor(int channel, float f) = 0;
	virtual void show(u64 mask) = 0;
	virtual void update(float dt, bool force, bool leave) = 0;
	virtual void bones(u8 channel_mask) = 0;
	virtual void keys(int bone, u8 channel_mask, SKeyTable& t) = 0;
	virtual void matrix(int bone, const SKeyTable& t, const Fmatrix& parent) = 0;
	virtual void box() = 0;
	virtual State state() = 0;
};
Side* new_side_plain(const ModelData& data);
Side* new_side_engine(const ModelData& data);
