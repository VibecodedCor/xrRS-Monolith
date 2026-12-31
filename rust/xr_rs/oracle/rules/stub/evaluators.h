// Test-rig stand-in for what the questions of the planners include: a stalker among friends and
// enemies, his planners with everything they are made of, and answers made up by the rig. What is
// done is written down.
#pragma once
#include "common.h"

class CScriptGameObject;
class CAI_Stalker;
class CCoverPoint;
class CEntityAlive;
class CInventoryItem;
class CNpcMind;
struct Fmatrix;
struct SRotation {};
struct xr_rs_stalker_squad;
class CObject
{
public:
	u32 props = 0;
	CObject* parent = nullptr;
	u16& id = (u16&)props; // the lower half, as in the engine
	virtual ~CObject() {}
	u16 ID() const { return id; }
};
class CGameObject : public CObject {};
void note(LPCSTR what, const Fvector& v);
#define _sqr(x) ((x) * (x))
#define GRENADE_SLOT 4
#define STYPE_VISIBLEFORAI 8
#define WRITE_QUERY_TO_LOG(S)
namespace ALife { typedef u16 _OBJECT_ID; }
namespace MonsterSpace {}
namespace StalkerSpace {}
#include "stalker_decision_space.h"

// ---- what planners are made of ----
namespace GraphEngineSpace
{
	struct CWorldProperty
	{
		u32 condition;
		bool value;
		CWorldProperty(u32 c, bool v) : condition(c), value(v) {}
	};
}
#ifdef XR_USE_RUST
#include "xr_rs_plans.h"
struct CPropertyStorage // as in the engine
{
	xr_rs_storage* m_rust = xr_rs_storage_new();
	xr_rs_storage* rust() const { return m_rust; }
	void set_property(u32 id, bool value) { xr_rs_storage_set(m_rust, id, value); }
	bool property(u32 id) const { return !!xr_rs_storage_get(m_rust, id); }
};
#else
struct CPropertyStorage
{
	std::map<u32, bool> all;
	void set_property(u32 id, bool value) { all[id] = value; }
	const bool& property(u32 id) { return all[id]; }
};
#endif
template <class T> struct CActionBase
{
	T* m_object = nullptr;
	CPropertyStorage* m_storage = nullptr;
	std::vector<GraphEngineSpace::CWorldProperty> conditions, effects;
	LPCSTR name = "", deed = "";
	u32 inertia = 0;
	virtual ~CActionBase() {}
	void add_condition(const GraphEngineSpace::CWorldProperty& p) { conditions.push_back(p); }
	void add_effect(const GraphEngineSpace::CWorldProperty& p) { effects.push_back(p); }
	void set_inertia_time(u32 v) { inertia = v; }
	void setup(T*, CPropertyStorage*) {}
};
struct CStalkerActionBase : CActionBase<CScriptGameObject>
{
	CStalkerActionBase(CAI_Stalker*, LPCSTR n) { name = n, deed = "LieStill"; }
	CStalkerActionBase(LPCSTR d, CAI_Stalker*, LPCSTR n) { name = n, deed = d; }
	CStalkerActionBase(LPCSTR d, bool to_kill, CAI_Stalker*, LPCSTR n) { name = n, deed = to_kill ? d : "GetReadyToDetour"; }
	CStalkerActionBase(LPCSTR d, CAI_Stalker*, CPropertyStorage*, LPCSTR n) { name = n, deed = d; }
};
typedef CActionBase<CScriptGameObject> CScriptActionBase;
typedef CActionBase<CScriptGameObject> CActionPlannerAction, action_base;
template <class T> struct CPropertyEvaluator
{
	typedef u32 _condition_type;
	typedef bool _value_type;
	T* m_object;
	CPropertyStorage* m_storage = nullptr;
	LPCSTR name;
	CPropertyEvaluator(T* object = nullptr, LPCSTR n = "") : m_object(object), name(n) {}
	virtual ~CPropertyEvaluator() {}
	virtual void setup(T* object, CPropertyStorage* storage) { m_object = object; m_storage = storage; }
	virtual bool evaluate() { return false; }
	bool property(u32 id) const { return m_storage->property(id); }
};
template <class T> struct CPropertyEvaluatorConst : CPropertyEvaluator<T>
{
	bool value;
	CPropertyEvaluatorConst(bool v, LPCSTR n) : CPropertyEvaluator<T>(nullptr, n), value(v) {}
	bool evaluate() override { return value; }
};
template <class T> struct CPropertyEvaluatorMember : CPropertyEvaluator<T>
{
	u32 id;
	bool value, equality;
	CPropertyStorage* given;
	CPropertyEvaluatorMember(CPropertyStorage* s, u32 i, bool v, bool e, LPCSTR n) : CPropertyEvaluator<T>(nullptr, n), id(i), value(v), equality(e), given(s) {}
	void setup(T* object, CPropertyStorage* storage) override { CPropertyEvaluator<T>::setup(object, given ? given : storage); }
	bool evaluate() override { return (this->property(id) == value) == equality; }
};
template <class O, template <class> class B> struct CWrapperAbstract2 : B<CScriptGameObject>
{
	O* m_object = nullptr;
	template <class... A> CWrapperAbstract2(A&&... a) : B<CScriptGameObject>(std::forward<A>(a)...) {}
	void setup(CScriptGameObject* object, CPropertyStorage* storage) override;
	O& object() const { return *m_object; }
};
template <class T> struct RigPlanner
{
	CPropertyStorage m_storage;
	std::map<u32, CPropertyEvaluator<T>*> evaluators;
	std::vector<std::pair<u32, CActionBase<T>*>> operators;
	void add_evaluator(u32 id, CPropertyEvaluator<T>* e) { evaluators[id] = e; }
	void add_condition(CActionBase<T>* a, u32 id, bool value) { a->add_condition({id, value}); }
	void add_effect(CActionBase<T>* a, u32 id, bool value) { a->add_effect({id, value}); }
	void add_operator(u32 id, CActionBase<T>* a) { operators.push_back({id, a}); }
};
typedef CPropertyEvaluator<CScriptGameObject> CScriptPropertyEvaluator;
typedef RigPlanner<CScriptGameObject> CScriptActionPlanner;
// A planner that is something to do for another planner too
struct RigStalkerPlanner : CScriptActionPlanner, CActionBase<CScriptGameObject>
{
	CAI_Stalker* m_object;
	RigStalkerPlanner(CAI_Stalker* o, LPCSTR n = "", LPCSTR plan = "") : m_object(o) { name = n, deed = plan; }
	CAI_Stalker& object() const { return *m_object; }
	using CScriptActionPlanner::add_condition;
	using CScriptActionPlanner::add_effect;
};
template <class T> using CActionPlannerActionScript = RigStalkerPlanner;
struct CStalkerPlanner : CScriptActionPlanner
{
	CAI_Stalker* m_object;
	CStalkerPlanner(CAI_Stalker* o) : m_object(o) {}
	void add_evaluators();
	void add_actions();
};
struct CStalkerCombatPlanner : RigStalkerPlanner
{
	CStalkerCombatPlanner(CAI_Stalker* o, LPCSTR n = "") : RigStalkerPlanner(o, n, "Combat") {}
	enum { POST_COMBAT_WAIT_INTERVAL = 3000 };
	bool m_last_wounded = false;
	void add_evaluators();
	void add_actions();
};
extern u32 ENEMY_INERTIA_TIME_SEARCH;
#define PLANNER(name, plan) struct name : RigStalkerPlanner { name(CAI_Stalker* o, LPCSTR n = "") : RigStalkerPlanner(o, n, #plan) {} void add_evaluators(); void add_actions(); }
PLANNER(CStalkerDeathPlanner, Death);
PLANNER(CStalkerALifePlanner, Alife);
PLANNER(CStalkerDangerPlanner, Danger);
PLANNER(CStalkerDangerUnknownPlanner, DangerUnknown);
PLANNER(CStalkerDangerInDirectionPlanner, DangerInDirection);
PLANNER(CStalkerDangerGrenadePlanner, DangerGrenade);
PLANNER(CStalkerDangerBySoundPlanner, DangerBySound);
PLANNER(CStalkerAnomalyPlanner, Anomaly);
PLANNER(CStalkerGetDistancePlanner, GetDistance);
PLANNER(CStalkerKillWoundedPlanner, KillWounded);
PLANNER(stalker_low_cover_planner, LowCover);
PLANNER(CStalkerSearchPlanner, Search);
#include "actions.h" // everything the planners can do, by name
#ifdef XR_USE_RUST
struct CRandom32;
#include "xr_rs_stalker.h"
struct CStalkerDeed : CStalkerActionBase { CStalkerDeed(XrRsDeed d, CPropertyStorage*, CAI_Stalker* o, LPCSTR n) : CStalkerActionBase(deed_names[u32(d)], o, n) {} };
struct CStalkerPlan : RigStalkerPlanner
{
	static LPCSTR plan_name(u32 plan)
	{
		static const LPCSTR names[] = {"Stalker", "Death", "Alife", "Combat", "Danger", "DangerUnknown", "DangerInDirection", "DangerGrenade",
			"DangerBySound", "Anomaly", "GetDistance", "KillWounded", "LowCover", "Search"};
		return names[plan];
	}
	CStalkerPlan(u32 plan, CAI_Stalker* o, LPCSTR n) : RigStalkerPlanner(o, n, plan_name(plan)) {}
};
namespace xr_rs_stalker { void fill(CScriptActionPlanner& planner, xr_rs_evaluators::Plan plan, CAI_Stalker* object, CPropertyStorage* above); }
#endif

