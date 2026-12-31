// Test-rig stand-in for what bodies that follow an animation include: a model with animations whose root moves, and a
// body that writes down what it is told and that is as deep in something as the rig says.
#pragma once
#include "common.h"
#include <alloca.h>
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_quaternion.h"
#pragma pack(pop)
#include "_rotation_excerpt.h"

inline u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; } // the sign of a NaN is up to the compiler
#define HX3(v) hx((v).x), hx((v).y), hx((v).z)
inline void note_pose(LPCSTR what, const Fmatrix& m) { note("%s %08x %08x %08x, %08x %08x %08x, %08x %08x %08x, %08x %08x %08x", what, HX3(m.i), HX3(m.j), HX3(m.k), HX3(m.c)); }
#define _BCL
#define _alloca alloca
static const u16 BI_NONE = u16(-1);
namespace xray { class noncopyable {}; }
template <class T> bool _valid(const T&) { return true; }
template <class... A> std::string make_string(LPCSTR, A...) { return ""; }
template <class T> struct buffer_vector : std::vector<T> { buffer_vector(void*, u32) {} };

// The model
const float SAMPLE_FPS = 30.f;
const float SAMPLE_SPF = (1.f / SAMPLE_FPS);
struct MotionID
{
	union { struct { u16 idx, slot; }; u32 val = 0; };
	bool valid() const { return true; }
};
struct CBlend;
typedef void (*PlayCallback)(CBlend*);
struct CBlend
{
	enum ECurvature { eFREE_SLOT = 0, eAccrue, eFalloff };
	// As the engine has it: Rust reads it.
	float blendAmount = 0, timeCurrent = 0, timeTotal = 1;
	MotionID motionID;
	u16 bone_or_part = 0;
	u8 channel = 0;
	ECurvature blend = eAccrue;
	float blendAccrue = 4, blendFalloff = 4;
	float blendPower = 1, speed = 1;
	BOOL playing = TRUE, stop_at_end_callback = TRUE, stop_at_end = FALSE, fall_at_end = FALSE;
	PlayCallback Callback = nullptr;
	void* CallbackParam = nullptr;
	u32 dwFrame = 0;
	Fvector goes{}, turns{}; // the rig's: how the root moves in a second
	ECurvature blend_state() const { return blend; }
};
struct CBoneData {};
struct CBoneInstance // as the engine has it: Rust writes into it
{
	Fmatrix mTransform, mTransformHidden, mRenderTransform, mRenderTransform_prev[2];
	typedef void Fn(CBoneInstance*);
	Fn* call = nullptr;
	void* param = nullptr;
	BOOL overwrite = FALSE;
	u32 type = 0;
	float numbers[4];
	Fn* callback() const { return call; }
	void* callback_param() const { return param; }
	BOOL callback_overwrite() const { return overwrite; }
	u32 callback_type() const { return type; }
	void set_callback_overwrite(BOOL v) { overwrite = v; }
	void set_callback(u32 t, Fn* c, void* p, BOOL o = FALSE) { type = t; call = c; param = p; overwrite = o; }
	void reset_callback() { set_callback(0, nullptr, nullptr); }
};
enum { bctCustom = 2 };
struct CKey { Fquaternion Q; Fvector T; };
const u32 MAX_CHANNELS = 4, MAX_BLENDED = 16;
struct SKeyTable
{
	CKey keys[MAX_CHANNELS][MAX_BLENDED];
	CBlend* blends[MAX_CHANNELS][MAX_BLENDED];
	int chanel_blend_conts[MAX_CHANNELS]{};
};
class IKinematics;
struct IKinematicsAnimated;
typedef void (*UpdateCallback)(IKinematics*);
struct IterateBlendsCallback { virtual void operator()(CBlend& B) = 0; };
struct IUpdateTracksCallback { virtual bool operator()(float dt, IKinematicsAnimated& k) = 0; };
struct IBlendDestroyCallback { virtual void BlendDestroy(CBlend& blend) = 0; };
class IKinematics
{
public:
	std::vector<CBoneInstance> poses;
	CBoneData data;
	UpdateCallback updated = nullptr;
	u16 root = 0;
	virtual ~IKinematics() {}
	u16 LL_BoneCount() const { return u16(poses.size()); }
	u16 LL_BoneID(LPCSTR) const { return 1; }
	u16 LL_GetBoneRoot() const { return root; }
	void LL_SetBoneRoot(u16 r) { root = r; }
	void LL_SetBoneVisible(u16 i, BOOL v, BOOL) { note("bone %d seen %d", i, v); }
	CBoneData& LL_GetData(u16) { return data; }
	CBoneInstance& LL_GetBoneInstance(u16 i) { return poses[i]; }
	Fmatrix& LL_GetTransform(u16 i) { return poses[i].mTransform; }
	UpdateCallback GetUpdateCallback() const { return updated; }
	void SetUpdateCallback(UpdateCallback c) { updated = c; }
	void CalculateBones_Invalidate() {}
	virtual void CalculateBones(BOOL = FALSE) = 0;
	virtual void Bone_Calculate(CBoneData*, const Fmatrix*) = 0;
};
struct IKinematicsAnimated
{
	std::vector<CBlend*> blends;
	IUpdateTracksCallback* tracks = nullptr;
	IBlendDestroyCallback* destroyed = nullptr;
	virtual ~IKinematicsAnimated() {}
	MotionID LL_MotionID(LPCSTR) { return MotionID(); }
	CBlend* PlayCycle(const MotionID& m, BOOL, PlayCallback c, void* p);
	void SetUpdateTracksCalback(IUpdateTracksCallback* c) { tracks = c; }
	void SetBlendDestroyCallback(IBlendDestroyCallback* c) { destroyed = c; }
	void LL_IterateBlends(IterateBlendsCallback& c) { for (auto* b : blends) c(*b); }
	void LL_UpdateTracks(float dt, bool, bool);
	void LL_BuldBoneMatrixDequatize(const CBoneData*, u8 channels, SKeyTable& keys);
	void LL_BoneMatrixBuild(u16, CBoneInstance& bi, const Fmatrix* parent, SKeyTable& keys);
};
struct RigModel : IKinematics, IKinematicsAnimated
{
	void CalculateBones(BOOL = FALSE) override;
	void Bone_Calculate(CBoneData*, const Fmatrix*) override;
};
struct anim_bone_fix
{
	CBoneInstance* bone;
	static void callback(CBoneInstance*) {}
	void refix() { note("held again"); }
};

