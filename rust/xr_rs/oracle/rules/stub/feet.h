// Test-rig stand-in for what feet on the ground include: a person with two legs whose animations swing them, on a level of
// triangles with things on it.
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
#pragma pack(push, 1) // as in vector.h
#include "_plane.h"
#pragma pack(pop)
#include "_angles_excerpt.h"
#pragma pack(push, 1) // as in vector.h
#include "_fbox.h"
#pragma pack(pop)

inline u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; } // the sign of a NaN is up to the compiler
#define HX3(v) hx((v).x), hx((v).y), hx((v).z)
inline void note_pose(LPCSTR what, const Fmatrix& m) { note("%s %08x %08x %08x, %08x %08x %08x, %08x %08x %08x, %08x %08x %08x", what, HX3(m.i), HX3(m.j), HX3(m.k), HX3(m.c)); }
#define _BCL
#define _stdcall
#define ENGINE_API
#define XRPHYSICS_API
#define _alloca alloca
#define CopyMemory memcpy
#define PROF_EVENT(...)
#define PROF_CAT(x)
static const u16 BI_NONE = u16(-1);
#define UCalc_Interval (u32(100))
#undef M_PI
#define M_PI 3.1415926535897932384626433832795f // the engine's: a float
namespace xray { class noncopyable {}; }
template <class T> bool _valid(const T&) { return true; }
template <class T> struct buffer_vector : std::vector<T> { buffer_vector(void*, u32) {} };
template <class T, int n> struct svector : std::vector<T> {};
inline char* itoa(int v, char* s, int) { sprintf(s, "%d", v); return s; }
#define ZeroMemory(p, n) memset(p, 0, n)
using std::swap;
#define MAX_OF(...) // only for a function that nothing calls

// mathutils.h
extern const float phInfinity;
IC float* cast_fp(Fvector& v) { return (float*)&v; }
IC const float* cast_fp(const Fvector& v) { return (const float*)&v; }
IC Fvector& cast_fv(float* p) { return *(Fvector*)p; }
IC const Fvector& cast_fv(const float* p) { return *(const Fvector*)p; }

