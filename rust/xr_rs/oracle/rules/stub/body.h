// Test-rig stand-in for what the bodies of people include: a model, a walker, a shell and a weapon that write down what they are
// told.
#pragma once
#include "common.h"
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
typedef unsigned char BYTE;
#define PI_MUL_4 12.5663706143591729538505735331180f
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_sphere.h"
#include "_fbox.h"
#include "_color.h"
#pragma pack(pop)
#undef M_SQRT1_2
#define M_SQRT1_2 0.707106781186547524401 // as in Microsoft's math.h: not a float

inline u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; } // the sign of a NaN is up to the compiler
#define HX3(v) hx((v).x), hx((v).y), hx((v).z)
inline void note_pose(LPCSTR what, const Fmatrix& m) { note("%s %08x %08x %08x, %08x %08x %08x, %08x %08x %08x, %08x %08x %08x", what, HX3(m.i), HX3(m.j), HX3(m.k), HX3(m.c)); }

#define PROF_EVENT(...)
#define PROF_CAT(x)
#define DECLARE_SCRIPT_REGISTER_FUNCTION
#define DEBUG_INFO 0
#define _BCL
#ifndef flt_max
#define flt_max FLT_MAX
#endif
static const u16 BI_NONE = u16(-1);
extern float phTimefactor, fixed_step;
namespace xray { class noncopyable {}; }
struct xrCriticalSection {};
struct RigDebug { template <class... A> void fatal(A...) { rig_fail("fatal"); } };
extern RigDebug Debug;
template <class T> bool _valid(const T&) { return true; }
#include "alife_space.h"

struct xr_token { LPCSTR name; int id; };
// The model
struct MotionID
{
	union { struct { u16 idx, slot; }; u32 val; };
	MotionID() { val = 0xffff; }
	bool valid() const { return val != 0xffff; }
};
struct CBlend
{
	enum ECurvature { eFREE_SLOT = 0, eAccrue, eFalloff };
	float blendAmount = 0, timeCurrent = 0, timeTotal = 1, blendPower = 0, speed = 1;
	ECurvature blend = eAccrue;
	ECurvature blend_state() const { return blend; }
	bool stops = false; // when it touches something
};
struct SBoneShape { enum { sfRemoveAfterBreak = 1 << 1 }; Flags16 flags; };
struct CBoneData;
typedef xr_vector<CBoneData*> vecBones;
typedef vecBones::iterator vecBonesIt;
struct CBoneData
{
	u16 id = 0, parent = BI_NONE;
	SBoneShape shape;
	vecBones children;
	u16 GetParentID() const { return parent; }
	u16 GetSelfID() const { return id; }
};
enum { bctCustom = 1, mh_unspecified = 0, mh_clear };
struct CBoneInstance
{
	Fmatrix mTransform;
	typedef void Callback(CBoneInstance*);
	Callback* call = nullptr;
	void* param = nullptr;
	Callback* callback() { return call; }
	void* callback_param() { return param; }
	u32 id = 0;
	void set_callback(u32, Callback* c, void* p, BOOL = FALSE) { note("bone %d held", id); call = c; param = p; }
	void reset_callback() { note("bone %d free", id); call = nullptr; param = nullptr; }
	void set_callback_overwrite(BOOL b) { note("bone %d by itself %d", id, b); }
};
struct vis_data { Fsphere sphere; };
struct IKinematics;
struct CModelIni { std::set<std::string> sections; bool feet = false, movable = false, moves = false; bool section_exist(LPCSTR s) const { return !strcmp(s, "ik") ? feet : movable; }
	bool line_exist(LPCSTR, LPCSTR) const { return movable; } bool r_bool(LPCSTR, LPCSTR) const { return moves; } };