// ---- who is there ----
struct CEntity : CGameObject
{
	bool is_alive = true;
	Fvector position = {};
	struct { struct { u32 type = STYPE_VISIBLEFORAI; } spatial; } space, *SpatialComponent = &space;
	bool g_Alive() const { return is_alive; }
	const Fvector& Position() const { return position; }
	u32 g_Team() const { return 1; }
	u32 g_Squad() const { return 2; }
	u32 g_Group() const { return 3; }
};
#ifdef XR_USE_RUST
#define DECLARE_SCRIPT_REGISTER_FUNCTION
enum ESoundTypes : u32 {};
#include "xr_rs_stalker_himself.h"
class CDangerObject;
template <class T> IC MemorySpace::CMemoryObject<T>::CMemoryObject() { m_squad_mask.one(); m_object = 0; }
#endif
struct RigMemory
{
	const CEntityAlive* m_object = nullptr;
	struct { Fvector m_position = {}; u32 m_level_vertex_id = 0; } m_object_params;
};
#ifndef XR_USE_RUST
typedef RigMemory CMemoryInfo;
#endif
#ifndef XR_USE_RUST
struct CDangerObject
{
	enum EDangerType
	{
		eDangerTypeBulletRicochet = u32(0), eDangerTypeAttackSound, eDangerTypeEntityAttacked, eDangerTypeEntityDeath,
		eDangerTypeFreshEntityCorpse, eDangerTypeAttacked, eDangerTypeGrenade, eDangerTypeEnemySound, eDangerTypeDummy = u32(-1),
	};
	EDangerType kind;
	Fvector at;
	const CObject* grenade;
	const EDangerType& type() const { return kind; }
	const Fvector& position() const { return at; }
	const CObject* dependent_object() const { return grenade; }
};
#endif
struct CEnemyManager
{
	typedef xr_vector<const CEntityAlive*> ENEMIES;
	const CEntityAlive* chosen = nullptr;
	u32 last_time = 0;
	xr_vector<const CEntityAlive*> all;
	const CEntityAlive* selected() const { return chosen; }
	u32 last_enemy_time() const { return last_time; }
	const xr_vector<const CEntityAlive*>& objects() const { return all; }
};
struct CMemoryManager
{
	CEnemyManager enemies;
	struct { std::set<const CObject*> seen; bool visible_now(const CObject* o) const { return seen.count(o) != 0; } } eyes;
	struct { CDangerObject* chosen = nullptr; const CDangerObject* selected() const { return chosen; } } dangers;
	struct { const CObject* chosen = nullptr; const CObject* selected() const { return chosen; } } items;
	RigMemory remembered;
	const CNpcMind* m_mind = nullptr; // of the stalker who asks
	const CNpcMind& mind() const { return *m_mind; }
	auto& enemy() { return enemies; }
	auto& enemy() const { return enemies; }
	auto& visual() const { return eyes; }
	auto& danger() const { return dangers; }
	auto& item() const { return items; }
	RigMemory memory(const CEntityAlive*) const { return remembered; }
};
class CEntityAlive : public CEntity
{
public:
	bool is_human = false;
	virtual bool human_being() const { return is_human; }
};
#ifdef XR_USE_RUST
#include "danger_object.h"
#endif
class CCustomMonster : public CEntityAlive
{
public:
	CMemoryManager all;
	float panic = 0;
	CMemoryManager& memory() const { return const_cast<CMemoryManager&>(all); }
	float panic_threshold() const { return panic; }
};
class CActor : public CEntityAlive
{
public:
	CMemoryManager all;
	const CMemoryManager& memory() const { return all; }
};
CActor* Actor();

