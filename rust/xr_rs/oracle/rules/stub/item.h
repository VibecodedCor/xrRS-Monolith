// Test-rig stand-in for what items include, on top of the one for anomalies: the people who have them,
// and a config that is written anew for every section.
#pragma once
#define RIG_LEVEL
#define RIG_SCRIPTS
#define RIG_OTHER_PEOPLE
#define RIG_OTHER_VISUALS
#include "zone.h"
#define R_ASSERT3(e, ...) R_ASSERT(e)
enum { GEG_PLAYER_USE_BOOSTER = 9 };

struct CItemIni : RigConfig
{
	BOOL r_bool(LPCSTR s, LPCSTR l) const { return RigConfig::r_bool(s, l); }
	BOOL r_bool(const shared_str& s, LPCSTR l) const { return r_bool(*s, l); }
	float r_float(LPCSTR s, LPCSTR l) const { return RigConfig::r_float(s, l); }
	float r_float(const shared_str& s, LPCSTR l) const { return r_float(*s, l); }
	u32 r_u32(LPCSTR s, LPCSTR l) const { return RigConfig::r_u32(s, l); }
	u32 r_u32(const shared_str& s, LPCSTR l) const { return r_u32(*s, l); }
	int r_s32(LPCSTR s, LPCSTR l) const { return RigConfig::r_s32(s, l); }
	LPCSTR r_string(LPCSTR s, LPCSTR l) const { return RigConfig::r_string(s, l); }
	LPCSTR r_string(const shared_str& s, LPCSTR l) const { return r_string(*s, l); }
	bool section_exist(LPCSTR) const { return true; }
};
#define pSettings ((CItemIni*)pSettings)
#define CInifile CItemIni
struct CStringTable { shared_str translate(LPCSTR s) { return s; } };
struct RigFiles { enum { flPrintLTX = 1 }; Flags32 m_Flags{}; };
static RigFiles FS;
template <class T> void Log(LPCSTR, T) {}

namespace ALife
{
	typedef u64 _TIME_ID;
	static const EHitType eHitTypeShock = EHitType(1), eHitTypeStrike = EHitType(7), eHitTypeChemicalBurn = EHitType(2), eHitTypeTelepatic = EHitType(4),
		eHitTypeFireWound = EHitType(6), eHitTypeLightBurn = EHitType(10);
	enum { eHitTypeMax = 11 };
}
class DLL_Pure { public: virtual ~DLL_Pure() {} virtual DLL_Pure* _construct() { return this; } };
class IDSGraphManager;
class CSE_ALifeInventoryItem { public: union mask_num_items { u8 common; }; };
struct CSE_ALifeItemAmmo : CSE_Abstract { u16 a_elapsed = 0; };
struct SPHNetState { Fvector position; };
template <class T> struct xr_deque : std::vector<T> {};
struct RigLevel { u32 timeServer() const { return Device.dwTimeGlobal; } template <class T> void RemoveObject_From_4CrPr(T*) {} template <class P> void Send(P&) {} };
inline RigLevel Level() { return {}; }
struct IAnticheatDumpable {};
static const LPCSTR WEAPON_MATERIAL_NAME = "bullet";
struct RigMaterials { u16 GetMaterialIdx(LPCSTR) { return 3; } };
static RigMaterials GMLib;

struct RigBones : IKinematics
{
	Fmatrix bones[4];
	Fmatrix& LL_GetTransform(u16 b) { return bones[b]; }
};
#define IKinematics RigBones
struct RigBody { void set_LinearVel(const Fvector& _v) { const Fvector v = Fvector().add(_v, zero_vel); note("dropped with %08x %08x %08x", HX3(v)); } };
// With what the one for anomalies does not need
class RigItemHolder : public CPhysicsShellHolder
{
public:
	RigBody body;
	CObject* parent = nullptr;
	CObject* H_Parent() const override { return parent; }
	Fvector& Position() { return xform.c; }
	const Fvector& Position() const { return xform.c; }
	void setVisible(BOOL b) { visible = !!b; }
	RigBody* PPhysicsShell() { return &body; }
	virtual void activate_physic_shell() { note("lies at %08x %08x %08x, %08x %08x %08x", HX3(xform.c), HX3(xform.i)); note("axes %08x %08x %08x, %08x %08x %08x", HX3(xform.j), HX3(xform.k)); }
};
#define CPhysicsShellHolder RigItemHolder
class CInventoryItem;
class CTorch;
class CBackpack;
class CAttachableItem
{
public:
	virtual ~CAttachableItem() {}
	virtual DLL_Pure* _construct() { return nullptr; }
	virtual CAttachableItem* cast_attachable_item() { return this; }
	virtual CInventoryItem* cast_inventory_item() { return nullptr; }
	virtual void reload(LPCSTR) {}
	virtual void OnH_A_Chield() {}
	virtual void OnH_A_Independent() {}
};
class CWeaponAmmo;
class CPhysicItem : public RigItemHolder
{
public:
	bool m_ready_to_destroy = false;
	virtual BOOL net_Spawn(CSE_Abstract*) { return TRUE; }
	virtual void net_Destroy() {}
	virtual void renderable_Render(IDSGraphManager*) {}
};

