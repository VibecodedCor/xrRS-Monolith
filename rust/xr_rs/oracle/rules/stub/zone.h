// Test-rig stand-in for what the anomalies include, and the base of the ones for artefacts and detectors. Objects have only the fields that count, and
// whatever a zone has done to them, to a light, a sound or the physics is written down.
#pragma once
#include "common.h"
template <class T> struct _quaternion;
#ifdef RIG_VECTOR4
#pragma pack(push, 1) // as in vector.h
#include "_vector4.h"
#pragma pack(pop)
#else
struct Fvector4 { float x, y, z, w; };
#endif
#ifndef RIG_COLORS
typedef unsigned char BYTE;
#endif
#define PI_MUL_4 12.5663706143591729538505735331180f
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_sphere.h"
#include "_color.h"
#pragma pack(pop)

#ifdef RIG_CAMERA
struct RigDeviceWithCamera : RigDevice { u32 TimerAsync() const { return dwTimeGlobal; } Fvector vCameraPosition{}, vCameraDirection{}, vCameraTop{}, vCameraRight{}; Fmatrix mInvView, mFullTransform;
	u32 dwWidth = 1920, dwHeight = 1080;
	float fFOV = 67.5f;
	float GetPerceivedDist(const Fvector& p) const { return vCameraPosition.distance_to(p) * tanf(deg2rad(fFOV) * .5f); }
};
extern RigDeviceWithCamera DeviceWithCamera;
#define Device DeviceWithCamera
#endif

inline u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; } // the sign of a NaN is up to the compiler
#define HX3(v) hx((v).x), hx((v).y), hx((v).z)

#define PROF_EVENT(...)
#define PROF_CAT(x)
#define DECLARE_SCRIPT_REGISTER_FUNCTION
#define __forceinline inline
#define ENGINE_API
#ifndef flt_max
#define flt_max FLT_MAX
#endif
static const Fvector zero_vel = {0.f, 0.f, 0.f};
template <class T, int N> struct svector
{
	T array[N];
	u32 count = 0;
	void resize(int) {}
	void push_back(const T& t) { array[count++] = t; }
	T& operator[](u32 i) { return array[i]; }
	const T& operator[](u32 i) const { return array[i]; }
	const T* begin() const { return array; }
};
// Counts nothing: a rig may leak
template <class T> struct intrusive_ptr
{
	T* p = nullptr;
	intrusive_ptr(T* _p = nullptr) : p(_p) {}
	T* get() const { return p; }
	operator T*() const { return p; }
	T* operator->() const { return p; }
};

namespace ALife { enum EHitType { eHitTypeBurn, eHitTypeRadiation = 3, eHitTypeWound = 5, eHitTypeExplosion = 8, eRigHitTypes = 15 }; }
enum { GE_HIT = 1, GE_ZONE_STATE_CHANGE, eGameIDSingle = 1 };
enum { cftObject, cftShape };
enum { STYPE_VISIBLEFORAI = 8, STYPE_COLLIDEABLE = 16, STYPE_SHAPE = 32 };
enum { rsR2 = 1, rsR3 = 2, rsR4 = 4 };
enum { st_Effect, sg_SourceType };
static const u16 BI_NONE = u16(-1);
extern Flags32 psDeviceFlags;
int GameID();
bool IsGameTypeSingle();
bool OnServer();