// The model
struct MotionID
{
	union { struct { u16 idx, slot; }; u32 val; };
	MotionID() { val = u32(-1); }
	bool valid() const { return val != u32(-1); }
};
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
	void (*Callback)(CBlend*) = nullptr;
	void* CallbackParam = nullptr;
	u32 dwFrame = 0;
	float swing = .5f, bend = .5f, phase = 0; // the rig's: what the animation looks like
	ECurvature blend_state() const { return blend; }
	bool update(float dt, void*)
	{
		timeCurrent += dt * speed;
		if (blend == eAccrue) blendAmount = _min(blendAmount + dt * 4, blendPower);
		else blendAmount -= dt * 4;
		if (timeTotal > 0) while (timeCurrent > timeTotal) timeCurrent -= timeTotal;
		return blend == eFalloff && blendAmount <= 0;
	}
};
enum { esmIdle = 1 << 6 };
class motion_marks
{
public:
	typedef std::pair<float, float> interval;
	typedef xr_vector<interval> STORAGE;
	STORAGE intervals;
	bool is_empty() const { return intervals.empty(); }
	const interval* pick_mark(const float& t) const
	{
		for (auto& i : intervals)
		{
			if (i.first <= t && i.second >= t) return &i;
			if (i.first > t) break;
		}
		return nullptr;
	}
	float time_to_next_mark(float time) const
	{
		float least = FLT_MAX;
		for (auto& i : intervals) if (i.first - time > 0.f && i.first - time < least) least = i.first - time;
		return least;
	}
};
struct CMotionDef { xr_vector<motion_marks> marks; u16 flags = 0; };
struct shared_motions
{
	xr_vector<CMotionDef> defs;
	std::map<shared_str, u16> names;
	const xr_vector<CMotionDef>* motion_defs() const { return &defs; }
	const std::map<shared_str, u16>* motion_map() const { return &names; }
	shared_str id() const { return "motions"; }
};
struct SJointLimit { Fvector2 limit; };
struct CBoneData
{
	u16 id = 0, parent = BI_NONE;
	Fmatrix bind_transform;
	struct { SJointLimit limits[3]; } IK_data;
	u16 GetParentID() const { return parent; }
};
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
	void set_callback(u32 t, Fn* c, void* p, BOOL o = FALSE) { type = t; call = c; param = p; overwrite = o; }
};
typedef CBoneInstance::Fn* BoneCallback;
enum { bctCustom = 2 };
struct SEnumVerticesCallback { virtual void operator()(const Fvector& p) = 0; };
struct IKinematicsAnimated;
#define RIG_OWN_LINES
inline LPCSTR xr_rs_line_of_config(void* ini, LPCSTR section, LPCSTR key, int);
struct RigUserData
{
	bool on = false, align_toe = false;
	Fvector normal, direction;
	bool section_exist(LPCSTR) const { return on; }
	u16 r_u16(LPCSTR, LPCSTR) const { return 2; }
	bool r_bool(LPCSTR, LPCSTR) const { return align_toe; }
	Fvector r_fvector3(LPCSTR, LPCSTR l) const { return strcmp(l, "foot_normal") ? direction : normal; }
	LPCSTR line(LPCSTR s, LPCSTR l) const // as the file has it
	{
		static string256 text;
		if (!on) return nullptr;
		if (!strcmp(l, "num_limbs")) return "2";
		if (!strcmp(l, "bones")) return r_string(s, l);
		if (!strcmp(l, "align_toe")) return align_toe ? "on" : "off";
		const Fvector v = r_fvector3(s, l);
		sprintf(text, "%.9g, %.9g, %.9g", v.x, v.y, v.z);
		return text;
	}
	LPCSTR r_string(LPCSTR s, LPCSTR) const { return s[7] == '0' ? "bip01_l_thigh,bip01_l_calf,bip01_l_foot,bip01_l_toe0" : "bip01_r_thigh,bip01_r_calf,bip01_r_foot,bip01_r_toe0"; }
};
inline LPCSTR xr_rs_line_of_config(void* ini, LPCSTR section, LPCSTR key, int) { return ((RigUserData*)ini)->line(section, key); }
class IKinematics
{
public:
	struct pick_result { Fvector normal; float dist; Fvector tri[3]; };
	std::vector<CBoneData> bones;
	std::vector<CBoneInstance> poses;
	std::vector<xr_vector<Fvector>> vertices;
	RigUserData data;
	void* param = nullptr;
	Fplane top; // of a thing: what a ray meets
	virtual ~IKinematics() {}
	RigUserData* LL_UserData() { return &data; }
	u16 LL_BoneCount() const { return u16(poses.size()); }
	u16 LL_BoneID(LPCSTR n) const;
	LPCSTR LL_BoneName_dbg(u16) const { return "bone"; }
	u16 LL_GetBoneRoot() const { return 0; }
	CBoneData& LL_GetData(u16 i) { return bones[i]; }
	CBoneInstance& LL_GetBoneInstance(u16 i) { return poses[i]; }
	Fmatrix& LL_GetTransform(u16 i) { return poses[i].mTransform; }
	Fmatrix& LL_GetTransform_R(u16 i) { return poses[i].mRenderTransform; }
	void LL_GetBindTransform(xr_vector<Fmatrix>& all);
	void EnumBoneVertices(SEnumVerticesCallback& c, u16 bone) { for (auto& v : vertices[bone]) c(v); }
	void* GetUpdateCallbackParam() { return param; }
	bool PickBone(const Fmatrix&, pick_result& r, float dist, const Fvector& start, const Fvector& dir, u16);
	virtual Fmatrix local(u16 bone) = 0;
	void Bone_Calculate(CBoneData* bd, Fmatrix* parent);
	void Bone_GetAnimPos(Fmatrix& pos, u16 id, u8 channels, bool ignore_callbacks);
};
struct IKinematicsAnimated
{
	std::vector<CBlend*> blends;
	shared_motions motions;
	virtual ~IKinematicsAnimated() {}
	bool LL_IsBlendInPool(const CBlend* b) const { return std::find(blends.begin(), blends.end(), b) != blends.end(); }
	u16 LL_MotionsSlotCount() const { return 1; }
	const shared_motions& LL_MotionsSlot(u16) const { return motions; }
	const CMotionDef* LL_GetMotionDef(MotionID m) const { return &motions.defs[m.idx % motions.defs.size()]; }
	bool LL_HasMotion(MotionID m) const { return !m.slot && m.idx < motions.defs.size(); }
	std::pair<LPCSTR, LPCSTR> LL_MotionDefName_dbg(MotionID m) const
	{
		for (auto& n : motions.names) if (n.second == m.idx) return {*n.first, *motions.id()};
		return {nullptr, *motions.id()};
	}
	u32 LL_PartBlendsCount(u32) const { return u32(blends.size()); }
	CBlend* LL_PartBlend(u32, u32 i) { return blends[i]; }
	void UpdateTracks() {}
};
struct IRenderVisual { virtual ~IRenderVisual() {} virtual IKinematics* dcast_PKinematics() = 0; virtual IKinematicsAnimated* dcast_PKinematicsAnimated() = 0; };
struct RigModel : IRenderVisual, IKinematics, IKinematicsAnimated
{
	IKinematics* dcast_PKinematics() override { return this; }
	IKinematicsAnimated* dcast_PKinematicsAnimated() override { return this; }
	Fmatrix local(u16 bone) override;
};