struct IKinematicsAnimated;
struct IRenderVisual
{
	vis_data vis;
	virtual struct IKinematicsAnimated* dcast_PKinematicsAnimated() = 0;
	virtual ~IRenderVisual() {}
	vis_data& getVisData() { return vis; }
	virtual IKinematics* dcast_PKinematics() = 0;
};
struct IKinematics
{
	std::vector<CBoneData> bones;
	std::vector<CBoneInstance> poses;
	u64 visible = u64(-1);
	u16 root = 0;
	virtual ~IKinematics() {}
	u16 LL_BoneCount() const { return u16(bones.size()); }
	u16 LL_GetBoneRoot() const { return root; }
	void LL_SetBoneRoot(u16 r) { note("root %d", r); root = r; }
	CModelIni* ini = nullptr;
	CModelIni* LL_UserData() { return ini; }
	u64 LL_GetBonesVisible() const { return visible; }
	CBoneData& LL_GetData(u16 i) { return bones[i]; }
	CBoneInstance& LL_GetBoneInstance(u16 i) { return poses[i]; }
	Fmatrix& LL_GetTransform(u16 i) { return poses[i].mTransform; }
	u16 LL_BoneID(LPCSTR n) const { return !strcmp(n, "bip01_pelvis") ? 1 : !strcmp(n, "bip01_spine1") ? 2 : !strcmp(n, "bip01_neck") ? 3 : !strcmp(n, "bip01_head") ? 4 : BI_NONE; }
	void CalculateBones_Invalidate() { note("bones moved"); }
	void CalculateBones(BOOL all = FALSE) { note("bones %d", all); }
};
struct IKinematicsAnimated
{
	virtual ~IKinematicsAnimated() {}
	MotionID LL_MotionID(LPCSTR n)
	{
		u32 sum = 0;
		for (; *n; ++n) sum = sum * 31 + u8(*n);
		MotionID m;
		m.val = sum % 7 ? sum | 0x10000 : 0xffff; // some are not there
		return m;
	}
	CBlend* PlayCycle(const MotionID& m, BOOL = TRUE, void* = nullptr, void* = nullptr, u8 channel = 0);
	void PlayCycle(LPCSTR n) { note("cycle %s", n); }
	// The one with a MotionID plays nothing if there is no such motion, like the engine's
	void LL_SetChannelFactor(u16 c, float f) { note("channel %d %08x", c, hx(f)); }
};
struct RigModel : IRenderVisual, IKinematics, IKinematicsAnimated { IKinematics* dcast_PKinematics() override { return this; } IKinematicsAnimated* dcast_PKinematicsAnimated() override { return this; } };
struct RigStillModel : IRenderVisual, IKinematics { IKinematics* dcast_PKinematics() override { return this; } IKinematicsAnimated* dcast_PKinematicsAnimated() override { return nullptr; } };

// Objects
class CObject;
class CActor;
class CEntityAlive;
class CPhysicsShellHolder;
class CCharacterPhysicsSupport;
class CPhysicsShell;
class NET_Packet
{
public:
	void w_u8(u8 v) { note("save %d", v); }
	void w_u16(u16 v) { note("save %d", v); }
	void w_u64(u64 v) { note("save %llx", v); }
	void w_vec3(const Fvector& v) { note("save %08x %08x %08x", HX3(v)); }
};
struct IReader {};
struct IPhysicsShellHolder { virtual ~IPhysicsShellHolder() {} };
class CObject
{
public:
	virtual ~CObject() {}
	u16 id = 0;
	Fmatrix xform;
	IRenderVisual* visual = nullptr;
	struct { struct { Fsphere sphere; } spatial; } space, *SpatialComponent = &space;
	Fbox box;
	CObject* parent = nullptr;
	u16 ID() const { return id; }
	Fmatrix& XFORM() { return xform; }
	const Fmatrix& XFORM() const { return xform; }
	Fvector& Position() { return xform.c; }
	const Fvector& Position() const { return xform.c; }
	IRenderVisual* Visual() const { return visual; }
	const Fbox& BoundingBox() const { return box; }
	CObject* H_Parent() const { return parent; }
	bool Local() const { return true; }
	shared_str cNameSect() const { return "person"; }
	shared_str cName() const { return "person"; }
	void processing_deactivate() { note("sleeps"); }
};
struct RigAttachment { void OnParentCreatePhysicsShell() {} void OnParentDestroyPhysicsShell() {} };
class CGameObject : public CObject
{
public:
	int kind = 0; // 1: the player, 2: a person, 3: a mutant
	bool cast_actor() const { return kind == 1; }
	virtual class CAI_Stalker* cast_stalker() { return kind == 2 ? (class CAI_Stalker*)this : nullptr; }
	bool cast_base_monster() const { return kind == 3; }
	std::map<int, RigAttachment*> attached;
	std::map<int, RigAttachment*>* GetAttachments() { return &attached; }
};
struct CScriptHit;
struct SHit // Hit.h without its packets
{
	float power = 0, impulse = 0;
	Fvector dir{}, p_in_bone_space{};
	u16 whoID = 0, weaponID = 0, boneID = BI_NONE;
	ALife::EHitType hit_type = ALife::eHitTypeMax;
	CObject* who = nullptr;
	bool is_valide() const { return hit_type != ALife::eHitTypeMax; }
	float damage() const { return power; }
	const Fvector& direction() const { return dir; }
	const CObject* initiator() const { return who; }
	void invalidate() { hit_type = ALife::eHitTypeMax; }
	u16 bone() const { return boneID; }
	const Fvector& bone_space_position() const { return p_in_bone_space; }
	float phys_impulse() const { return impulse; }
	ALife::EHitType type() const { return hit_type; }
};