class NET_Packet
{
public:
	std::vector<u32> words;
	u16 type = 0;
	u32 at = 0;
	void w_u8(u8 v) { words.push_back(v); }
	void w_u16(u16 v) { words.push_back(v); }
	u8 r_u8() { return u8(words[at++]); }
	void r_u8(u8& v) { v = u8(words[at++]); }
	void write_start() {}
	void read_start() {}
};
struct IReader { u8 next = 0; u8 r_u8() { return next; } };
class CObject;
class CGameObject;
class CSE_Abstract { public: virtual ~CSE_Abstract() {} };
struct SHit
{
	enum { PACKET_TYPE = GE_HIT };
	float power = 0, impulse = 0;
	Fvector dir{}, p_in_bone_space{};
	u16 id = 0, whoID = 0, weaponID = 0;
	int boneID = 0;
	ALife::EHitType hit_type{};
	CObject* who = nullptr;
	float damage() const { return power; }
	s16 bone() const { return s16(boneID); }
	const Fvector& direction() const { return dir; }
	const Fvector& bone_space_position() const { return p_in_bone_space; }
	float phys_impulse() const { return impulse; }
	ALife::EHitType type() const { return hit_type; }
	SHit() {}
	SHit(float p, Fvector& d, CObject*, u16 bone, Fvector pos, float i, ALife::EHitType t, float, bool)
		: power(p), impulse(i), dir(d), p_in_bone_space(pos), boneID(bone), hit_type(t) {}
	void GenHeader(u16, u16 _id) { id = _id; }
	void Write_Packet_Cont(NET_Packet& P) const
	{
		P.type = GE_HIT;
		P.words = {id, whoID, weaponID, hx(power), hx(impulse), HX3(dir), HX3(p_in_bone_space), u32(u16(boneID)), u32(hit_type)};
	}
	void Write_Packet(NET_Packet& P) const { Write_Packet_Cont(P); }
};

#ifndef RIG_OTHER_VISUALS
struct IRenderVisual { virtual ~IRenderVisual() {} };
struct IKinematics : IRenderVisual {};
#else
#pragma pack(push, 1) // as in vector.h
#include "_fbox.h"
#include "_rect.h"
#pragma pack(pop)
struct vis_data { Fbox box; };
struct IRenderVisual { virtual ~IRenderVisual() {} vis_data& getVisData(); };
struct IKinematics : IRenderVisual
{
	vis_data vis;
	Fmatrix bone;
	Fmatrix& LL_GetTransform(u16) { return bone; }
	u16 LL_BoneID(LPCSTR) { return 2; }
	u16 LL_BoneID(const shared_str&) { return 2; }
	void LL_SetBoneVisible(u16 b, BOOL v, BOOL) { note("bone %d %d", b, v); }
	void CalculateBones(BOOL = FALSE) {}
};
#endif
struct MotionID { int id = 0; bool valid() const { return true; } };
struct IKinematicsAnimated : IKinematics { void PlayCycle(MotionID m) { note("animation %d", m.id); } MotionID ID_Cycle_Safe(const shared_str& name) { return {atoi(*name)}; } };

class ICollisionForm
{
public:
	Fsphere sphere;
	virtual ~ICollisionForm() {}
	const Fsphere& getSphere() const { return sphere; }
	int Type() const { return cftShape; }
};
class CCF_Shape : public ICollisionForm
{
public:
#include "_shapes_excerpt.h"
	CObject* owner;
	xr_vector<shape_def>& Shapes() { return shapes; }
	BOOL Contact(CObject* O);
};

