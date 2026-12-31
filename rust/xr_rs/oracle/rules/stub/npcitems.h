// Test-rig stand-in for what the choices of NPCs include: things with only the numbers that count.
// The engine's estimates of a thing are made up. What is done is written down.
#pragma once
#include "common.h"

#define START_PROFILE(...) {
#define STOP_PROFILE }
#define PROF_CAT(x) 0
typedef u64 CLASS_ID;
enum : u64 { CLSID_DEVICE_PDA = 7 };
enum { eItemPlaceUndefined, eItemPlaceSlot, eItemPlaceBelt, eItemPlaceRuck };
enum { GE_TRADE_SELL, GE_TRADE_BUY, GE_DESTROY };
enum { STYPE_VISIBLEFORAI = 4 };
struct SInvItemPlace { u16 type; };
namespace ALife
{
	typedef u16 _OBJECT_ID;
	enum EWeaponPriorityType { eWeaponPriorityTypeKnife, eWeaponPriorityTypeSecondary, eWeaponPriorityTypePrimary, eWeaponPriorityTypeGrenade };
}
namespace collide { struct rq_results; struct rq_result; }

struct NET_Packet
{
	std::string all;
	void w_u16(u16 v) { all += " " + std::to_string(v); }
};
struct CScriptGameObject { class CGameObject* of; CGameObject& object() { return *of; } };
class CInventoryItem;
struct RigPlace { u32 vertex; u32 level_vertex_id() const { return vertex; } };
struct RigSpatial { struct { u32 type; } spatial; };
typedef const RigSpatial* ISpatialShared;
class CObject
{
public:
	u16 id = 0;
	CObject* parent = nullptr;
	bool is_destroyed = false, is_enabled = true;
	virtual ~CObject() {}
	u16 ID() const { return id; }
	CObject* H_Parent() const { return parent; }
	bool getDestroy() const { return is_destroyed; }
	bool getEnabled() const { return is_enabled; }
};
class CGameObject : public CObject
{
public:
	shared_str section;
	CLASS_ID CLS_ID = 0;
	Fvector position{};
	RigPlace place{};
	bool uses_places = true;
	RigSpatial spatial_part{};
	ISpatialShared SpatialComponent = &spatial_part;
	CScriptGameObject script{this};
	const shared_str& cNameSect() const { return section; }
	const shared_str& cName() const { return section; }
	const Fvector& Position() const { return position; }
	const RigPlace& ai_location() const { return place; }
	bool UsedAI_Locations() { return uses_places; }
	CScriptGameObject* lua_game_object() { return &script; }
	virtual CInventoryItem* cast_inventory_item() { return nullptr; }
	static void u_EventGen(NET_Packet& P, u32 type, u32 id) { P.all = "event " + std::to_string(type) + " for " + std::to_string(id) + ":"; }
	static void u_EventSend(NET_Packet& P) { note("%s", P.all.c_str()); }
};
class CInventory { public: xr_vector<CInventoryItem*> m_all; };
typedef xr_vector<CInventoryItem*> TIItemContainer;
typedef TIItemContainer XrRsBagList;
class CInventoryItem
{
public:
	SInvItemPlace m_ItemCurrPlace{eItemPlaceRuck};
	bool for_npc = true, is_wanted = true;
	u32 cost = 0, kind = 0;
	float condition = 1, worth[5] = {};
	virtual ~CInventoryItem() {}
	virtual CGameObject& object() = 0;
	const CGameObject& object() const { return const_cast<CInventoryItem*>(this)->object(); }
	BOOL useful_for_NPC() const { return for_npc; }
	u32 Cost() const { return cost; }
	float GetCondition() const { return condition; }
	void SetDropManual(BOOL) { note("%d is dropped", object().ID()); }
	virtual bool can_kill() const { return false; }
	virtual CInventoryItem* can_kill(CInventory*) const { return nullptr; }
	virtual const CInventoryItem* can_kill(const xr_vector<const CGameObject*>&) const { return nullptr; }
	virtual CInventoryItem* can_make_killing(const CInventory*) const { return nullptr; }
};
class CThing : public CGameObject, public CInventoryItem
{
public:
	using CInventoryItem::object;
	CGameObject& object() override { return *this; }
	CInventoryItem* cast_inventory_item() override { return this; }
};
class CPda : public CThing { public: u16 owner = 0; u16 GetOriginalOwnerID() const { return owner; } };
class CCustomDetector : public CThing { public: bool IsDetector() const { return true; } };
typedef CCustomDetector CCustomDevice; // the only ones here
class CWeapon : public CThing
{
public:
	xr_vector<shared_str> m_ammoTypes;
	int loaded = 0;
	u32 ef_weapon_type() const { return kind; }
	bool takes(const CGameObject& o) const { return std::find(m_ammoTypes.begin(), m_ammoTypes.end(), o.cNameSect()) != m_ammoTypes.end(); }
	bool can_kill() const override { return loaded || m_ammoTypes.empty(); }
	CInventoryItem* can_kill(CInventory* inventory) const override
	{
		if (can_kill())
			return const_cast<CWeapon*>(this);
		for (CInventoryItem* i : inventory->m_all)
			if (takes(i->object()))
				return i;
		return nullptr;
	}
	const CInventoryItem* can_kill(const xr_vector<const CGameObject*>& seen) const override
	{
		for (const CGameObject* i : seen)
			if (takes(*i))
				return dynamic_cast<const CInventoryItem*>(i);
		return nullptr;
	}
};
class CWeaponAmmo : public CThing
{
public:
	CInventoryItem* can_make_killing(const CInventory* inventory) const override
	{
		for (CInventoryItem* i : inventory->m_all)
			if (CWeapon* w = dynamic_cast<CWeapon*>(i))
				if (w->takes(*this))
					return w;
		return nullptr;
	}
};
inline u32 get_rank_of(const shared_str& s) { return u32(strlen(*s) + (*s)[strlen(*s) - 1]) % 3; }