// ---- covers ----
class CCoverPoint
{
public:
	Fvector at;
	const Fvector& position() const { return at; }
};
struct CStalkerMovementRestrictor { CStalkerMovementRestrictor(CAI_Stalker*, bool, bool) {} };
struct RigCoverEvaluator
{
	const CCoverPoint* chosen = nullptr;
	const CCoverPoint* selected() const { return chosen; }
	void invalidate() { note("forgets the cover"); chosen = nullptr; }
	void setup(const Fvector& enemy, float a, float b, float c) { note("%d %d %d", int(a), int(b), int(c)); note("cover from", enemy); }
	const CCoverPoint* best_cover(const Fvector& from, float radius, const CStalkerMovementRestrictor& r);
};
namespace smart_cover
{
	struct cover { shared_str name; bool has_fire; bool can_fire() const { return has_fire; } const shared_str& id() const { return name; } };
	struct loophole
	{
		shared_str name;
		bool is_exit;
		u32 actions;
		bool exitable() const { return is_exit; }
		bool is_action_available(const shared_str& a) const { return actions >> a.size() % 32 & 1; }
	};
}
struct stalker_movement_params
{
	const smart_cover::cover* m_cover = nullptr;
	const smart_cover::loophole* m_loophole = nullptr;
	const Fvector* m_fire = nullptr;
	const smart_cover::cover* cover() const { return m_cover; }
	const smart_cover::loophole* cover_loophole() const { return m_loophole; }
	const Fvector* cover_fire_position() const { return m_fire; }
};
struct stalker_movement_manager_smart_cover
{
	stalker_movement_params current, target;
	bool is_there = false, is_default = false, is_combat = false, sees_enemy = false, is_animated = false, is_in_the_way = false;
	const stalker_movement_params& current_params() const { return current; }
	const stalker_movement_params& target_params() const { return target; }
	bool path_completed() const { return is_there; }
	bool default_behaviour() const { return is_default; }
	bool combat_behaviour() const { return is_combat; }
	bool enemy_in_fov() const { return sees_enemy; }
	bool is_object_on_the_way(const CEntity*, float) const { return is_in_the_way; }
	int restricted = 0;
	const int& restrictions() const { return restricted; }
	struct Transition { bool is; const Transition& animation() const { return *this; } bool has_animation() const { return is; } };
	Transition current_transition() const { return {is_animated}; }
};