struct RigSpatial { struct { u32 type; } spatial; };
#ifndef RIG_EVENTS_FROM_ANYWHERE
#define RIG_EVENTS_FROM_ANYWHERE
#endif
class CScriptGameObject { public: u16 id; };
class CActor;
#ifdef RIG_FIELDS_OF_RUST
#include "fields.h"
#endif
class CObject
{
public:
	virtual ~CObject() {}
#ifdef RIG_FIELDS_OF_RUST
	alignas(8) Fmatrix xform;
	RIG_FORM(IRenderVisual, visual);
	RIG_STATE(RigBit<RIG_ENABLED> on; RigBit<RIG_VISIBLE> visible; RigBit<RIG_GOES> destroyed; RigBit<RIG_LOCAL> local;);
	void* none = nullptr;
#else
	u16 id = 0;
	bool destroyed = false, local = true, visible = true, on = true;
	Fmatrix xform;
	IRenderVisual* visual = nullptr;
#endif
	float radius = 1.f, mass = 1.f;
	CCF_Shape* form = nullptr;
	RigSpatial space{{STYPE_VISIBLEFORAI}};
	RigSpatial* SpatialComponent = &space;
	u16 ID() const { return id; }
	virtual CObject* H_Parent() const { return nullptr; }
	virtual CActor* cast_actor() { return nullptr; }
#ifdef RIG_HANDS_OF_PEOPLE
	virtual class CEntityAlive* cast_entity_alive() { return nullptr; }
#endif
	Fmatrix& XFORM() { return xform; }
	const Fmatrix& XFORM() const { return xform; }
	const Fvector& Position() const { return xform.c; }
	virtual void Center(Fvector& C) const { C.set(xform.c); C.y += radius * .3f; }
	float Radius() const { return form ? form->sphere.R : radius; }
	BOOL getDestroy() const { return destroyed; }
	BOOL Local() const { return local; }
	ICollisionForm* CFORM() const { return form; }
	IRenderVisual* Visual() const { return visual; }
	virtual shared_str cNameSect() const { return "zone"; }
	virtual BOOL AlwaysTheCrow() { return FALSE; }
	bool getEnabled() const { return on; }
	void setEnabled(BOOL b) { on = !!b; }
	void setVisible(BOOL b) { visible = !!b; }
	virtual void net_Relcase(CObject*) {}
	virtual void UpdateCL() {}
	virtual void shedule_Update(u32) {}
	virtual void net_Destroy() {}
};
class CGameObject : public CObject
{
public:
	mutable CScriptGameObject script;
	CScriptGameObject* lua_game_object() const { script.id = id; return &script; }
	virtual bool IsVisibleForZones() { return visible; }
	virtual bool feel_touch_on_contact(CObject*) { return true; }
	virtual CActor* cast_actor() { return nullptr; }
	virtual void OnEvent(NET_Packet& P, u16 type);
	virtual void Load(LPCSTR) {}
	virtual BOOL net_Spawn(CSE_Abstract*) { return TRUE; }
	virtual void net_Import(NET_Packet&) {}
	virtual void net_Export(NET_Packet&) {}
	virtual void save(NET_Packet&) {}
	virtual void load(IReader&) {}
	virtual void Hit(SHit*) {}
	virtual void OnMove() {}
	static void u_EventGen(NET_Packet& P, u32 type, u32) { P.type = u16(type); }
	RIG_EVENTS_FROM_ANYWHERE void u_EventSend(NET_Packet& P);
	void processing_activate() { note("processing on"); }
	void processing_deactivate() { note("processing off"); }
	void DestroyObject() { note("destroy"); }
};
class CSpaceRestrictor : public CGameObject
{
public:
	RigConfig* ini = nullptr; // what the level says about it
	RigConfig* spawn_ini() { return ini; }
	void Center(Fvector& C) const override { XFORM().transform_tiny(C, form->sphere.P); }
};
namespace Feel
{
	class Touch
	{
	public:
		xr_vector<CObject*> feel_touch;
		virtual ~Touch() {}
		virtual void feel_touch_new(CObject*) {}
		virtual void feel_touch_delete(CObject*) {}
		virtual bool feel_touch_contact(CObject*) { return true; }
		void feel_touch_update(Fvector& P, float R);
	};
}

