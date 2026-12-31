// Test-rig stand-in for what stalkers who talk and are afraid include: their memories, squad, movement
// and the planners, with only the fields that count. What they say and do is noted.
#pragma once
#include "people.h"
struct XrRsObjects;

// ---- what they remember ----
#include "memory_space.h"
class CCustomMonster;
class CAI_Stalker;
class CDangerObject;
// What he fears. How he finds it is in ../npc_memory
class CDangerManager
{
public:
	xr_vector<CDangerObject> all;
	int worst = -1;
	void add(const CDangerObject& danger);
	const CDangerObject* selected() const;
};
struct RigScriptError {};
struct RigEnemy { const CEntityAlive* now = nullptr; const CEntityAlive* selected() const { return now; } };
struct CVisualMemoryManager
{
	typedef xr_vector<MemorySpace::CVisibleObject> VISIBLES;
	VISIBLES all;
	bool is_there = true;
	u64 the_mask = 1;
	std::set<const CObject*> in_view;
	const VISIBLES& objects() const { return all; }
	const VISIBLES* objectsPtr() const { return is_there ? &all : nullptr; }
	u64 mask() const { return the_mask; }
	bool visible_now(const CGameObject* o) const { return in_view.count(o) != 0; }
};
struct CItemManager { bool useful(const CGameObject* o) const; };
class CMemoryManager
{
public:
	CCustomMonster* owner = nullptr;
	RigEnemy the_enemy;
	CDangerManager* dangers = nullptr;
	CVisualMemoryManager eyes;
	CItemManager items;
	RigEnemy& enemy() { return the_enemy; }
	CDangerManager& danger() { return *dangers; }
	CVisualMemoryManager& visual() { return eyes; }
	CItemManager& item() { return items; }
	void make_object_visible_somewhen(const CEntityAlive* enemy, CMemoryManager& theirs);
};

// ---- the squad ----
class CCoverPoint;
#include "stalker_decision_space.h"
#ifndef XR_USE_RUST
#include "member_order.h"
#include "danger_location.h"
#else
// What a member has to react to, and a place to avoid. The squad that keeps them in Rust is another piece: squad
class CMemberOrder
{
	CAI_Stalker* m_object;
	const CCoverPoint* m_cover = nullptr;
public:
	struct Reaction { u32 m_time = 0; bool m_processing = false; };
	struct CGrenadeReaction : Reaction { const CExplosive* m_grenade = nullptr; } grenade;
	struct CMemberDeathReaction : Reaction { CAI_Stalker* m_member = nullptr; } corpse;
	CMemberOrder(CAI_Stalker* o) : m_object(o) {}
	CAI_Stalker& object() const { return *m_object; }
	const CCoverPoint* cover() const { return m_cover; }
	void cover(const CCoverPoint* c) { m_cover = c; }
	CGrenadeReaction& grenade_reaction() { return grenade; }
	CMemberDeathReaction& member_death_reaction() { return corpse; }
};
#endif
class CAgentMemberManager
{
public:
	typedef xr_vector<CMemberOrder*> MEMBER_STORAGE;
	MEMBER_STORAGE all, fighters;
	bool is_group = true, is_from_side = false;
	const MEMBER_STORAGE& members() const { return all; }
	MEMBER_STORAGE& combat_members() { return fighters; }
	bool group_behaviour() const { return is_group; }
	bool cover_detouring() const { return is_from_side; }
	bool registered_in_combat(const CAI_Stalker* o) const { for (auto* m : fighters) if (&m->object() == o) return true; return false; }
	CMemberOrder& member(const CAI_Stalker* o) const { for (auto* m : all) if (&m->object() == o) return *m; rig_fail("member"); }
	bool can_cry_noninfo_phrase() const;
};
struct RigSquadEnemies
{
	xr_vector<const CEntityAlive*> all;
	std::map<const CEntityAlive*, std::pair<bool, u16>> wounded;
	xr_vector<const CEntityAlive*>& enemies() { return all; }
	bool wounded_processed(const CEntityAlive* o) { return wounded.count(o) && wounded[o].first; }
	u16 wounded_processor(const CEntityAlive* o) { return wounded.count(o) ? wounded[o].second : u16(-1); }
};
class CAgentManager;
#ifndef XR_USE_RUST
struct RigPlaces { CAgentManager* squad; void add(intrusive_ptr<CDangerLocation> place); };
#endif
struct RigGrenades { void register_explosive(const CExplosive*, const CGameObject* o) { note("  the squad hears of %d", o->ID()); } };
class CAgentManager
{
public:
	CAgentMemberManager members;
	RigSquadEnemies enemies;
	RigGrenades grenades;
	CAgentMemberManager& member() { return members; }
	void begin_avoiding(const Fvector& position, u32 since, u32 lasts, float radius);
#ifndef XR_USE_RUST
	RigPlaces places{this};
	RigSquadEnemies& enemy() { return enemies; }
	RigPlaces& location() { return places; }
	RigGrenades& explosive() { return grenades; }
#else
	enum class Reaction { Corpse, Grenade };
	bool can_cry_noninfo_phrase() const { return members.can_cry_noninfo_phrase(); }
	bool group_behaviour() const { return members.is_group; }
	bool cover_detouring() const { return members.is_from_side; }
	bool registered_in_combat(const CAI_Stalker* o) const { return members.registered_in_combat(o); }
	u32 member_count() const { return u32(members.all.size()); }
	u32 combat_member_count() const { return u32(members.fighters.size()); }
	u32 enemy_count() const { return u32(enemies.all.size()); }
	bool wounded_processed(const CEntityAlive* o) { return enemies.wounded_processed(o); }
	u16 wounded_processor(const CEntityAlive* o) { return enemies.wounded_processor(o); }
	const CCoverPoint* cover(const CAI_Stalker* o) const { return members.member(o).cover(); }
	const CGameObject* reaction(const CAI_Stalker* o, Reaction to, u32& since) const;
	void clear_reaction(const CAI_Stalker* o, Reaction to);
	void avoid(const CGameObject* o, u32 lasts, float radius) { begin_avoiding(o->Position(), Device.dwTimeGlobal, lasts, radius); }
	void avoid(const CCoverPoint* cover, u32 lasts, float radius);
	void register_explosive(const CGameObject* o) { grenades.register_explosive(nullptr, o); }
#endif
};