// ---- the group ----
struct CAgentMember { const CCoverPoint* m_cover = nullptr; const CCoverPoint* cover() const { return m_cover; } };
class CAgentManager
{
public:
	struct
	{
		CAgentMember me;
		std::set<const CObject*> fighting;
		bool may_throw = false;
		CAgentMember& member(const CObject*) { return me; }
		bool can_throw_grenade(const Fvector& at) const;
		bool registered_in_combat(const CAI_Stalker* s) const;
		xr_vector<const CEntityAlive*> all;
	} members;
	struct { u16 processor = 0; u16 wounded_processor(const CEntityAlive*) const { return processor; } } enemies;
	struct Location
	{
		CAgentManager* manager;
		void make_suitable(CAI_Stalker*, const CCoverPoint* point);
	};
	auto& member() { return members; }
	auto& enemy() { return enemies; }
	Location location() { return {this}; }
	// The same with the names of today
	const CCoverPoint* cover(const CObject*) const { return members.me.cover(); }
	bool registered_in_combat(const CAI_Stalker* s) const { return members.registered_in_combat(s); }
	void make_suitable(CAI_Stalker* s, const CCoverPoint* point) { location().make_suitable(s, point); }
	xr_rs_stalker_squad* m_squad = nullptr;
};
struct GroupHierarchyHolder { typedef xr_vector<CEntity*> MEMBER_REGISTRY; };
struct CGroupHierarchyHolder
{
	GroupHierarchyHolder::MEMBER_REGISTRY all;
	CAgentManager* agents;
	u32 m_dwLastActionTime = 0, m_dwLastAction = 0;
	const GroupHierarchyHolder::MEMBER_REGISTRY& members() const { return all; }
	CAgentManager& agent_manager() const { return *agents; }
};
struct CLevel
{
	CGroupHierarchyHolder the_group;
	CLevel& seniority_holder() { return *this; }
	CLevel& team(u32) { return *this; }
	CLevel& squad(u32) { return *this; }
	CGroupHierarchyHolder& group(u32) { return the_group; }
};
CLevel& Level();