class CParticlesObject
{
public:
	std::string name;
	int number;
	inline static std::map<std::string, int> all; // how many there are of a name
	void UpdateParent(const Fmatrix& m, const Fvector& v) { note("particles %d at %08x %08x %08x dir %08x speed %08x", number, HX3(m.c), hx(m.k.z), hx(v.y)); }
	void Play(bool) { note("particles %d %s play", number, name.c_str()); }
	void Stop(BOOL = FALSE) { note("particles %d stop", number); }
	bool IsPlaying() const { return true; }
	// For all handles, though nobody here asks for these
	void SetXFORM(const Fmatrix&) {}
	void SetLiveUpdate(BOOL) {}
	void SetAutoRemove(bool) {}
	bool IsLooped() const { return false; }
	bool PSI_alive() const { return true; }
};
namespace Particles { namespace Details {
	intrusive_ptr<CParticlesObject> Create(LPCSTR name, BOOL once, bool of_game = true);
	inline void Destroy(intrusive_ptr<CParticlesObject>& p) { if (p) note("particles %d gone", p->number), --CParticlesObject::all[p->name]; p = nullptr; }
} }
namespace ShaderBus { inline void copy_mask(const void*, const void*) {} }
class CParticlesPlayer
{
public:
	virtual ~CParticlesPlayer() {}
	int bones = 1, owner = 0;
	u16 GetRandomBone() { return bones ? u16(::Random.randI(bones)) : BI_NONE; }
	void StartParticles(const shared_str& s, const Fvector&, u16 by) { note("particles %s on %d by %d", *s, owner, by); }
	void StartParticles(const shared_str& s, u16 bone, const Fvector&, u16 by) { note("particles %s on %d bone %d by %d", *s, owner, bone, by); }
	void StopParticles(const shared_str& s, u16, bool) { note("no particles %s on %d", *s, owner); }
	void MakeXFORM(CObject* o, u16 bone, const Fvector& dir, const Fvector&, Fmatrix& m) { m = o->XFORM(); m.k = dir; m.c.x += bone; }
};
class ref_sound
{
public:
	LPCSTR name = "";
	bool plays = false;
	void* _feedback() const { return plays ? (void*)this : nullptr; }
	void* _handle() const { return *name ? (void*)this : nullptr; }
	// an empty one plays nothing, as in the engine
	void play_at_pos(CObject*, const Fvector& p, u32 loop = 0) { if (*name) note("sound %s %d at %08x %08x %08x", name, loop, HX3(p)); plays = *name && loop != 0; }
	void play(CObject*, u32 loop = 0) { if (*name) note("sound %s %d", name, loop); plays = *name && loop != 0; }
	void stop_deffered() { if (plays) note("sound %s fades", name); plays = false; }
	void set_frequency(float f) { if (plays) note("sound %s pitch %08x", name, hx(f)); }
	void set_volume(float f) { if (plays) note("sound %s volume %08x", name, hx(f)); }
	float get_length_sec() const { return 1.f; }
	void stop() { if (plays) note("sound %s stop", name); plays = false; }
	void create(LPCSTR n, int, int) { name = n; }
	void set_position(const Fvector& p) { note("sound %s moves to %08x %08x %08x", name, HX3(p)); }
	void destroy() { name = ""; plays = false; }
};
#ifndef RIG_OTHER_LIGHTS
class RigLight
{
public:
	LPCSTR name;
	bool active = false;
	bool get_active() const { return active; }
	void set_active(bool a) { note("light %s %d", name, a); active = a; }
	void set_range(float r) { note("light %s range %08x", name, hx(r)); }
	void set_position(const Fvector& p) { note("light %s at %08x %08x %08x", name, HX3(p)); }
	void set_color(float r, float g, float b) { note("light %s color %08x %08x %08x", name, hx(r), hx(g), hx(b)); }
	void set_color(const Fcolor& c) { set_color(c.r, c.g, c.b); }
};
typedef RigLight* ref_light;
class CLAItem { public: u32 CalculateBGR(float t, int& frame) { frame = int(t); return u32(t * 1000.f) * 2654435761u; } };
#endif