struct CTradeParameters
{
	struct action_sell { action_sell(int) {} };
	struct action_show { action_show(int) {} };
	std::set<std::string> refused;
	template <class A> bool enabled(A, const shared_str& s) const { return !refused.count(*s); }
};
class CEntityAlive : public CGameObject {};
struct RigEnemy { const CEntityAlive* enemy = nullptr; const CEntityAlive* selected() const { return enemy; } };
template <class T> struct CNpcList : xr_vector<T> {};
class CItemManager;
struct RigMemory
{
	RigEnemy the_enemy;
	CItemManager* items;
	RigEnemy& enemy() { return the_enemy; }
	CItemManager& item() { return *items; }
};
struct RigRestrictions
{
	std::set<u32> forbidden;
	bool accessible(u32 vertex) const { return !forbidden.count(vertex); }
	bool accessible(const Fvector& p) const { return p.x < 80; }
};
struct RigMovement { RigRestrictions all; RigRestrictions& restrictions() { return all; } };
class CCustomMonster : public CEntityAlive
{
public:
	mutable RigMemory the_memory;
	mutable RigMovement the_movement;
	RigMemory& memory() const { return the_memory; }
	RigMovement& movement() const { return the_movement; }
	bool useful(const CItemManager* manager, const CGameObject* object) const;
	float evaluate(const CItemManager* manager, const CGameObject* object) const;
};
class CAI_Stalker;
#ifdef XR_USE_RUST
// Whose memory it is. The rest of it has its rig in ../npc_memory
class CNpcMind
{
	CCustomMonster* who;
	struct Shown { CNpcList<const CGameObject*> items; const CGameObject* item; } shown{};
public:
	CNpcList<const CGameObject*>& items() { return shown.items; }
	CNpcMind(CCustomMonster* npc) : who(npc) {}
	CCustomMonster* object() const { return who; }
	CAI_Stalker* stalker() const;
	const Shown* operator->() const { return &shown; }
	template <class F> void with_game(F) const {}
};
inline int xr_rs_npc_check_item;
#endif
class CInventoryOwner
{
public:
	CInventory all;
	u32 money = 0;
	CInventory& inventory() const { return const_cast<CInventoryOwner*>(this)->all; }
	u32 get_money() const { return money; }
	void set_money(u32 v, bool) { money = v; }
};
enum class XrRsNpcItemsAsk : u32;
#ifdef XR_USE_RUST
struct Fmatrix;
#include "_fighter.h"
#endif
class CAI_Stalker : public CCustomMonster, public CInventoryOwner
#ifdef XR_USE_RUST
	, public RigFighter