// ---- the stalker ----
class CInventoryItem : public CObject {};
class CWeapon : public CInventoryItem
{
public:
	enum { eIdle, eReload = 4 };
	int ammo, size;
	u32 state;
	int GetAmmoElapsed() const { return ammo; }
	int GetAmmoMagSize() const { return size; }
	u32 GetState() const { return state; }
};
class CScriptGameObject
{
public:
	CAI_Stalker* who;
	CAI_Stalker& object() const { return *who; }
};
#ifdef XR_USE_RUST
#include "_fighter.h"
#endif
class CAI_Stalker : public CCustomMonster
#ifdef XR_USE_RUST
	, public RigFighter
#endif
{
public:
	CScriptGameObject lua;
	CAgentManager agents;
	stalker_movement_manager_smart_cover move;
	RigCoverEvaluator covers, *m_ce_best = &covers;
	CStalkerPlanner* planner;
	CWeapon weapon;
	CInventoryItem grenade, *grenades = nullptr, *active = nullptr;
	std::function<void()> selector;
	u32 m_anomaly_detect_suppress_until = 0, thrown = 0, interval = 0;
	bool knows = false; // his enemy
	bool has_weapon = false, is_ready = false, near_anomaly = false, in_anomaly = false, can_detour = false, is_wounded = false,
		is_dying = false, hates_player = false, throws = false;
	CScriptGameObject* lua_game_object() { return &lua; }
	CAgentManager& agent_manager() { return agents; }
	stalker_movement_manager_smart_cover& movement() { return move; }
	const stalker_movement_manager_smart_cover& movement() const { return move; }
	CStalkerPlanner& brain() { return *planner; }
	CAI_Stalker& animation() { return *this; }
	const std::function<void()>& global_selector() const { return selector; }
	CAI_Stalker& inventory() { return *this; }
	CInventoryItem* ItemFromSlot(u16) { return grenades; }
	CInventoryItem* ActiveItem() { return active; }
	CInventoryItem* best_weapon() { return has_weapon ? &weapon : nullptr; }
	CInventoryItem* item_to_kill() { return best_weapon(); }
	bool item_can_kill() { return has_weapon && weapon.ammo; }
	bool remember_item_to_kill() { return grenades; }
	bool remember_ammo() { return is_ready; }
	bool ready_to_kill() { return is_ready; }
	bool ready_to_detour() { return can_detour; }
	bool undetected_anomaly() { return near_anomaly; }
	bool inside_anomaly() { return in_anomaly; }
	bool wounded(const int*) const { return is_wounded; }
	bool critically_wounded() { return is_dying; }
	bool is_relation_enemy(const CEntity*) const { return hates_player; }
	u32 last_throw_time() const { return thrown; }
	u32 throw_time_interval() const { return interval; }
	void throw_target(const Fvector& at, u32 vertex, CEntityAlive* enemy) { note("will throw to", at); note("%d %d", vertex, enemy->ID()); }
	bool throw_enabled() const { note("looks if the way is free"); return throws; }
	bool too_far_to_kill_enemy(const Fvector&) const { return false; }
};
template <class O, template <class> class B> void CWrapperAbstract2<O, B>::setup(CScriptGameObject* o, CPropertyStorage* s)
{
	B<CScriptGameObject>::setup(o, s);
	m_object = &o->object();
}
template <> inline void CWrapperAbstract2<CAI_Stalker, CPropertyEvaluatorMember>::setup(CScriptGameObject* o, CPropertyStorage* s)
{
	CPropertyEvaluatorMember<CScriptGameObject>::setup(o, s);
	m_object = &o->object();
}

