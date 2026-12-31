// Models that both sides can move: bones and motions, laid out in memory as in the game, without the
// engine around them.
#pragma once
#include "stdafx.h"
#include <functional>
#include <memory>
class CBlend;
typedef void (*PlayCallback)(CBlend* P); // as in SkeletonMotions.h
#ifdef NOW
#include "../common/boned.h"
#define CKey KeyWas
#include "motion_excerpt.h"
#undef CKey
#define CBoneData BoneWas
#else
#include "../../xrEngine/SkeletonMotionDefs.h"
#include "motion_excerpt.h"
#include "../../Include/xrRender/animation_blend.h"
#include "KinematicAnimatedDefs.h"
#include "table_excerpt.h"
struct xrCriticalSectionGuard { template <class T> xrCriticalSectionGuard(T&&) {} };
#include "../animation/files.h"
#define MASTER_GOLD // without the check for broken matrices
#define ECORE_API
#define MAX_BONE_PARAMS 4
#define BI_NONE (u16(-1))
#endif
#define R_ASSERT(x) do { if (!(x)) abort(); } while (0)
#ifndef NOW
class CBoneInstance;
typedef void (*BoneCallback)(CBoneInstance*);
#include "bone_excerpt.h"
#endif

typedef std::vector<CMotion> MotionVec;

// The bones of a model, shared by all of its kind
class CBoneData
{
public:
	virtual ~CBoneData() {}
	u16 SelfID, ParentID;
	void* name[2];
	Fobb obb;
	Fmatrix bind_transform, m2b_transform;
	u8 shape_and_joint[260];
	std::vector<CBoneData*> children;
	u16 GetSelfID() const { return SelfID; }
	u16 GetParentID() const { return ParentID; }
};
typedef std::vector<CBoneData*> vecBones;
#undef CBoneData

// A file with motions for these bones, shared by all models that use it
struct MotionSet { std::vector<MotionVec*> bones; u32 count; }; // for each bone all motions, null if the file does not have the bone

struct ModelData
{
	vecBones bones;
	u16 root;
	Bytes file; // the bones as in a file
	bool rigid;
	std::vector<const MotionSet*> sets;
};

struct Side
{
	virtual ~Side() {}
	virtual u32 count() = 0;
	virtual CBlend* pool() = 0;
	virtual std::vector<CBlend*> playing(u16 bone) = 0;
	virtual void play(u16 bone, const std::vector<CBlend*>& list) = 0;
	virtual void change(u16 bone, CBlend* b, bool add) = 0; // as other threads do it: blend_add and blend_remove
	virtual void factor(int channel, float f) = 0;
	virtual void show(u64 mask) = 0;
	virtual void hide(u64 mask) = 0; // as other threads do it
	virtual u64 visible() = 0;
	virtual void root(u16 bone) = 0;
	virtual CBoneInstance* instances() = 0;
	virtual void all() = 0; // as CalculateBones does it
	virtual void branch(u16 bone, Fmatrix* parent) = 0;
	virtual void one(u16 bone, u8 mask, bool ignore_callbacks, Fmatrix& out) = 0; // Bone_GetAnimPos
};
struct BoneRead { u16 parent; Fmatrix bind, to_bone; };
std::vector<BoneRead> read_bones(const Bytes& file, u16& root); // as Rust reads them
Side* new_side_plain(const ModelData& data);
Side* new_side_engine(const ModelData& data);