#endif
{
public:
	bool is_alive = true;
#ifndef XR_USE_RUST
	struct CTradeItem
	{
		CInventoryItem* m_item;
		u16 m_owner_id, m_new_owner_id;
		CTradeItem(CInventoryItem* i, u16 o, u16 n) : m_item(i), m_owner_id(o), m_new_owner_id(n) {}
		bool operator<(const CTradeItem& trade_item) const;
		bool operator==(u16 id) const;
	};
	CInventoryOwner* m_current_trader = nullptr;
	xr_vector<CTradeItem> m_temp_items;
	u32 m_total_money = 0;
	bool m_sell_info_actuality = false, m_can_select_items = true, m_item_actuality = false;
	CInventoryItem *m_best_item_to_kill = nullptr, *m_best_ammo = nullptr;
	const CInventoryItem *m_best_found_item_to_kill = nullptr, *m_best_found_ammo = nullptr;
	float m_best_item_value = 0;
#endif
	CTradeParameters parameters;
	bool g_Alive() const { return is_alive; }
	CTradeParameters& trade_parameters() const { return const_cast<CAI_Stalker*>(this)->parameters; }

	bool can_take(CInventoryItem const* item);
#if !__has_include("xr_rs_npc_items.h") // the older engine
	u32 fill_items(CInventory& inventory, CGameObject* old_owner, ALife::_OBJECT_ID new_owner_id);
	void attach_available_ammo(CWeapon* weapon);
	void choose_food();
	void choose_weapon(ALife::EWeaponPriorityType weapon_priority_type);
	void choose_medikit();
	void choose_detector();
	void choose_equipment();
	void select_items();
#endif
	bool tradable_item(CInventoryItem* inventory_item, const u16& current_owner_id);
#ifndef XR_USE_RUST
	void buy_item_virtual(CTradeItem& item);
	void transfer_item(CInventoryItem* item, CGameObject* old_owner, CGameObject* new_owner);
	void update_sell_info();
#endif
	bool can_sell(CInventoryItem* item);
#if !__has_include("xr_rs_npc_items.h")
	bool non_conflicted(const CInventoryItem* item, const CWeapon* new_weapon) const;
	bool enough_ammo(const CWeapon* new_weapon) const;
	bool conflicted(const CInventoryItem* item, const CWeapon* new_weapon, bool new_wepon_enough_ammo, int new_weapon_rank) const;
	void update_conflicted(CInventoryItem* item, const CWeapon* new_weapon);
	void remove_personal_only_ammo(const CInventoryItem* item);
#endif
	u32 weapon_answer(XrRsNpcItemsAsk what, u32 a, u32 b, const CInventoryItem* new_item, shared_str& ammo);
	void on_after_take(const CGameObject* object);
	bool AllowItemToTrade(CInventoryItem const* item, const SInvItemPlace& place) const;
	void update_best_item_info_impl();
};

// The engine's estimates
struct RigNonAlife
{
	const CGameObject *the_member = nullptr, *the_enemy = nullptr, *the_item = nullptr;
	const CGameObject*& member() { return the_member; }
	const CGameObject*& enemy() { return the_enemy; }
	const CGameObject*& member_item() { return the_item; }
};
enum class XrRsRating { ItemValue, SmallWeaponValue, MainWeaponValue, DetectorType, WeaponEffectiveness };
struct CEF_Storage;
struct RigEstimate
{
	CEF_Storage* storage;
	int which;
	float ffGetValue();
	u32 dwfGetWeaponType();
};
struct CEF_Storage
{
	RigNonAlife now;
	RigEstimate all[6] = {{this, 0}, {this, 1}, {this, 2}, {this, 3}, {this, 4}, {this, 5}};
	RigEstimate *m_pfItemValue = all, *m_pfSmallWeaponValue = all + 1, *m_pfMainWeaponValue = all + 2, *m_pfDetectorType = all + 3,
	            *m_pfWeaponEffectiveness = all + 4, *m_pfPersonalWeaponType = all + 5;
	RigNonAlife& non_alife() { return now; }
	float rate(XrRsRating which) { return all[int(which)].ffGetValue(); }
	u32 item_weapon() { return all[5].dwfGetWeaponType(); }
	void alife_evaluation(bool) {}
};

struct RigScriptError {};
CScriptGameObject* script_choice(LPCSTR name, CScriptGameObject* who, CScriptGameObject* now);
namespace luabind
{
	template <class T> struct functor
	{
		LPCSTR name;
		T operator()(CScriptGameObject* who, CScriptGameObject* now) { return script_choice(name, who, now); }
	};
}
struct RigScripts
{
	bool is_there = true;
	template <class T> bool functor(LPCSTR name, T& f) { f.name = name; return is_there; }
};
struct RigLevelGraph
{
	bool valid_vertex_id(u32 v) const { return v < 95; }
	bool inside(u32 v, const Fvector& p) const { return (v + int(p.z)) % 10 != 0; }
};
struct CAI_Space
{
	RigScripts scripts;
	CEF_Storage storage;
	RigLevelGraph graph;
	bool has_level = true;
	RigScripts& script_engine() { return scripts; }
	CEF_Storage& ef_storage() { return storage; }
	RigLevelGraph& level_graph() { return graph; }
	RigLevelGraph* get_level_graph() { return has_level ? &graph : nullptr; }
};
CAI_Space& ai();