// Physics
struct SGameMtl;
struct dxGeomUserData { IPhysicsShellHolder* ph_ref_object; void* callback_data; };
struct dGeom { dxGeomUserData* data; };
struct dSurfaceParameters { float mu; };
struct dContact { struct { dGeom *g1, *g2; float depth; } geom; dSurfaceParameters surface; };
inline dxGeomUserData* PHRetrieveGeomUserData(dGeom* g) { return g ? g->data : nullptr; }
typedef void ObjectContactCallbackFun(bool&, bool, dContact&, SGameMtl*, SGameMtl*);
inline void StaticEnvironmentCB(bool&, bool, dContact&, SGameMtl*, SGameMtl*) {}
class CODEGeom
{
public:
	Fmatrix xform;
	int id = 0;
	void get_xform(Fmatrix& m) const { m = xform; }
	void set_bone_id(u16 b) { note("shape %d on %d", id, b); }
	void destroy() { note("shape %d gone", id); }
};
class CPhysicsElement
{
public:
	u16 m_SelfID = 0;
	std::vector<CODEGeom*> geoms;
	Fmatrix xform;
	Fvector center{}, speed{}, turn{};
	CODEGeom* geometry(u16 i) { return geoms[i]; }
	u16 numberOfGeoms() const { return u16(geoms.size()); }
	void remove_geom(CODEGeom* g) { note("shape %d off %d", g->id, m_SelfID); geoms.erase(std::find(geoms.begin(), geoms.end(), g)); }
	void add_geom(CODEGeom* g) { note("shape %d to %d", g->id, m_SelfID); geoms.push_back(g); }
	void GetGlobalTransformDynamic(Fmatrix* m) const { *m = xform; }
	void SetTransform(const Fmatrix& m, int) { note_pose("weapon at", m); xform = m; }
	const Fvector& mass_Center() const { return center; }
	void GetPointVel(Fvector& r, const Fvector& at) const { r.crossproduct(turn, at).add(speed); }
	void get_AngularVel(Fvector& r) const { r = turn; }
	void set_AngularVel(const Fvector& v) { note("weapon turns %08x %08x %08x", HX3(v)); }
	void set_LinearVel(const Fvector& v) { note("weapon flies %08x %08x %08x", HX3(v)); }
};
class CPhysicsShell
{
public:
	Fmatrix mXFORM;
	Fvector size{1, 1, 1}, center{};
	std::vector<CPhysicsElement*> parts;
	IKinematics* model = nullptr;
	bool active = true, gravity = true;
	bool enabled = true;
	bool isActive() const { return active; }
	bool isFullActive() const { return active; }
	bool isEnabled() const { return enabled; }
	void Enable() { note("shell on"); }
	void Deactivate() { note("shell off"); }
	void EnableCollision() { note("collides"); }
	void DisableCollision() { note("does not collide"); }
	void applyHit(const Fvector& p, const Fvector& d, float i, u16 bone, ALife::EHitType t) { note("body hit %08x %08x %08x at %08x %08x %08x by %08x bone %d kind %d", HX3(d), HX3(p), hx(i), bone, t); }
	void set_LinearVel(const Fvector& v) { note("speed %08x %08x %08x", HX3(v)); }
	void get_LinearVel(Fvector& v) { v.set(1, 2, 3); }
	void set_JointResistance(float f) { note("joints %08x", hx(f)); }
	void SetRagDoll() { note("ragdoll"); }
	void SetDeadBody() { note("dead body"); }
	void SetPrefereExactIntegration() { note("exact"); }
	void SetIgnoreSmall() { note("ignores small"); }
	void SetIgnoreDynamic() { note("ignores all"); }
	void SetAirResistance(float, float) {}
	void set_Kinematics(IKinematics* K) { note("has a model"); model = K; }
	void RunSimulation() { note("runs"); }
	void SetCallbacks() { note("moves the bones"); }
	void preBuild_FromKinematics(IKinematics* K) { note("skeleton"); model = K; }
	void SmoothElementsInertia(float f) { note("smooth %08x", hx(f)); }
	void set_PhysicsRefObject(IPhysicsShellHolder*) {}
	template <class T> void set_DisableParams(const T&) {}
	void Build() { note("built"); }
	void SetGlTransformDynamic(const Fmatrix& m) { note_pose("body at", m); }
	void GetGlobalTransformDynamic(Fmatrix* m) { m->c.add(Fvector().set(.1f, .2f, .3f)); }
	void InterpolateGlobalTransform(Fmatrix* m) { m->c.add(Fvector().set(.3f, .1f, .2f)); note("followed"); }
	bool get_ApplyByGravity() { return gravity; }
	void set_ApplyByGravity(bool b) { note("gravity %d", b); gravity = b; }
	void add_ObjectContactCallback(ObjectContactCallbackFun*) { note("through the world"); }
	void remove_ObjectContactCallback(ObjectContactCallbackFun*) { note("as before"); }
	void* data = nullptr;
	void* get_CallbackData() { return data; }
	void set_CallbackData(void* p) { note("data %d", p == this ? 1 : p ? 2 : 0); data = p; }
	void* PIsland() { return this; }
	void UnFreeze() { note("moves"); }
	IKinematics* PKinematics() { return model; }
	CPhysicsElement* get_PhysicsParrentElement(u16 bone) { return parts[bone % parts.size()]; }
	CPhysicsElement* get_ElementByStoreOrder(u16 i) { return parts[i]; }
};
struct CPHSynchronize {};
struct RigWorld
{
	u64 steps = 0;
	u64 StepsNum() const { return steps; }
	void Step() { note("step of the world"); ++steps; }
	void Freeze() { note("others still"); }
	void UnFreeze() { note("others go on"); }
};
RigWorld* physics_world();
typedef std::map<u16, void*> BONE_P_MAP;
CPhysicsShell* P_build_Shell(CObject*, bool, BONE_P_MAP* = nullptr, bool = false);
CPhysicsShell* P_create_Shell();
inline void phys_shell_verify_object_model(CObject&) {}
struct SAllDDOParams { void Load(void*) {} };
inline void destroy_physics_shell(CPhysicsShell*& s) { note("weapon shell gone"); s = nullptr; }
inline void get_box(const CPhysicsShell* s, const Fmatrix&, Fvector& size, Fvector& center) { size = s->size; center = s->center; }
bool ActivateShapeCharacterPhysicsSupport(Fvector& out, const Fvector& size, const Fvector& at, const Fmatrix&, bool, bool, CObject*);