struct RigShell
{
	u16 id;
	bool active = true, heavy = true;
	void applyImpulse(const Fvector& d, float i) { note("impulse on %d: %08x %08x %08x by %08x", id, HX3(d), hx(i)); }
	bool isActive() const { return active; }
	void set_ApplyByGravity(bool on) { heavy = on; note("weight of the shell %d: %d", id, on); }
	bool get_ApplyByGravity() const { return heavy; }
};
class CPhysicsShellHolder : public CGameObject, public CParticlesPlayer
{
public:
	RigShell* shell = nullptr;
	Fvector speed{};
	float GetMass() const { return mass; }
	RigShell* PPhysicsShell() { return shell; }
	RigShell*& m_pPhysicsShell = shell;
	void PHGetLinearVell(Fvector& v) { v = speed; }
};
class CPHMovementControl
{
public:
	bool CharacterExist() const { return true; }
public:
	u16 id;
	float actual = 0.f;
	float GetVelocityActual() const { return actual; }
	void AddControlVel(const Fvector& v) { note("pull on %d: %08x %08x %08x", id, HX3(v)); }
	void SetVelocityLimit(float v) { note("limit on %d: %08x", id, hx(v)); }
	enum { peAtWall, peInAir, peOnGround };
	int environment = peOnGround;
	int Environment() const { return environment; }
	void SetApplyGravity(BOOL on) { note("weight of %d: %d", id, on); }
	void SetForcedPhysicsControl(bool on) { note("only the physics move %d: %d", id, on); }
	void GroundNormal(Fvector& n) const { n.set(.1f * id, 1.f, 0.f); }
	float GetMass() const { return 70.f + id; }
	void ApplyImpulse(const Fvector& d, float i) { note("impulse on walking %d: %08x %08x %08x by %08x", id, HX3(d), hx(i)); }
};
struct CCharacterPhysicsSupport { CPHMovementControl control; CPHMovementControl* movement() { return &control; } };
#ifndef RIG_OTHER_PEOPLE
class CEntityAlive : public CPhysicsShellHolder
{
public:
	bool alive = true;
	CCharacterPhysicsSupport support;
	BOOL g_Alive() const { return alive; }
	CCharacterPhysicsSupport* character_physics_support() { return &support; }
#ifdef RIG_HANDS_OF_PEOPLE
	int hands[3]{};
	void g_WeaponBones(int& l, int& r, int& r2) { l = hands[0], r = hands[1], r2 = hands[2]; }
	CEntityAlive* cast_entity_alive() override { return this; }
	struct Looks { bool use_simplified_visual() const { return false; } };
	Looks* cast_inventory_owner() { return nullptr; }
#endif
};
class CActor : public CEntityAlive
{
public:
	CActor* cast_actor() override { return this; }
};
#endif
#ifndef RIG_OTHER_ARTEFACT
class CArtefact : public CPhysicsShellHolder {};
#endif
#ifndef RIG_OTHER_BOLT
class CBolt : public CPhysicsShellHolder {};
#endif
class CBreakableObject : public CGameObject {};
class CPHDestroyableNotificate { public: CPhysicsShellHolder* holder; CPhysicsShellHolder* PPhysicsShellHolder() { return holder; } };
class CPHDestroyableNotificator { public: virtual void NotificateDestroy(CPHDestroyableNotificate*) {} };
class CPHUpdateObject
{
public:
	virtual ~CPHUpdateObject() {}
	void Activate() { note("physics on"); }
	void Deactivate() { note("physics off"); }
	virtual void PhTune(float) = 0;
	virtual void PhDataUpdate(float) = 0;
};