// Objects
class CObject
{
public:
	Fmatrix xform;
	RigModel* visual = nullptr;
	virtual ~CObject() {}
	Fmatrix& XFORM() { return xform; }
	Fvector& Position() { return xform.c; }
	RigModel* Visual() const { return visual; }
	void Center(Fvector& c) const { c = xform.c; }
	float Radius() const { return 1; }
	u16 ID() const { return 1; }
	shared_str cName() const { return "person"; }
	shared_str cNameSect() const { return "person"; }
	shared_str cNameVisual() const { return "person"; }
};
class CPhysicsShellHolder;
class CGameObject : public CObject
{
public:
	typedef void visual_callback(IKinematics*);
	std::vector<visual_callback*> callbacks;
	bool alive = false;
	CGameObject* cast_entity_alive() { return alive ? this : nullptr; }
	virtual CPhysicsShellHolder* cast_physics_shell_holder() { return nullptr; }
	void add_visual_callback(visual_callback* c) { callbacks.push_back(c); }
	void remove_visual_callback(visual_callback* c) { callbacks.erase(std::find(callbacks.begin(), callbacks.end(), c)); }
	std::vector<visual_callback*>& visual_callbacks() { return callbacks; }
};
class CIKLimbsController;
class CPhysicsShellHolder : public CGameObject
{
public:
	void* m_pPhysicsShell = nullptr;
	CIKLimbsController* feet = nullptr;
	CPhysicsShellHolder* cast_physics_shell_holder() override { return this; }
	CIKLimbsController* character_ik_controller() { return feet; }
};
namespace EActorCameras { enum EActorCameras { eacFirstEye = 0, eacLookAt }; }
struct CActor : CPhysicsShellHolder { int cam = 0; int active_cam() const { return cam; } };
CActor* Actor();

// The level
struct SGameMtl
{
	enum { flPassable = 1 << 0, flActorObstacle = 1 << 1, flClimable = 1 << 2 };
	Flags32 Flags;
};
struct RigMaterials { SGameMtl all[8]; SGameMtl* GetMaterialByIdx(u32 i) { return &all[i]; } };
extern RigMaterials GMLib;
namespace CDB { struct TRI { u32 verts[3]; u32 material; }; }
namespace collide
{
	enum { rqtBoth };
	struct rq_result { CObject* O = nullptr; float range = 0; int element = 0; };
}
struct RigSpace
{
	std::vector<CDB::TRI> tris;
	std::vector<Fvector> verts;
	CDB::TRI* GetStaticTris() { return tris.data(); }
	Fvector* GetStaticVerts() { return verts.data(); }
	BOOL RayPick(const Fvector& start, const Fvector& dir, float range, int, collide::rq_result& R, CObject* ignore);
};
struct RigLevel { RigSpace ObjectSpace; };
RigLevel& Level();
extern RigLevel* g_pGameLevel;
struct RigDeviceWithCamera : RigDevice { Fvector vCameraPosition{}; bool paused = false; bool Paused() const { return paused; } };
extern RigDeviceWithCamera DeviceWithCamera;
#define Device DeviceWithCamera
struct RigRender { struct { BOOL testSphere_dirty(Fvector&, float) { return TRUE; } } ViewBase; };
extern RigRender* Render;
extern Fmatrix Fidentity;

#if __has_include("xr_rs_rules_answer.h") // before Rust
#include "xr_rs_rules_answer.h"
#endif
#define Msg note // what the log hears is the same