// ---- the stalker ----
#include "ai_monster_space.h"
#include "ai_stalker_space.h"
using namespace MonsterSpace;
class CSoundPlayer
{
public:
	const CObject* owner = nullptr;
	u32 until = 0, mask = 0;
	u32 active_sound_count(bool only_playing) const { return Device.dwTimeGlobal < until ? 1 : 0; }
	void set_sound_mask(u32 m) { mask = m; note("  %d has the mask %08x", owner->ID(), m); }
	void play(u32 sound, u32 max_start = 0, u32 min_start = 0, u32 max_stop = 0, u32 min_stop = 0, u32 id = u32(-1))
	{
		note("  %d says %d, starts %u %u, ends %u %u, sample %d", owner->ID(), sound, max_start, min_start, max_stop, min_stop, id);
		if (sound != StalkerSpace::eStalkerSoundRunningInDanger)
			until = Device.dwTimeGlobal + 300;
	}
};
struct RigLegs
{
	MonsterSpace::EMovementType gait = MonsterSpace::eMovementTypeStand;
	MonsterSpace::EMentalState mood = MonsterSpace::eMentalStateDanger;
	MonsterSpace::EBodyState body = MonsterSpace::eBodyStateStand;
	float now = 0;
	MonsterSpace::EMovementType movement_type() const { return gait; }
	MonsterSpace::EMentalState mental_state() const { return mood; }
	MonsterSpace::EBodyState body_state() const { return body; }
	float speed(int) const { return now; }
};
struct CSightAction { const CGameObject* at; CSightAction(const CGameObject* o, bool) : at(o) {} };
struct RigSight { void setup(const CSightAction& a) { note("  looks at %d", a.at->ID()); } };
struct RigBrain { bool affects = true; bool affect_cover() const { return affects; } };
struct RigBody { int movement() const { return 0; } };
struct CObjectHandler
{
	struct { bool is_ready = false; bool initialized() const { return is_ready; } } hands;
	auto& planner() { return hands; }
	bool is_handling_objects() const { return hands.initialized(); }
};
class CBolt : public CGameObject {};
class CInventoryItem { public: virtual ~CInventoryItem() {} bool fits = true; };
class RigThing : public CGameObject, public CInventoryItem {};
class RigGrenade : public CGrenade, public CInventoryItem {}; // one that lies around, or flies
class CInventory { public: bool CanTakeItem(CInventoryItem* i) const { return i->fits; } };
class CCustomMonster : public CEntityAlive
{
public:
	mutable CMemoryManager memories;
	CMemoryManager& memory() const { return memories; }
};
#ifdef XR_USE_RUST
struct Fmatrix;
#include "_fighter.h"
#endif
class CAI_Stalker : public CCustomMonster, public CObjectHandler
#ifdef XR_USE_RUST
	, public RigFighter