// ---- the world ----
class CBaseFunction { public: virtual float ffGetValue() = 0; };
struct RigEstimate
{
	const CEntityAlive *m = nullptr, *e = nullptr;
	const CObject *mi = nullptr, *ei = nullptr;
	const CEntityAlive*& member() { return m; }
	const CEntityAlive*& enemy() { return e; }
	const CObject*& member_item() { note("starts to think"); return mi; }
	const CObject*& enemy_item() { return ei; }
};
enum class XrRsRating { VictoryProbability };
struct CEF_Storage
{
	RigEstimate about;
	CBaseFunction* m_pfVictoryProbability;
	float rate(XrRsRating) { return m_pfVictoryProbability->ffGetValue(); }
	RigEstimate& non_alife() { return about; }
};
namespace luabind { template <class T> struct functor { bool answer; bool operator()(CScriptGameObject*) const { note("the script is asked"); return answer; } }; }
struct CSE_ALifeHumanAbstract : CObject
{
	u16 m_smart_terrain_id = 0;
	CSE_ALifeHumanAbstract& brain() { return *this; }
	void select_task() { note("selects a task"); }
};
struct CAI_Space
{
	bool has_alife = false, has_script = false, script_allows = false;
	CSE_ALifeHumanAbstract someone, *me = nullptr;
	CEF_Storage estimates;
	const void* get_alife() const { return has_alife ? this : nullptr; }
	CAI_Space& alife() { return *this; }
	CAI_Space& objects() { return *this; }
	CSE_ALifeHumanAbstract* object(u16, bool) { return me; }
	CEF_Storage& ef_storage() { return estimates; }
	CAI_Space& cover_manager() { return *this; }
	const CCoverPoint* best_cover(const Fvector& from, float radius, RigCoverEvaluator& e, const CStalkerMovementRestrictor&);
	CAI_Space& script_engine() { return *this; }
	bool functor(LPCSTR, luabind::functor<bool>& f) { f.answer = script_allows; return has_script; }
};
CAI_Space& ai();
inline const CCoverPoint* RigCoverEvaluator::best_cover(const Fvector& from, float radius, const CStalkerMovementRestrictor& r) { return ai().best_cover(from, radius, *this, r); }
u32 dwfChooseAction(u32, float, float, float, float, u32, u32, u32, u32, u32, u32, u32, u32, CEntity* = nullptr, float = 100.f);

// What he knows of an enemy, as in the piece "stalker"
struct RigKnown
{
	struct Moment { u32 time, previous; Fvector place; u32 vertex; Fvector own; u32 own_vertex; };
	const CEntityAlive* who;
	bool seen, visible, hit;
	Moment as_seen, as_hit;
};