IC void save_max(float& max, float val) { if (val > max) max = val; } // mathutils.h
// The body
struct SGameMtl;
struct IPhysicsShellHolder { virtual ~IPhysicsShellHolder() {} };
struct dxGeomUserData { IPhysicsShellHolder* ph_ref_object; };
struct dGeom { dxGeomUserData* data; };
struct dContactGeom { float pos[4], normal[4], depth; dGeom *g1, *g2; };
struct dContact { float surface[11]; dContactGeom geom; }; // as the engine has it: Rust reads it
inline dxGeomUserData* PHRetrieveGeomUserData(dGeom* g) { return g ? g->data : nullptr; }
inline void get_user_data(dxGeomUserData*& a, dxGeomUserData*& b, bool first, const dContactGeom& g)
{
	a = PHRetrieveGeomUserData(first ? g.g1 : g.g2);
	b = PHRetrieveGeomUserData(first ? g.g2 : g.g1);
}
typedef void ObjectContactCallbackFun(bool&, bool, dContact&, SGameMtl*, SGameMtl*);
static const float default_l_limit = 3.f, default_w_limit = 9.8174770424681f;
enum motion_history_state { mh_clear, mh_unspecified, mh_not_clear };
struct CPhysicsShellHolder;
struct RigPart { CPhysicsShellHolder* of; CPhysicsShellHolder* PhysicsRefObject() { return of; } };
class CPhysicsShell
{
public:
	Fmatrix mXFORM;
	RigPart part{};
	RigModel* model = nullptr;
	ObjectContactCallbackFun* contact = nullptr;
	IKinematics* PKinematics() { return model; }
	RigPart* get_ElementByStoreOrder(u16) { return &part; }
	void add_ObjectContactCallback(ObjectContactCallbackFun* f) { contact = f; }
	void remove_ObjectContactCallback(ObjectContactCallbackFun*) { contact = nullptr; }
	void Enable() { note("body on"); }
	void Disable() {}
	void EnabledCallbacks(BOOL v) { note("body leads the bones %d", v); }
	void setForce(const Fvector&) {}
	void setTorque(const Fvector&) {}
	void set_ApplyByGravity(bool v) { note("falls %d", v); }
	bool AnimToVelocityState(float dt, float l, float w);
	void ToAnimBonesPositions(motion_history_state s) { note("body to the bones, %d", s); note_pose("root", model->LL_GetTransform(0)); }
	void CollideAll();
	void InterpolateGlobalTransform(Fmatrix* m) { note_pose("body at", *m); }
	void DisableCollision() {}
	void SetAnimated(bool) {}
};
struct CPhysicsShellHolder : IPhysicsShellHolder
{
	Fmatrix xform;
	CPhysicsShell* shell = nullptr;
	Fmatrix& XFORM() { return xform; }
	void processing_activate() { note("works"); }
	void processing_deactivate() { note("rests"); }
};
typedef std::map<u16, void*> BONE_P_MAP;
CPhysicsShell* P_build_Shell(IPhysicsShellHolder*, bool, BONE_P_MAP*, bool);
inline void destroy_physics_shell(CPhysicsShell*& s) { s = nullptr; }
inline void get_diff_value(const Fmatrix& a, const Fmatrix& b, float& l, float& r) { l = a.c.distance_to(b.c); r = a.i.x; }

#include "xr_rs_rules.h"
#if __has_include("interactive_motion.h")
#include "interactive_motion.h"
#endif
