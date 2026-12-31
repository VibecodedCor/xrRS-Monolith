// Test-rig stand-in for people, corpses and grenades with only the fields that count. For the pieces
// about squads and about what NPCs say and fear.
#pragma once
#include "common.h"
#include <memory>
#include <unordered_map>

#define START_PROFILE(...) {
#define STOP_PROFILE }
#define PROF_EVENT(...)
#define PROF_CAT(x) 0
#define DECLARE_SCRIPT_REGISTER_FUNCTION
#define xr_stdcall
#define __int32 int
#define _alloca __builtin_alloca
#define ZeroMemory(d, n) memset((void*)(d), 0, (n))
#define CopyMemory(d, s, n) memcpy((void*)(d), (s), (n))
template <class K, class V> using xr_unordered_flat_map = std::unordered_map<K, V>;
enum { STYPE_VISIBLEFORAI = 4 };
struct xr_token { LPCSTR name; int id; };
struct SRotation { float yaw, pitch, roll; SRotation(float y = 0, float p = 0, float r = 0) : yaw(y), pitch(p), roll(r) {} };
struct NET_Packet { void w(const void*, u32) {} };
struct IReader
{
	IReader(const void*, int) {}
	void* pointer() const { return nullptr; }
	void advance(int) {}
};
class intrusive_base
{
	u32 count = 0;
	template <class T> friend class intrusive_ptr;
public:
	virtual ~intrusive_base() {}
};
template <class T>
class intrusive_ptr
{
	T* p;
	void drop() { if (p && !--p->count) delete p; }
public:
	intrusive_ptr(T* o = nullptr) : p(o) { if (p) ++p->count; }
	intrusive_ptr(const intrusive_ptr& o) : intrusive_ptr(o.p) {}
	~intrusive_ptr() { drop(); }
	intrusive_ptr& operator=(const intrusive_ptr& o) { if (o.p) ++o.p->count; drop(); p = o.p; return *this; }
	T* operator->() const { return p; }
	T& operator*() const { return *p; }
	bool operator!() const { return !p; }
};
namespace ALife
{
	typedef u16 _OBJECT_ID;
}

// ---- objects: the fields are those of the engine's CObject and in the same order ----
typedef u64 CLASS_ID;
struct RigPlace { u32 vertex = 0; u32 level_vertex_id() const { return vertex; } };
struct RigSpatial { struct { u32 type = STYPE_VISIBLEFORAI; } spatial; };
typedef const RigSpatial* ISpatialShared;
class CObject
{
public:
	union ObjectProperties
	{
		struct { u32 net_ID : 16; u32 bActiveCounter : 8; u32 bEnabled : 1; u32 bVisible : 1; u32 bDestroy : 1; u32 net_Local : 1; u32 net_Ready : 1; u32 net_SV_Update : 1; u32 crow : 1; u32 bPreDestroy : 1; };
		u32 storage;
	};
	CLASS_ID CLS_ID = 0;
	u32 odd = 0;
	ObjectProperties Props;
	shared_str NameObject;
	CObject* Parent = nullptr;
	u32 dwFrame_UpdateCL = 0, dwFrame_AsCrow = 0;
	Fvector position{};
	RigPlace place;
	RigSpatial spatial_part;
	ISpatialShared SpatialComponent = &spatial_part;
	CObject() { Props.storage = 0; }
	virtual ~CObject() {}
	u16 ID() const { return Props.net_ID; }
	bool getDestroy() const { return Props.bDestroy; }
	CObject* H_Parent() const { return Parent; }
	const Fvector& Position() const { return position; }
	void Center(Fvector& c) const { c = position; }
	struct RigForm { void getHPB(float&, float&, float&) const {} };
	RigForm XFORM() const { return {}; }
	const RigPlace& ai_location() const { return place; }
	const shared_str& cNameSect() const { return NameObject; }
	const shared_str& cName() const { return NameObject; }
};
class CScriptGameObject { public: const CObject* of; };
class CGameObject : public CObject
{
public:
	mutable CScriptGameObject script{this};
	CScriptGameObject* lua_game_object() const { return &script; }
};
class CExplosive { public: virtual ~CExplosive() {} virtual u16 CurrentParentID() const { return 0xffff; } };
class CMissile : public CGameObject { public: u32 end = 0; u32 destroy_time() const { return end; } };
class CGrenade : public CMissile, public CExplosive { public: u16 thrower = 0xffff; u16 CurrentParentID() const override { return thrower; } };
class CBarrel : public CGameObject, public CExplosive {};
class CEntity : public CGameObject
{
public:
	bool alive = true;
	u16 killer = 0xffff;
	u16 killer_id() const { return killer; }
	bool g_Alive() const { return alive; }
};
class CEntityAlive : public CEntity
{
public:
	int side = 0;
	bool is_human = false;
	bool human_being() const { return is_human; }
	bool is_relation_enemy(const CEntityAlive* o) const { return side != o->side; }
};