class CTelekinesis
{
public:
	std::vector<CPhysicsShellHolder*> up;
	virtual ~CTelekinesis() {}
	bool is_active_object(CPhysicsShellHolder* o) const { return std::find(up.begin(), up.end(), o) != up.end(); }
	void activate(CPhysicsShellHolder* o, float strength, float height, u32 time)
	{
		note("lift %d %08x %08x %u", o->ID(), hx(strength), hx(height), time);
		if (!is_active_object(o)) up.push_back(o);
	}
	void deactivate(CPhysicsShellHolder* o) { note("drop %d", o->ID()); remove_links(o); }
	void deactivate() { note("drop all %d", int(up.size())); up.clear(); }
	void clear_deactivate() { note("throw all %d", int(up.size())); up.clear(); }
	void schedule_update() { note("hovers"); }
	void remove_links(CObject* o) { up.erase(std::remove(up.begin(), up.end(), o), up.end()); }
};
class CTeleWhirlwind : public CTelekinesis
{
	Fvector center{};
public:
	void Load(LPCSTR) {}
	void SetCenter(const Fvector& c) { note("whirls at %08x %08x %08x", HX3(c)); center = c; }
	const Fvector& GetCenter() const { return center; }
	void SetOwnerID(u16) {}
	void ClearImpacts() {}
	void DrawOutImpact(Fvector& d, float& i) { d.set(0, 1, 0); i = 1.f; }
	// the same as the zones ask for it now
	void Place(const Fvector& c, u16) { SetCenter(c); }
	void ForgetPushes() {}
	float NextPush() { return 1.f; }
};

class CZoneEffector
{
public:
	CActor* m_pActor = nullptr;
	void Update(float d, float r, int type) { note("effector %08x %08x %d", hx(d), hx(r), type); }
	void Load(LPCSTR) {}
	void Stop() { note("effector stop"); }
};
struct CEnvironment { float wind_strength_factor = 0.f; Fvector wind_blast_direction{1.f, 0.f, 0.f}; };
class IGame_Persistent
{
public:
	struct grass_data { u16 id[16]; s8 anim[16]; Fvector pos[16]; float str_target[16], speed[16]; } grass_shader_data{};
	CEnvironment environment;
	struct { float pda_display_factor = 0, pda_psy_influence = 0, pda_displaybrightness = 0; } pda_shader_data;
	CEnvironment& Environment() { return environment; }
	void GrassBendersUpdate(u16 _id, u8& bender, u32&, const Fvector&, float radius, float, bool)
	{
		if (!bender) { bender = 3; grass_shader_data.id[3] = _id; }
		note("grass %d %08x", bender, hx(radius));
	}
	void GrassBendersRemoveByIndex(u8& bender)
	{
		if (bender) { note("no grass"); grass_shader_data.anim[bender] = 0; grass_shader_data.str_target[bender] = 0; }
		bender = 0;
	}
	void GrassBendersAddExplosion(u16, const Fvector&, const Fvector&, float, float speed, float, float radius) { note("grass blast %08x %08x", hx(speed), hx(radius)); }
	// As it was in IGame_Persistent.cpp
	float GrassBenderToValue(float& current, float go_to, float intensity, bool use_easing)
	{
		float diff = abs(current - go_to);
		float r_value = Device.fTimeDelta * intensity * (use_easing ? std::min(0.5f, diff) : 1.0f);
		if (diff - r_value <= 0) { current = go_to; return 0; }
		return current < go_to ? r_value : -r_value;
	}
	void SetPickableEffectorDOF(bool on) { note("dof %d", on); }
};
extern IGame_Persistent* g_pGamePersistent;
inline IGame_Persistent& GamePersistent() { return *g_pGamePersistent; }

#ifndef RIG_LEVEL
struct CLevel
{
	CObject *entity = nullptr, *control = nullptr;
	CObject* CurrentEntity() { return entity; }
	CObject* CurrentControlEntity() { return control; }
};
CLevel& Level();
#endif
bool script_says(u16 zone, u16 object);
#ifndef RIG_SCRIPTS
namespace luabind { template <class R> struct functor { R operator()(CScriptGameObject* a, CScriptGameObject* b) { return script_says(a->id, b->id); } }; }
struct RigEngine
{
	bool there = false; // is there a script that wants to be asked
	RigEngine& script_engine() { return *this; }
	template <class F> bool functor(LPCSTR, F&) { return there; }
};
RigEngine& ai();
#endif