#endif
{
public:
	CAgentManager* squad = nullptr;
	mutable CSoundPlayer voice;
	RigLegs legs;
	RigSight eyes;
	RigBrain mind;
	RigBody body;
	CInventory bag;
#ifdef XR_USE_RUST
	void hold(const CCoverPoint* c) { m_fight.cover = c; }
	bool& is_cover_good() { return m_fight.is_cover_good; }
	void make_noise(bool yes) { set(XrRsStalkerSetting::HasDeathSound, yes); }
#else
	const CCoverPoint* m_best_cover = nullptr;
	bool m_best_cover_actual = true, m_death_sound_enabled = true;
	void hold(const CCoverPoint* c) { m_best_cover = c; }
	bool& is_cover_good() { return m_best_cover_actual; }
	void make_noise(bool yes) { m_death_sound_enabled = yes; }
#endif
	bool is_hurt = false, is_badly_hurt = false, is_immortal = false, shoots = true;
	CAgentManager& agent_manager() const { return *squad; }
	CSoundPlayer& sound() const { return voice; }
	RigLegs& movement() { return legs; }
	RigSight& sight() { return eyes; }
	RigBrain& brain() { return mind; }
	RigBody* character_physics_support() { return &body; }
	const CInventory& inventory() const { return bag; }
	bool wounded() const { return is_hurt; }
	bool critically_wounded() const { return is_badly_hurt; }
	bool invulnerable() const { return is_immortal; }
	bool fire_make_sense() const { return shoots; }
	bool is_special_killer(CObject* o) const { return o && !dynamic_cast<CEntityAlive*>(o); }
	void update_object_handler() {}
	bool useful(const CItemManager* manager, const CGameObject* object) const;
	void react_on_grenades();
	void react_on_member_death();
	void process_enemies();
#ifndef XR_USE_RUST
	void on_danger_location_add(const CDangerLocation& location);
	void on_danger_location_remove(const CDangerLocation& location);
#endif
	void on_danger_location_add(const Fvector& position, float radius);
	void on_danger_location_remove(const Fvector& position, float radius);
	void Die(CObject* who);
	void UpdateCL();
};
class CActor : public CEntityAlive {};
extern float g_ai_cover_danger_radius;
extern u32 g_ai_cover_danger_time;

// ---- his plans ----
struct CPropertyStorage
{
	std::map<u32, bool> all;
	bool property(u32 id) const { auto i = all.find(id); if (i == all.end()) rig_fail("nobody has set this property"); return i->second; }
	void set_property(u32 id, bool value) { all[id] = value; note("  property %u is %d", id, value); }
};
class CStalkerActionCombatBase
{
public:
	CAI_Stalker* m_object;
	CPropertyStorage* m_storage;
	CAI_Stalker& object() const { return *m_object; }
	bool fire_make_sense() const { return m_object->fire_make_sense(); }
	void fire() { note("  fires"); }
	void aim_ready() { note("  aims"); }
	void initialize() {}
	void execute() {}
	void play_panic_sound(u32 max_start = 0, u32 min_start = 0, u32 max_stop = 0, u32 min_stop = 0, u32 id = u32(-1));
	void play_attack_sound(u32 max_start = 0, u32 min_start = 0, u32 max_stop = 0, u32 min_stop = 0, u32 id = u32(-1));
	void play_start_search_sound(u32 max_start = 0, u32 min_start = 0, u32 max_stop = 0, u32 min_stop = 0, u32 id = u32(-1));
	void play_enemy_lost_sound(u32 max_start = 0, u32 min_start = 0, u32 max_stop = 0, u32 min_stop = 0, u32 id = u32(-1));
};
struct CStalkerActionTakeCover : CStalkerActionCombatBase { void initialize(); };
struct CStalkerActionHoldPosition : CStalkerActionCombatBase { void execute(); };
struct CStalkerActionDetourEnemy : CStalkerActionCombatBase { void initialize(); };
struct CStalkerActionHoldPositionLowCover : CStalkerActionCombatBase { void execute(); };
struct CScriptActionPlanner { CPropertyStorage m_storage; };
struct CStalkerCombatPlanner : CScriptActionPlanner
{
	CAI_Stalker* m_object;
	CAI_Stalker& object() const { return *m_object; }
	void initialize();
};
struct CStalkerSoundData { CAI_Stalker* who; CAI_Stalker& object() const { return *who; } };
struct CStalkerSoundDataVisitor
{
	CAI_Stalker* m_object;
	CAI_Stalker& object() const { return *m_object; }
	~CStalkerSoundDataVisitor();
	void visit(CStalkerSoundData* data);
};

// ---- the level and scripts ----
struct CLevel { struct { std::map<u16, CObject*> all; CObject* net_Find(u16 id) const { auto i = all.find(id); return i == all.end() ? nullptr : i->second; } } Objects; };
CLevel& Level();
inline int told(const CScriptGameObject* o) { return o ? o->of->ID() : -1; }
inline float told(const Fvector& v) { return v.x; }
inline int told(bool b) { return b; }
inline float told(float f) { return f; }
inline std::string text(int i) { return std::to_string(i); }
inline std::string text(float f) { char s[32]; snprintf(s, sizeof(s), "%.9g", f); return s; }
void script_is_called(LPCSTR name, const std::string& with); // may throw
namespace luabind
{
	template <class T> struct functor
	{
		LPCSTR name;
		template <class... A> void operator()(A... a) { script_is_called(name, ((text(told(a)) + " ") + ...)); }
	};
}
struct RigScripts { bool is_there = true; template <class T> bool functor(LPCSTR name, T& f) { f.name = name; return is_there; } };
struct CAI_Space { RigScripts scripts; RigScripts& script_engine() { return scripts; } };
CAI_Space& ai();
template <class T> void save_data(const T&, NET_Packet&) {}
template <class T> void load_data(T&, IReader&) {}
#include "danger_object.h"