typedef Flags8 flags8;
typedef xr_vector<int> PHNETSTATE_VECTOR;
class CSE_Abstract { public: shared_str s_name = "person"; int ini = 0; virtual ~CSE_Abstract() {} int& spawn_ini() { return ini; } };
class CSE_PHSkeleton : public CSE_Abstract { public: enum { flActive = 1, flSavedData = 2 }; Flags8 _flags; struct { PHNETSTATE_VECTOR bones; } saved_bones; };
class CPHSkeleton
{
public:
	virtual ~CPHSkeleton() {}
	virtual CPhysicsShellHolder* PPhysicsShellHolder() = 0;
	virtual void SpawnInitPhysics(CSE_Abstract*) = 0;
	void Spawn(CSE_Abstract* e) { note("appears"); SpawnInitPhysics(e); }
	void SaveNetState(NET_Packet&) {}
	void RespawnInit() { note("skeleton as new"); }
};
class CPHDestroyable
{
public:
	virtual ~CPHDestroyable() {}
	virtual bool CanRemoveObject() { return true; }
	virtual CPhysicsShellHolder* PPhysicsShellHolder() = 0;
	void Init() { note("whole"); }
	void Load(LPCSTR s) { note("pieces of %s", s); }
	void Destroy() { note("falls to pieces"); }
	void SheduleUpdate(u32 t) { note("pieces after %d", t); }
	void RespawnInit() { note("pieces as new"); }
};
class CPhysicsShellHolder : public CGameObject, public IPhysicsShellHolder
{
public:
	CPhysicsShell* m_pPhysicsShell = nullptr;
	CPhysicsShell*& PPhysicsShell() { return m_pPhysicsShell; }
	void deactivate_physics_shell() { note("shell stopped"); m_pPhysicsShell = nullptr; }
	u16 parts = 3;
	CPHSynchronize sync;
	u16 PHGetSyncItemsNumber() { return parts; }
	CPHSynchronize* PHGetSyncItem(u16) { return &sync; }
	CPhysicsShellHolder* PhysicsShellHolder() { return this; }
	virtual CCharacterPhysicsSupport* character_physics_support() { return nullptr; }
};
struct ICollisionHitCallback { virtual ~ICollisionHitCallback() {} };
extern bool is_single;
inline bool IsGameTypeSingle() { return is_single; }
struct CCustomZone : CObject {};
struct CInventoryItem { CPhysicsShellHolder it; void UpdateXForm() { note("weapon in the hand"); } CPhysicsShellHolder& object() { return it; } };
typedef CInventoryItem* PIItem;
struct RigInventory { PIItem item = nullptr; PIItem ActiveItem() { return item; } };
struct CInventoryOwner { RigInventory things; virtual ~CInventoryOwner() {} RigInventory& inventory() { return things; } };
enum { rtActor, rtStalker, rtMonsterMedium };
class CPHMovementControl
{
public:
	enum { actor, ai };
	Fbox box;
	Fvector speed{};
	bool exists = false;
	CPHMovementControl(CObject*) {}
	void AllocateCharacterObject(int t) { note("walker %d", t); }
	void SetRestrictionType(int t) { note("goes where %d goes", t); }
	void SetActorMovable(bool b) { note("the player moves it %d", b); }
	const Fbox& Box() const { return box; }
	Fvector GetVelocity() const { return speed; }
	void GetCharacterVelocity(Fvector& v) const { v = speed; }
	void GetDeathPosition(Fvector&) const {}
	bool CharacterExist() const { return exists; }
	void CreateCharacter() { note("walks"); exists = true; }
	void SetPhysicsRefObject(CObject*) {}
	void SetPosition(const Fvector& p) { note("walker at %08x %08x %08x", HX3(p)); }
	void SetVelocity(float, float, float) { note("walker stands"); }
	void EnableCharacter() { note("walker on"); }
	void SetNonInteractive(bool b) { note("walker led %d", b); }
	void ApplyHit(const Fvector& d, float i, ALife::EHitType t) { note("walker hit %08x %08x %08x by %08x kind %d", HX3(d), hx(i), t); }
	void DestroyCharacter() { note("walks no more"); exists = false; }
	void in_shedule_Update(u32 t) { note("walker after %d", t); }
	void NetRelcase(CObject*) {}
	CPHSynchronize* GetSyncItem() { return nullptr; }
	CObject* ParentObject() { return nullptr; }
};
struct CPHSoundPlayer { CPHSoundPlayer(CObject*) {} };
struct RigMoves { void ObjStartXform(Fmatrix&) {} CBlend* ControlBlend() { return nullptr; } };
class CEntityAlive : public CPhysicsShellHolder, public CInventoryOwner
{
public:
	bool alive = true, simple = false, moved = false, plays = false;
	u32 died = 0;
	int bl = -1, br = -1, br2 = -1;
	CModelIni* spawn = nullptr;
	RigMoves moves_it;
	CCharacterPhysicsSupport* support = nullptr;
	BOOL g_Alive() const { return alive; }
	u32 GetLevelDeathTime() const { return died; }
	bool use_simplified_visual() const { return simple; }
	bool IsPlaying() const { return plays; }
	bool animation_movement_controlled() const { return moved; }
	RigMoves* animation_movement() { return &moves_it; }
	void destroy_anim_mov_ctrl();
	CModelIni* spawn_ini() { return spawn; }
	void g_WeaponBones(int& l, int& r, int& r2) { l = bl; r = br; r2 = this->br2; }
	CCharacterPhysicsSupport* character_physics_support() override { return support; }
};
class CActor : public CEntityAlive { public: void* Holder() { return nullptr; } };
struct RigCover { bool in = false; const RigCover& current_params() const { return *this; } bool cover() const { return in; } };
class CAI_Stalker : public CEntityAlive
{
public:
	bool lies = false;
	RigCover moves;
	bool wounded() const { return lies; }
	RigCover& movement() { return moves; }
	struct RigGlobal { CBlend* now = nullptr; CBlend* blend() { return now; } bool callback_on_collision() { return now->stops; } } anim;
	struct RigAnims { RigGlobal& g; RigGlobal& global() { return g; } };
	RigAnims animation() { return {anim}; }
	CAI_Stalker* cast_stalker() override { return kind == 2 ? this : nullptr; }
};
class CWeaponShotgun : public CGameObject {};
class CWeaponAutomaticShotgun : public CGameObject {};
class CExplosive { public: virtual ~CExplosive() {} };
class RigGrenade : public CGameObject, public CExplosive {};
class CWeaponMagazined : public CGameObject
{
public:
	bool zoomed = false, scope = false;
	bool IsZoomed() const { return zoomed; }
	bool IsScopeAttached() const { return scope; }
};