class CEntityAlive;
#include "inventory_item.h"
struct SMedicineInfluenceValues { void Load(const shared_str&) {} };
enum EBoostParams { eBoostHpRestore, eBoostMaxCount };
static const LPCSTR ef_boosters_section_names[] = {"boost_health_restore"};
struct SBooster { void Load(const shared_str&, EBoostParams) {} };
struct RigConditions
{
	void ApplyInfluence(const SMedicineInfluenceValues&, const shared_str&) { note("eaten"); }
	void ApplyBooster(const SBooster&, const shared_str&) { note("feels better"); }
};
class CInventory
{
public:
	xr_vector<CInventoryItem*> m_all;
	CInventoryItem* slots[LAST_SLOT + 1]{};
	CInventoryItem* ItemFromSlot(u16 s) const { return slots[s]; }
	void Ruck(CInventoryItem*, bool);
	void InvalidateState() {}
};
class CInventoryOwner
{
public:
	virtual ~CInventoryOwner() {}
	CInventory bag, *m_inventory = &bag;
	bool simple = false, wears = false, sells = true;
	CInventory& inventory() { return bag; }
	bool use_simplified_visual() const { return false; } // nobody is any more
	bool attached(const void*) const { return wears; }
	bool AllowItemToTrade(const CInventoryItem*, const SInvItemPlace&) const { return sells; }
};
class CEntityAlive : public RigItemHolder
{
public:
	int left = 0, right = 1;
	bool is_monster = false;
	RigConditions all;
	RigConditions& conditions() { return all; }
	const Fvector& Direction() const { return xform.k; }
	void* cast_base_monster() { return is_monster ? this : nullptr; }
	void g_WeaponBones(int& l, int& r, int& r2) { l = left; r = r2 = right; }
};
struct RigCamera { Fvector vDirection{0, 0, 1}; };
class CActor : public CEntityAlive, public CInventoryOwner
{
public:
	RigCamera camera;
	bool sees_at_night = false;
	RigCamera* cam_Active() { return &camera; }
	bool GetNightVisionStatus() const { return sees_at_night; }
	void SwitchNightVision(bool on, bool sound = true) { note("night vision %d %d", on, sound); sees_at_night = on; }
};
class CPerson : public CEntityAlive, public CInventoryOwner {};
inline CInventoryOwner* owner_of(const CInventory*);
IC CInventoryOwner& CInventoryItem::inventory_owner() const { return *dynamic_cast<CInventoryOwner*>(object().H_Parent()); }

class CInventoryItemObject : public CInventoryItem, public CPhysicItem
{
public:
	DLL_Pure* _construct() override { return CInventoryItem::_construct(); }
	void Load(LPCSTR s) override { CInventoryItem::Load(s); }
	void Hit(SHit* h) override { CInventoryItem::Hit(h); }
	void OnEvent(NET_Packet&, u16) override {}
	void save(NET_Packet&) override {}
	void load(IReader&) override {}
	void net_Import(NET_Packet&) override {}
	void net_Export(NET_Packet&) override {}
	BOOL net_Spawn(CSE_Abstract*) override { return TRUE; }
	bool Useful() const override { return CInventoryItem::Useful(); }
	void OnH_A_Chield() override {}
	void OnH_A_Independent() override { CInventoryItem::OnH_A_Independent(); }
	void OnH_B_Independent(bool b) override { CInventoryItem::OnH_B_Independent(b); }
	void activate_physic_shell() override { CInventoryItem::activate_physic_shell(); }
#ifndef XR_USE_RUST
	void net_Destroy() override {}
	void UpdateCL() override {}
	void OnH_B_Chield() override {}
	virtual void make_Interpolation() override {}
	bool NeedToDestroyObject() const override { return false; }
#endif
	CGameObject* cast_game_object() override { return this; }
};
