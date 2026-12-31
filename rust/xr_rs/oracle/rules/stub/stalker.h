// Test-rig stand-in for what the actions of stalkers include: a stalker with weapons, a group, an enemy,
// dangers, covers and zones, all made up by the rig. What he is told to do is written down.
#pragma once
#include "common.h"

#define PI_DIV_4 0.7853981633974483096156608458199f
#define PI_DIV_8 0.3926990816987241548078304229099f
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_quaternion.h"
#include "_plane.h"
#pragma pack(pop)
#include "_angles_excerpt.h"
#include "_rotation_excerpt.h"
#define xr_stdcall
#define COMBAT_BODY_STATE_OVERRIDE
struct SRotation { float yaw = 0.f, pitch = 0.f, roll = 0.f; };
#include "ai_monster_space.h"
#include "object_handler_space.h"
#include "stalker_decision_space.h"
#include "ai_stalker_space.h"
#include "sight_manager_space.h"
#include "movement_manager_space.h"
#include "detail_path_manager_space.h"
#include "inventory_space.h"
#include "random32.h"
#ifdef XR_USE_RUST
#include "xr_rs_stalker_moves.h"
#include "xr_rs_journey.h"
#include "stalker_movement_params.h"
#include "xr_rs_looks.h"
#endif
using namespace MonsterSpace;

enum { kWPN_FIRE = 30, GE_HIT = 5 };
#ifndef XR_USE_RUST
enum { eSelectionTypeMask, eSelectionTypeRandomBranching };
#endif
namespace CPU { inline u64 QPC() { return 77; } }
namespace ALife { typedef u16 _OBJECT_ID; enum EHitType { eHitTypeWound = 4 }; }
namespace RestrictionSpace { enum ERestrictorTypes { eRestrictorTypeNone, eRestrictorTypeOut, eRestrictorTypeIn }; }