// Animations that lead a body
struct interactive_motion
{
	bool on = false;
	virtual ~interactive_motion() {}
	bool is_enabled() const { return on; }
	void setup(const MotionID& m, CPhysicsShell*, float angle) { note("dies with %d turned %08x", m.val, hx(angle)); on = true; }
	void play() { note("dying"); if (chance(20)) on = false; }
	void update() { note("dies on"); if (chance(20)) on = false; }
};
struct imotion_position : interactive_motion {};
struct imotion_velocity : interactive_motion {};
inline void destroy(interactive_motion*& m) { if (m) note("died"); m = nullptr; }
struct physics_shell_animated
{
	bool touches;
	physics_shell_animated(CObject*, bool b) : touches(!b) { note(b ? "moves others" : "may touch"); }
	~physics_shell_animated() { note(touches ? "may not touch" : "moves nobody"); }
	bool update(const Fmatrix& m) { note_pose("shell moved", m); return true; }
};
struct interactive_animation : physics_shell_animated
{
	interactive_animation(CObject* o, CBlend* b) : physics_shell_animated(o, false) { note("with %08x", hx(b->timeTotal)); }
	bool update(const Fmatrix& m) { note_pose("touches", m); return chance(80); }
};
struct CIKLimbsController
{
	void Create(CObject*) { note("feet"); }
	void Destroy(CObject*) { note("no more feet"); }
	void Update() { note("feet on the ground"); }
};