// ---- what actions are made of ----
struct CSConditionState {};
#ifdef XR_USE_RUST
#include "xr_rs_plans.h"
struct CPropertyStorage // as in the engine
{
	LPCSTR name = "";
	xr_rs_storage* m_rust = xr_rs_storage_new();
	xr_rs_storage* rust() const { return m_rust; }
	void set_property(u32 id, bool value) { xr_rs_storage_set(m_rust, id, value); }
	bool property(u32 id) const { return !!xr_rs_storage_get(m_rust, id); }
#else
struct CPropertyStorage
{
	LPCSTR name = "";
	std::map<u32, bool> all;
	void set_property(u32 id, bool value) { all[id] = value; }
	const bool& property(u32 id) { return all[id]; }
#endif
	void tell()
	{
		for (u32 id = 0; id < 100; ++id)
			if (property(id))
				note("%s: %d", name, id);
	}
};
namespace GraphEngineSpace { typedef u32 _solver_condition_type; typedef bool _solver_value_type; }
struct CActionBasic // so that the planner's current action can be asked what it is
{
	virtual ~CActionBasic() {}
};
template <class T> struct CActionScriptBase : CActionBasic
{
	typedef u16 _edge_value_type;
	T* m_object;
	CPropertyStorage* m_storage = nullptr;
	u32 m_start_level_time = 0, m_inertia_time = 0;
	bool m_first_time = false;
	CActionScriptBase(T* object, LPCSTR) : m_object(object) {}
	virtual void setup(T* object, CPropertyStorage* storage) { m_object = object; m_storage = storage; }
	virtual void initialize() { m_start_level_time = Device.dwTimeGlobal; m_first_time = true; }
	virtual void execute() { m_first_time = false; }
	virtual void finalize() {}
	virtual _edge_value_type weight(const CSConditionState&, const CSConditionState&) const { return 1; }
	virtual bool weighs_itself() const { return false; }
	void set_inertia_time(u32 v) { m_inertia_time = v; }
	bool completed() const { return m_start_level_time + m_inertia_time <= Device.dwTimeGlobal; }
	bool first_time() const { return m_first_time; }
	void set_property(u32 id, bool v) { m_storage->set_property(id, v); }
};
typedef u32 _action_id_type;
struct CScriptGameObject;
namespace GraphEngineSpace { struct CWorldProperty { CWorldProperty(u32, bool) {} }; }
template <class T> struct CActionBase
{
	CPropertyStorage* m_storage = nullptr;
	void add_condition(const GraphEngineSpace::CWorldProperty&) {}
	void add_effect(const GraphEngineSpace::CWorldProperty&) {}
};
typedef CActionBase<CScriptGameObject> CScriptActionBase;
template <class T> struct CActionPlanner
{
	CPropertyStorage m_storage;
	bool m_loaded = false, runs = false;
	u32 does = 0, next = 0;
	bool initialized() const { return runs; }
	u32 current_action_id() const { return does; }
	void clear() { note("has nothing"); }
	void update() { note("chooses what to do"); does = next; runs = true; }
};
typedef CActionPlanner<CScriptGameObject> CScriptActionPlanner;
// A planner whose choices the rig makes
template <class T> struct CActionPlannerActionScript : CActionBasic, CScriptActionPlanner, CScriptActionBase
{
	typedef ::_action_id_type _action_id_type;
	typedef CActionPlannerActionScript inherited;
	typedef CScriptActionBase inherited_action;
	typedef CScriptActionPlanner inherited_planner;
	T* m_object;
	CActionPlannerActionScript(T* object, LPCSTR) : m_object(object) {}
	T& object() const { return *m_object; }
	virtual void setup(T*, CPropertyStorage*) { note("is set up"); }
	virtual void initialize() { note("the planner begins"); }
	virtual void update() { CScriptActionPlanner::update(); }
	virtual void execute() { update(); }
	virtual void finalize() { note("the planner ends"); runs = false; }
	virtual bool allow_action_switch(const _action_id_type&, const _action_id_type&) { return true; }
	virtual void save(struct NET_Packet&) {}
	virtual void load(struct IReader&) {}
};

// ---- things ----
struct IRenderVisual { virtual ~IRenderVisual() {} };
struct IKinematics : IRenderVisual { u16 LL_GetBoneRoot() const { return 3; } };
struct CObjectLocation
{
	u32 level = 0;
	u16 game = 0;
	u32 level_vertex_id() const { return level; }
	u16 game_vertex_id() const { return game; }
};
struct CScriptGameObject { u16 id; };
class CObject
{
public:
	u32 props = 0;
	CObject* parent = nullptr;
	u16& id = (u16&)props; // the lower half, as in the engine
	Fvector at = {}, looks = {0.f, 0.f, 1.f};
	mutable IKinematics bones;
	mutable CScriptGameObject script;
	virtual ~CObject() {}
	u16 ID() const { return id; }
	const Fvector& Position() const { return at; }
	const Fvector& Direction() const { return looks; }
	IRenderVisual* Visual() const { return &bones; }
	CScriptGameObject* lua_game_object() const { script.id = id; return &script; }
};
class CGameObject : public CObject
{
public:
	CObjectLocation location;
	int weapon_type = 6;
	const CObjectLocation& ai_location() const { return location; }
	int ef_weapon_type() const { return weapon_type; }
};
class CAI_Stalker;
struct CVisualMemoryManager
{
	std::set<const CObject*> now;
	bool visible_now(const CObject* o) const { return now.count(o) != 0; }
};
class CEntityAlive : public CGameObject
{
public:
	bool alive = true, human = true;
	CVisualMemoryManager sees;
	bool g_Alive() const { return alive; }
	const CEntityAlive* human_being() const { return human ? this : nullptr; }
	CVisualMemoryManager* visual_memory() const { return const_cast<CVisualMemoryManager*>(&sees); }
};
class CInventoryItem
{
public:
	virtual ~CInventoryItem() {}
	virtual CGameObject& object() = 0;
	const CGameObject& object() const { return const_cast<CInventoryItem*>(this)->object(); }
	virtual bool can_kill() const { return false; }
	void SetDropManual(BOOL v) { note("drops %x %d", object().ID(), v); }
};
class CThing : public CGameObject, public CInventoryItem { public: CGameObject& object() override { return *this; } };
class CMissile : public CThing { public: u32 destroy_time() const { return 0; } };
class CWeapon : public CThing
{
public:
	int ammo = 0;
	bool can_strap = false, strapped = false;
	int GetAmmoElapsed() const { return ammo; }
	bool can_be_strapped() const { return can_strap; }
	bool strapped_mode() const { return strapped; }
	bool can_kill() const override { return ammo > 3; }
};
class CWeaponMagazined : public CWeapon { public: void SetQueueSize(int v) { note("bursts of %d", v); } };
class CCustomZone : public CGameObject
{
public:
	int kind = 0;
	int restrictor_type() const { return kind; }
};
class CRadioactiveZone : public CCustomZone {};
class CInventory
{
public:
	std::map<u16, CInventoryItem*> slots;
	u16 active = 0;
	float weight = 1.f;
	CInventoryItem* ItemFromSlot(u16 s) const { auto i = slots.find(s); return i == slots.end() ? nullptr : i->second; }
	CInventoryItem* ActiveItem() const { return ItemFromSlot(active); }
	u16 GetActiveSlot() const { return active; }
	u16 FirstSlot() const { return 1; }
	u16 LastSlot() const { return LAST_SLOT; }
	float TotalWeight() const { return weight; }
	void Ruck(CInventoryItem* i) { note("puts away %x", i->object().ID()); for (auto& s : slots) if (s.second == i) s.second = nullptr; }
	bool Action(u16 command, u32 flags) { note("command %d %d", command, flags); return true; }
};

// ---- covers ----
class CCoverPoint
{
public:
	Fvector at = {};
	u32 vertex = 0;
	bool m_is_smart_cover = false;
	virtual ~CCoverPoint() {}
	const Fvector& position() const { return at; }
	u32 level_vertex_id() const { return vertex; }
};
namespace smart_cover
{
	class cover : public CCoverPoint
	{
	public:
		shared_str name;
		const shared_str& id() const { return name; }
	};
}
void note_at(LPCSTR what, const Fvector& p);
// Which cover is found depends on all that is asked for.
const CCoverPoint* find_cover(LPCSTR how, const Fvector& from, float radius, const Fvector& enemy, float a, float b, float c, int who);
struct RigEvaluator
{
	LPCSTR name;
	Fvector enemy;
	float a = 0.f, b = 0.f, c = 0.f;
	void setup(const Fvector& p, float x, float y, float z = 0.f) { enemy = p; a = x; b = y; c = z; }
	void setup(const Fvector& p, float x, float y, u32 z) { setup(p, x, y, float(z) + .5f); }
	void setup(const Fvector& p, const Fvector& own, float x) { setup(p, own.x, own.z, x); }
	void invalidate() { note("%s forgets", name); }
};
struct CStalkerMovementRestrictor
{
	int kind;
	CStalkerMovementRestrictor(CAI_Stalker*, bool enemy, bool tells = true) : kind(enemy + 2 * tells) {}
};
struct CCoverManager
{
	const CCoverPoint* best_cover(const Fvector& from, float radius, RigEvaluator& e, const CStalkerMovementRestrictor& who = {nullptr, false, false}) const
	{
		return find_cover(e.name, from, radius, e.enemy, e.a, e.b, e.c, who.kind);
	}
};

// ---- the world ----
namespace collide { enum { rqtStatic = 1 }; struct rq_result { float range; }; }
struct RigLevel
{
	float wall = -1.f; // how far it is away
	struct { RigLevel* level; bool RayPick(const Fvector&, const Fvector&, float, int, collide::rq_result& r, void*) const { r.range = level->wall; return level->wall >= 0.f; } } ObjectSpace{this};
	// the way to the group
	RigLevel& seniority_holder() { return *this; }
	RigLevel& team(int) { return *this; }
	RigLevel& squad(int) { return *this; }
	RigLevel& group(int) { return *this; }
	struct CAgentManager* get_agent_manager() const;
};
struct CAgentManager;
extern CAgentManager* the_group;
RigLevel& Level();
class CALifeSmartTerrainTask
{
public:
	Fvector at = {};
	u32 level = 0;
	u16 game = 0;
	Fvector position() const { return at; }
	u32 level_vertex_id() const { return level; }
	u16 game_vertex_id() const { return game; }
};
struct CSE_ALifeDynamicObject { virtual ~CSE_ALifeDynamicObject() {} };
struct CSE_ALifeHumanAbstract : CSE_ALifeDynamicObject
{
	xr_vector<ALife::_OBJECT_ID> m_dynamic_in_restrictions;
	u16 m_smart_terrain_id = 1;
	CALifeSmartTerrainTask job;
	CSE_ALifeHumanAbstract& brain() { return *this; }
	CSE_ALifeHumanAbstract& smart_terrain() { return *this; }
	CALifeSmartTerrainTask* task(CSE_ALifeHumanAbstract*) { return &job; }
};
namespace luabind
{
	template <class T> struct functor
	{
		void operator()(CScriptGameObject* who, const Fvector& p, CScriptGameObject* enemy) { note("tells scripts %x %x", who->id, enemy ? enemy->id : 0); note_at("cover", p); }
		T operator()(CScriptGameObject* who, u32 from, u32 to) { note("scripts of %x: from %d to %d", who->id, from, to); return T(from > to); }
	};
}
struct RigAI
{
	CCoverManager covers;
	CSE_ALifeDynamicObject* self = nullptr;
	bool has_scripts = true;
	const CCoverManager& cover_manager() const { return covers; }
	RigAI& script_engine() { return *this; }
	template <class T> bool functor(LPCSTR, luabind::functor<T>&) const { return has_scripts; }
	RigAI& level_graph() { return *this; }
	u32 vertex_id(const Fvector& p) const { return u32(int(p.x * 2.f) + 4000); }
	bool valid_vertex_id(u32 v) const { return v % 5 != 0; }
	bool is_accessible(u32 v) const { return v % 3 != 0; }
	Fvector vertex_position(u32 v) const { return Fvector().set(float(v), 1.f, 2.f); }
	RigAI& alife() { return *this; }
	RigAI& objects() { return *this; }
	CSE_ALifeDynamicObject* object(u16, bool = false) const { return self; }
};
RigAI& ai();

// ---- what a stalker consists of ----
#ifdef XR_USE_RUST
#include "_himself_looks.h"
#else
struct CSightAction
{
	int type;
	Fvector at = {};
	const CObject* who = nullptr;
	int flags = 0;
	CSightAction(SightManager::ESightType t, bool torso = false, bool path = false) : type(t), flags(torso | path << 1) {}
	CSightAction(SightManager::ESightType t, const Fvector& p, bool torso = false) : type(t), at(p), flags(torso) {}
	CSightAction(SightManager::ESightType t, const Fvector* p) : type(t), at(*p) {}
	CSightAction(const CGameObject* o, bool torso = false, bool fire = false, bool no_pitch = false)
		: type(SightManager::eSightTypeObject), who(o), flags(torso | fire << 1 | no_pitch << 2) {}
	void tell(LPCSTR what) const { note("%s %d %x %d", what, type, who ? who->ID() : 0, flags); note_at("at", at); }
};
struct CSightControlAction : CSightAction
{
	float weight;
	u32 time;
	CSightControlAction(float _weight, u32 _time, const CSightAction& a) : CSightAction(a), weight(_weight), time(_time) {}
	void set_vector3d(const Fvector& v) { at = v; }
};
struct CSightManager
{
	std::vector<std::pair<u32, CSightControlAction>> all; // he begins with the first
	void setup(const CSightAction& a)
	{
		// The same again changes nothing, and only covers and searching mind the path
		const CSightAction* const now = all.size() == 1 ? &all[0].second : nullptr;
		const bool minds_path = a.type == SightManager::eSightTypeCover || a.type == SightManager::eSightTypeSearch;
		if (now && now->type == a.type && a.type != SightManager::eSightTypeObject && (now->flags & 1) == (a.flags & 1) &&
			(!minds_path || now->flags == a.flags) && now->at.similar(a.at, EPS_L))
			return;
		clear();
		all.push_back({0, {1.f, u32(-1), a}});
	}
	void setup(SightManager::ESightType t, const Fvector* p = nullptr) { setup(p ? CSightAction(t, p) : CSightAction(t)); }
	void clear() { all.clear(); }
	void add_action(u32 id, CSightControlAction* a) { all.push_back({id, *a}); xr_delete(a); }
	void add_action(u32 id, float weight, u32 time, const CSightAction& a) { all.push_back({id, {weight, time, a}}); }
	void set_vector3d(u32 id, const Fvector& v) { action(id).set_vector3d(v); }
	void tell() const
	{
		if (all.empty())
			note("looks nowhere");
		else
			all[0].second.tell("looks");
		for (u32 id = 0; id < 2; ++id)
			for (auto& a : all)
				if (a.first == id)
				{
					note("looks for %d with %g", a.second.time, a.second.weight);
					a.second.tell("in turn");
					break;
				}
	}
	CSightControlAction& action(u32 id)
	{
		static CSightControlAction nobody(0.f, 0, SightManager::eSightTypeCurrentDirection);
		for (auto& a : all)
			if (a.first == id)
				return a.second;
		return nobody;
	}
};
#endif
struct CStalkerSoundPlayer
{
	u32 active = 0;
	void play(u32 type, u32 a = 0, u32 b = 0, u32 c = 0, u32 d = 0, u32 id = u32(-1)) { note("says %d %d %d %d %d %x", type, a, b, c, d, id); }
	void remove_active_sounds(u32 mask) { note("stops sounds %x", mask); }
	void set_sound_mask(u32 mask) { note("may say %x", mask); }
	u32 active_sound_count(bool) const { return active; }
};
struct RigParams
{
	const smart_cover::cover* in = nullptr;
	const smart_cover::cover* cover() const { return in; }
	void cover_id(const shared_str& s) { note("into smart cover %s", *s); }
};
class stalker_movement_manager_smart_cover
{
public:
#ifdef XR_USE_RUST
	// What he does and what is wanted of him belongs to Rust
	xr_rs_stalker_moves* m_moves = xr_rs_stalker_moves_new();
	stalker_movement_params &m_current = *xr_rs_stalker_moves_now(m_moves), &m_target = *xr_rs_stalker_moves_wanted(m_moves);
	const xr_rs_stalker_moves* rust() const { return m_moves; }
	void set_desired_position(const Fvector* p) { xr_rs_stalker_orders_set_place(&m_target, p); }
	void set_desired_direction(const Fvector* p) { xr_rs_stalker_orders_set_direction(&m_target, p); }
	const Fvector* desired_position() const { return m_target.desired_position(); }
	const Fvector* desired_direction() const { return m_target.desired_direction(); }
	XrRsCoverVisit& visit = *xr_rs_stalker_moves_visit(m_moves);
	void be_in(const smart_cover::cover* cover) // nobody looks what is in it
	{
		static void* const some = calloc(1, 4096);
		xr_rs_stalker_orders_set_cover(&m_current, cover, cover ? (const xr_rs_smart_cover*)some : nullptr);
	}
#else
	RigParams now;
	const RigParams& current_params() const { return now; }
	void be_in(const smart_cover::cover* cover) { now.in = cover; }
	struct { bool checks_for_kill = false, fights_here = false; } visit;
	bool check_can_kill_enemy() const { return visit.checks_for_kill; }
	void check_can_kill_enemy(bool v) { visit.checks_for_kill = v; }
	void combat_behaviour(bool v) { visit.fights_here = v; }
	struct
	{
		int m_path_type, m_detail_path_type;
		EBodyState m_body_state;
		EMovementType m_movement_type;
		EMentalState m_mental_state;
	} m_current = {}, m_target = {};
	Fvector place;
	bool has_place = false, has_direction = false;
	void set_desired_position(const Fvector* p) { has_place = p != nullptr; if (p) place = *p; }
	void set_desired_direction(const Fvector* p) { has_direction = p != nullptr; }
	const Fvector* desired_position() const { return has_place ? &place : nullptr; }
	const Fvector* desired_direction() const { return has_direction ? &place : nullptr; }
#endif
	void tell() const
	{
		note("is to be %d %d %d, path %d %d, direction %d", m_target.m_body_state, m_target.m_movement_type, m_target.m_mental_state,
			m_target.m_path_type, m_target.m_detail_path_type, desired_direction() != nullptr);
		if (desired_position()) note_at("goes to", *desired_position()); else note("goes nowhere");
		note("looks whom he can kill %d, fights there %d", visit.checks_for_kill, visit.fights_here);
		note("may move %d, forced %d, selects %d", may_move(), is_forced(), selection());
	}
	SBoneRotation m_head, m_body;
	u32 dest = 0;
	bool near_arrived = false;
#ifdef XR_USE_RUST
	// Rust looks there itself
	SJourney* m_journey = xr_rs_journey_new();
	const SJourney* journey() const { return m_journey; }
	struct Arrived
	{
		SJourney* of;
		void operator=(bool v) { (u32&)of->state = v ? eJourneyIsOver : eJourneyIsOnThePath; of->is_actual = true; }
	} arrived{m_journey};
	bool may_move() const { return m_journey->is_enabled; }
	u32 selection() const { return m_journey->choice; }
	bool is_forced() const { return !!xr_rs_stalker_moves_is_forced(m_moves); }
	void be_free() { (bool&)m_journey->is_enabled = true; }
#else
	bool arrived = false, enabled = true, forced = false;
	u32 selected = 1;
	bool may_move() const { return enabled; }
	u32 selection() const { return selected; }
	bool is_forced() const { return forced; }
	void be_free() { enabled = true; }
	void force_update(bool v) { forced = v; }
	void enable_movement(bool v) { enabled = v; }
	void set_selection_type(int t) { selected = t; }
	bool path_completed() const { return arrived; }
#endif
	float to_target = 0.f, to_destination = 0.f;
	RigParams wanted;
	u32 closed = 0; // which vertices are
	void go(u32 v) { if (v != dest) arrived = v % 3 == 0; dest = v; }
	void set_path_type(MovementManager::EPathType t) { m_target.m_path_type = t; }
	void set_detail_path_type(DetailPathManager::EDetailPathType t) { m_target.m_detail_path_type = t; }
	void set_nearest_accessible_position() { note("stays near"); dest = u32(-1); arrived = near_arrived; }
	void set_nearest_accessible_position(Fvector p, u32 v) { note("near %d", v); note_at("near", p); go(v + 1); }
	void set_level_dest_vertex(u32 v) { note("to %d", v); go(v); }
	void set_game_dest_vertex(u16 v) { note("to level %d", v); }
	void set_body_state(EBodyState s) { m_target.m_body_state = s; }
	EBodyState body_state() const { return m_current.m_body_state; }
	EBodyState body_state_combat_override(StalkerDecisionSpace::EWorldOperators o, EBodyState s) { note("override %d %d", o, s); return (o + dest) % 7 ? s : eBodyStateCrouch; }
	void set_movement_type(EMovementType t) { m_target.m_movement_type = t; }
	void set_mental_state(EMentalState t) { m_target.m_mental_state = t; }
	bool accessible(u32 v) const { return v % 4 != closed; }
	const stalker_movement_manager_smart_cover& detail() const { return *this; }
	float distance_to_target() const { return to_target; }
	bool distance_to_destination_greater(float d) const { return to_destination > d; }
	void clear_path() { note("has no path"); }
	void property_storage(CPropertyStorage*) {} // in Rust the animations of a smart cover know the plans
	const SBoneRotation& head_orientation() const { return m_head; }
	const SBoneRotation& body_orientation() const { return m_body; }
	RigParams& target_params() { return wanted; }
	stalker_movement_manager_smart_cover& game_selector() { return *this; }
	struct Restrictions
	{
		u32 closed = 0;
		bool accessible(u32 v) const { return v % 3 != closed; }
		void add_restrictions(const xr_vector<u16>& out, const xr_vector<u16>& in) { note("keeps out of %d", int(out.size())); for (u16 i : in) note("  %x", i); }
	} limits;
	Restrictions& restrictions() { return limits; }
};
// What he knows of somebody, as the world of the rig is made
struct RigKnown
{
	struct Moment { u32 time, previous; Fvector place; u32 vertex; Fvector own; u32 own_vertex; };
	const CEntityAlive* who;
	bool seen, visible, hit;
	Moment as_seen, as_hit;
};
// What the squad is, in the same way
struct RigMember
{
	CAI_Stalker* who;
	const CCoverPoint* cover;
	bool goes_round, fights;
};
struct RigSquad
{
	xr_vector<RigMember> members;
	const CEntityAlive* wounded; // whom `finisher` finishes, a member or null
	const CAI_Stalker* finisher;
	bool is_done, may_cry, group;
	u32 enemy_count;
};
#ifdef XR_USE_RUST
#include "_himself.h"
#else
#include "_himself_before.h"
#endif
IC CAgentManager* RigLevel::get_agent_manager() const { return the_group; }
struct NET_Packet {};
struct SHit
{
	u16 whom, whoID, weaponID, boneID;
	Fvector dir, p_in_bone_space;
	float power, impulse;
	int hit_type;
	void GenHeader(u16 type, u16 id) { note("event %d", type); whom = id; }
	void Write_Packet(NET_Packet&)
	{
		note("hits %x by %x with %x at %d: %g %g %d", whom, whoID, weaponID, boneID, power, impulse, hit_type);
		note_at("direction", dir);
		note_at("bone", p_in_bone_space);
	}
};
class CObjectHandler : public CEntityAlive
{
public:
	CInventory all;
	void set_goal(EObjectAction a, CGameObject* o = nullptr, u32 b = -1, u32 c = -1, u32 d = 300, u32 e = 300) { note("goal %d %x %d %d %d %d", a, o ? o->ID() : 0, b, c, d, e); }
	void set_goal(EObjectAction a, CInventoryItem* i, u32 b = -1, u32 c = -1, u32 d = 300, u32 e = 300) { set_goal(a, i ? &i->object() : nullptr, b, c, d, e); }
	bool weapon_strapped(CWeapon* w) const { return w->strapped; }
	CInventory& inventory() const { return const_cast<CInventory&>(all); }
};
struct CStalkerPlanner
{
	CActionBasic* fight = nullptr;
	CPropertyStorage m_storage;
	void affect_cover(bool v) { note("affects cover %d", v); }
	CActionBasic& current_action() { return *fight; }
};
#ifdef XR_USE_RUST
#include "_fighter.h"
#endif
class CAI_Stalker : public CObjectHandler
#ifdef XR_USE_RUST
	, public RigFighter
#endif
{
public:
	typedef xr_vector<CObject*> ignored_touched_objects_type;
	struct on_best_cover_changed_delegate
	{
		std::function<void(const CCoverPoint*, const CCoverPoint*)> call;
		template <class T, class F> void bind(T* to, F what) { call = [=](const CCoverPoint* a, const CCoverPoint* b) { (to->*what)(a, b); }; }
	} cover_changed;
	void subscribe_on_best_cover_changed(const on_best_cover_changed_delegate& d) { note("wants to know of covers"); cover_changed = d; }
	void unsubscribe_on_best_cover_changed(const on_best_cover_changed_delegate&) { cover_changed.call = nullptr; }
	bool m_clutched_hammer_enabled = false;
	void react_on_grenades() { note("minds grenades"); }
	void react_on_member_death() { note("minds the dead"); }
	stalker_movement_manager_smart_cover legs;
	CMemoryManager head{this};
	CSightManager eyes;
	CStalkerSoundPlayer mouth;
	CStalkerPlanner plan;
	CAgentManager* group = nullptr;
	CInventoryItem* best = nullptr;
	RigEvaluator evaluators[5] = {{"best"}, {"close"}, {"far"}, {"angle"}, {"ambush"}};
	RigEvaluator *m_ce_best = &evaluators[0], *m_ce_close = &evaluators[1], *m_ce_far = &evaluators[2], *m_ce_angle = &evaluators[3], *m_ce_ambush = &evaluators[4];
	Fmatrix eye_matrix;
	xr_vector<CObject*> feel_touch;
	ignored_touched_objects_type ignored;
	u32 death_time = 0;
	bool detour_ready = false, hits_enemy = false, hits_friend = false, shot_makes_sense = false, clutches = false, drops = false;
	float range = 0.f;
	int g_Team() const { return 0; }
	int g_Squad() const { return 0; }
	int g_Group() const { return 0; }
#ifdef XR_USE_RUST
	const xr_rs_stalker_fighter* fighter() const { return m_fighter; }
	void scale_bursts(float size, float pause) // less than 0: 1
	{
		set(XrRsStalkerSetting::BurstSizeScale, *(const u32*)&size);
		set(XrRsStalkerSetting::BurstPauseScale, *(const u32*)&pause);
	}
	void trust_cover() { m_fight.is_cover_good = true; }
	bool trusts_cover() const { return m_fight.is_cover_good; }
	void best_cover_invalidate() { xr_rs_stalker_fighter_doubt_cover(m_fighter); }
	CInventoryItem*& to_kill() { return m_fight.weapon; }
	const CInventoryItem*& found_to_kill() { return m_fight.seen_weapon; }
	const CInventoryItem*& found_ammo() { return m_fight.seen_ammo; }
	u32& burst(u32 kind, u32 range, u32 limit) { return m_fight.bursts[kind * 3 + range][limit]; }
	float& burst_distance(u32 kind, u32 range) { return m_fight.burst_distances[kind][range]; }
	void ignore(CObject* o) { xr_rs_stalker_fighter_leave(m_fighter, o); }
#else
	float size_k = 1.f, interval_k = 1.f;
	void scale_bursts(float size, float pause) { size_k = size < 0.f ? 1.f : size; interval_k = pause < 0.f ? 1.f : pause; }
	float fire_queue_size_k() const { return size_k; }
	float fire_queue_interval_k() const { return interval_k; }
	bool is_cover_good = false;
	void trust_cover() { is_cover_good = true; }
	bool trusts_cover() const { return is_cover_good; }
	void best_cover_invalidate() { is_cover_good = false; }
	CInventoryItem *m_best_item_to_kill = nullptr, *m_best_found_item_to_kill = nullptr, *m_best_found_ammo = nullptr;
	u32 m_anomaly_detect_start_time = 0, m_anomaly_detect_suppress_until = 0;
	u32 bursts[5][3][4];
	float burst_distances[5][2];
	CInventoryItem*& to_kill() { return m_best_item_to_kill; }
	CInventoryItem*& found_to_kill() { return m_best_found_item_to_kill; }
	CInventoryItem*& found_ammo() { return m_best_found_ammo; }
	u32& burst(u32 kind, u32 range, u32 limit) { return bursts[kind][range][limit]; }
	float& burst_distance(u32 kind, u32 range) { return burst_distances[kind][range]; }
	u32 anomaly_since() const { return m_anomaly_detect_start_time; }
	u32 anomalies_ignored_until() const { return m_anomaly_detect_suppress_until; }
	void ignore(CObject* o) { ignored.push_back(o); }
	bool take_ignored(const CObject* o)
	{
		const auto i = std::find(ignored.begin(), ignored.end(), o);
		if (i == ignored.end())
			return false;
		ignored.erase(i);
		return true;
	}
#endif

	stalker_movement_manager_smart_cover& movement() const { return const_cast<CAI_Stalker*>(this)->legs; }
	CMemoryManager& memory() const { return const_cast<CAI_Stalker*>(this)->head; }
	CSightManager& sight() { return eyes; }
	CStalkerSoundPlayer& sound() { return mouth; }
	CStalkerPlanner& brain() { return plan; }
	CAgentManager& agent_manager() const { return *group; }
	CAI_Stalker& animation() { return *this; }
	void clear_script_animations() { note("no script animations"); }
	CInventoryItem* best_weapon() const { return best; }
	const CCoverPoint* best_cover(const Fvector& p) { return find_cover("group", Position(), 0.f, p, 0.f, 0.f, 0.f, 9); }
	void best_cover_can_try_advance() {} // nobody ever asked for what it notes
	bool ready_to_detour() const { return detour_ready; }
#ifndef XR_USE_RUST
	Fvector known_enemy_position(const CEntityAlive* e) const // as in the engine
	{
		if (!e)
			return Fvector().set(1.f, 2.f, 3.f);
		const auto info = head.memory(e);
		if (const_cast<CMemoryManager&>(head).visual().visible_now(e) || !info.m_object)
			return e->Position();
		Fvector result = info.m_object_params.m_position;
		result.y -= e->Position().y + rig_height(e->id) - e->Position().y;
		return result;
	}
#endif
	bool fire_make_sense() const { return shot_makes_sense; }
	bool wounded() const { return false; } // these are asked for on occasions that belong to the piece voices
	bool is_relation_enemy(const CEntityAlive*) const { return false; }
	bool is_special_killer(const CObject*) const { return false; }
	bool can_kill_enemy() const { return hits_enemy; }
	bool can_kill_member() const { return hits_friend; }
	float ffGetRange() const { return range; }
	void on_throw_completed() { note("throw is over"); }
	void throw_target(const Fvector& p, CGameObject* o) { note("throws at %x", o ? o->ID() : 0); note_at("throw", p); }
	void throw_target(const Fvector& p, u32 v, CGameObject* o) { note("vertex %d", v); throw_target(p, o); }
	void u_EventSend(NET_Packet&) { note("sent"); }
	ignored_touched_objects_type& ignored_touched_objects() { return ignored; }
	void generate_take_event(const CObject* o) const { note("takes %x", o->ID()); }
	bool getDestroy() const { return props >> 31; }
	bool hammer_is_clutched() const { return clutches; }
	const CAI_Stalker* character_physics_support() const { return this; }
	bool can_drop_active_weapon() const { return drops; }
	u32 GetLevelDeathTime() const { return death_time; }
#ifndef XR_USE_RUST
#define RANGE(weapon, k, range, r) \
	u32 weapon##_min_queue_size_##range() const { return bursts[k][r][0]; } \
	u32 weapon##_max_queue_size_##range() const { return bursts[k][r][1]; } \
	u32 weapon##_min_queue_interval_##range() const { return bursts[k][r][2]; } \
	u32 weapon##_max_queue_interval_##range() const { return bursts[k][r][3]; }
#define WEAPON(weapon, k) RANGE(weapon, k, close, 0) RANGE(weapon, k, medium, 1) RANGE(weapon, k, far, 2) \
	float weapon##_queue_fire_dist_med() const { return burst_distances[k][0]; } \
	float weapon##_queue_fire_dist_far() const { return burst_distances[k][1]; }
	WEAPON(pstl, 0) WEAPON(shtg, 1) WEAPON(snp, 2) WEAPON(mchg, 3) WEAPON(auto, 4)
#undef WEAPON
#undef RANGE
#endif
};