// The world
struct xrXRC { int count; void ray_options(u32) {} void ray_query(void*, const Fvector&, const Fvector&, float); int r_count() { return count; } };
struct RigLevel
{
	struct { void* GetStaticModel() { return nullptr; } } ObjectSpace;
	struct { std::map<u16, CObject*> all; CObject* net_Find(u16 id) { auto i = all.find(id); return i == all.end() ? nullptr : i->second; } } Objects;
	CObject* player = nullptr;
	CObject* CurrentControlEntity() { return player; }
};
RigLevel& Level();
struct RigDeviceWithSize : RigDevice
{
	float near_by = 0, size = 0;
	float GetPerceivedDist(const Fvector&) { return near_by; }
	float CalcSSADynamic(const Fvector&, float) { return size; }
};
extern RigDeviceWithSize DeviceWithSize;
#define Device DeviceWithSize
struct CFrustum { bool sees = false; BOOL testSphere_dirty(Fvector&, float) { return sees; } };
struct RigRender { CFrustum ViewBase; };
extern RigRender* Render;
#define CInifile RigConfig
#define D3DCOLOR_XRGB(...) 0
#ifdef XR_USE_RUST
// xr_rs_config.h
struct SRustConfig { void* ctx; LPCSTR (*line)(void* ctx, LPCSTR section, LPCSTR key, int needed); };
struct CRustConfig
{
	const RigConfig& ini;
	explicit CRustConfig(const RigConfig& i) : ini(i) {}
	static LPCSTR line(void* ctx, LPCSTR section, LPCSTR key, int needed)
	{
		const RigConfig& ini = static_cast<CRustConfig*>(ctx)->ini;
		return needed || ini.line_exist(section, key) ? ini.r_string(section, key) : nullptr;
	}
	SRustConfig given = {this, line};
	operator const SRustConfig*() const { return &given; }
	template <class F> void read(const F& f) { const SRustConfig config = {this, line}; f(&config); }
};
#endif
