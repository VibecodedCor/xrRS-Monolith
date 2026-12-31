// Test-rig stand-in for what the squads of NPCs include: the memories of NPCs, estimates
// and scripts. Who sees whom, the chances to win and what scripts say are made up by the rig.
#pragma once
#include "people.h"

// ---- the managers of memories that have their own rigs ----
#include "memory_space.h"
class CCustomMonster;
class CAI_Stalker;
class CVisualMemoryManager
{
public:
	CCustomMonster* owner;
	xr_vector<MemorySpace::CVisibleObject>* seen = nullptr;
	CVisualMemoryManager(CCustomMonster* o) : owner(o) {}
	bool visible_now(const CGameObject* o) const;
	void add_visible_object(const CObject* o);
};
struct RigHits { u16 last = 0xffff; u16 last_hit_object_id() const { return last; } };
#ifdef XR_USE_RUST
struct xr_rs_npc_squad;
struct xr_rs_npc_mind;
struct CMemoryManager;
struct CNpcMind // only what a squad asks it for
{
	xr_rs_npc_mind* m = nullptr;
	const CMemoryManager* owner = nullptr;
	xr_rs_npc_mind* get() const { return m; }
	template <class F> const CEntityAlive* with_game(F, u32* from) const;
};
#endif
struct CMemoryManager
{
	CCustomMonster* owner;
	CVisualMemoryManager eyes;
	xr_vector<MemorySpace::CSoundObject>* heard = nullptr;
	xr_vector<MemorySpace::CHitObject>* hits = nullptr;
	RigHits last_hit;
	bool asks_script = false;
#ifdef XR_USE_RUST
	CNpcMind m_mind;
	const CNpcMind& mind() const { return m_mind; }
	xr_rs_npc_squad* shared = nullptr;
	// What Rust reads of it, and what has changed there
	void push() const;
	void pull() const;
#else
	void push() const {}
	void pull() const {}
#endif
	CMemoryManager(CCustomMonster* o) : owner(o), eyes(o) {}
	CVisualMemoryManager& visual() { return eyes; }
	RigHits& hit() { return last_hit; }
	bool is_useful(const CEntityAlive* o) const;
	template <class F> void fill_enemies(const F& tell) const
	{
		for (const auto& memory : *eyes.seen)
			if (const auto* o = memory.m_enabled ? dynamic_cast<const CEntityAlive*>(memory.m_object) : nullptr)
				if (is_useful(o))
					tell(o);
	}
	const CEntityAlive* next_enemy(u32& from) const
	{
		pull();
		while (from < eyes.seen->size())
		{
			const auto& memory = (*eyes.seen)[from++];
			if (const auto* o = memory.m_enabled ? dynamic_cast<const CEntityAlive*>(memory.m_object) : nullptr)
				if (is_useful(o))
					return o;
		}
		return nullptr;
	}
	void make_object_visible_somewhen(const CEntityAlive* o, CMemoryManager&) { pull(), eyes.add_visible_object(o), push(); }

	struct Choice { bool is_there = false; const void* selected() const { return is_there ? this : nullptr; } } an_item, an_enemy, a_danger;
	const Choice& item() const { return an_item; }
	const Choice& enemy() const { return an_enemy; }
	const Choice& danger() const { return a_danger; }
};
#ifndef XR_USE_RUST
namespace xr_rs_npc_memory
{
	template <class T> int find(const T& objects, u16 id)
	{
		for (u32 i = 0; i < objects.size(); ++i) if (objects[i].m_object && objects[i].m_object->ID() == id) return int(i);
		return -1;
	}
}
#endif
class CAgentManager;
// What the members of a squad share
#ifdef XR_USE_RUST
struct xr_rs_npc_squad { struct { const void* first; u32 count; } seen, heard, hits; }; // Rust keeps more behind it
struct xr_rs_npc_mind // the same
{
	const xr_rs_npc_squad* squad;
	u64 lists[10];
	const void *danger, *enemy, *given_enemy, *last_enemy, *item;
	u32 times[5];
	u16 last_hit_by;
};
static_assert(offsetof(xr_rs_npc_mind, danger) == 88 && offsetof(xr_rs_npc_mind, last_hit_by) == 148, "as in xr_rs_npc_memory.h");
extern "C"
{
	xr_rs_npc_squad* xr_rs_npc_squad_new(const u32* fields);
	void xr_rs_npc_squad_take(const xr_rs_npc_squad* squad, const void* seen, const void* heard, const void* hits, const u32* counts);
	xr_rs_npc_mind* xr_rs_npc_mind_new(const CObject* object, int is_stalker, const void* danger_table, const u32* fields);
	void xr_rs_npc_join(const xr_rs_npc_mind* mind, const xr_rs_npc_squad* squad);
}
inline void xr_rs_npc_next_enemy() {}
template <class F> const CEntityAlive* CNpcMind::with_game(F, u32* from) const { return owner->next_enemy(*from); }
#else
struct xr_rs_npc_squad
{
	xr_vector<MemorySpace::CVisibleObject>* seen = nullptr;
	xr_vector<MemorySpace::CSoundObject>* heard = nullptr;
	xr_vector<MemorySpace::CHitObject>* hits = nullptr;
};
void xr_rs_npc_squad_share(const xr_rs_npc_squad* lists, u64 fighting);
void xr_rs_npc_squad_drop_member(const xr_rs_npc_squad* lists, u64 gone);
void xr_rs_npc_squad_tell(const xr_rs_npc_squad* lists, u16 id, u64 mask);
const MemorySpace::CMemoryObject<CGameObject>* xr_rs_npc_recall_previous(const xr_rs_npc_squad* lists, u16 id, u32 time);
class CAgentMemoryManager
{
public:
	CAgentManager* squad;
	const xr_rs_npc_squad* lists = nullptr;
	CAgentMemoryManager(CAgentManager* o) : squad(o) {}
	auto& visibles() { return *lists->seen; }
	auto& sounds() { return *lists->heard; }
	auto& hits() { return *lists->hits; }
	void update();
	void remove_links(CObject*) {}
	void update_memory_masks(u64 gone) { xr_rs_npc_squad_drop_member(lists, gone); }
	void update_memory_mask(u64 gone, u64& mask) { mask = (((gone ^ u64(-1) ^ (gone - 1)) & mask) >> 1) | (mask & (gone - 1)); }
	void object_information(const CObject* o, u32& time, Fvector& position)
	{
		position.set(0, 0, 0); // the engine leaves it as it is if it has seen them once only, and that is anything
		if (const auto* last = xr_rs_npc_recall_previous(lists, o->ID(), time))
			time = last->m_last_level_time, position = last->m_object_params.m_position;
	}
};
#endif

// ---- those who fight ----
class CCoverPoint;
struct Fmatrix;
class CDangerLocation;
class CCustomMonster : public CEntityAlive
{
public:
	CMemoryManager* m_memory = nullptr;
	CMemoryManager& memory() const { return *m_memory; }
	CMemoryManager* memoryPtr() const { return m_memory; }
};
class CBaseMonster : public CCustomMonster { public: bool hides = false; bool can_be_seen() const { return !hides; } };
struct RigSounds { u32 count = 0; u32 active_sound_count(bool) const { return count; } };
class CAI_Stalker : public CCustomMonster
{
public:
	struct Agents* squad = nullptr;
	bool hurt = false;
	RigSounds sounds;
	bool wounded(void* = nullptr) const { return hurt; }
	Agents& agent_manager() const { return *squad; }
	RigSounds& sound() { return sounds; }
	void on_cover_blocked(const CCoverPoint* = nullptr);
	void on_danger_location_add(const Fvector& place, float radius);
	void on_danger_location_remove(const Fvector& place, float radius);
	template <class Place> void on_danger_location_add(const Place& place) { on_danger_location_add(place.position(), place.m_radius); }
	template <class Place> void on_danger_location_remove(const Place& place) { on_danger_location_remove(place.position(), place.m_radius); }
};

#ifndef XR_USE_RUST
// Plans in which there is always exactly one thing to do, which leads on to the next. Searches have their own rig.
template <class T>
struct CPropertyEvaluator
{
	typedef bool _value_type;
	T* m_object;
	CPropertyEvaluator(T* object = nullptr, LPCSTR = "") : m_object(object) {}
	virtual ~CPropertyEvaluator() {}
	virtual bool evaluate() = 0;
};
template <class T>
struct CPropertyEvaluatorConst : CPropertyEvaluator<T>
{
	bool value;
	CPropertyEvaluatorConst(bool v, LPCSTR) : value(v) {}
	bool evaluate() override { return value; }
};
template <class T> struct CPropertyEvaluatorMember;
template <class T>
struct CActionBase
{
	T* m_object;
	std::vector<std::pair<u32, bool>> needs;
	CActionBase(T* object, LPCSTR = "") : m_object(object) {}
	virtual ~CActionBase() {}
	virtual void initialize() {}
	virtual void execute() {}
	virtual void finalize() {}
};
struct CWorldProperty { CWorldProperty(u32, bool) {} };
struct CWorldState { void clear() {} void add_condition(CWorldProperty) {} };
template <class T>
class CActionPlanner
{
	T* m_object = nullptr;
	CActionBase<T>* doing = nullptr;
	std::map<u32, CPropertyEvaluator<T>*> evaluators;
	std::map<u32, CActionBase<T>*> operators;
	bool is_possible(const CActionBase<T>& action)
	{
		for (auto& need : action.needs)
			if (evaluators.at(need.first)->evaluate() != need.second)
				return false;
		return true;
	}
public:
	virtual ~CActionPlanner() {}
	T& object() { return *m_object; }
	virtual void setup(T* object) { m_object = object; }
	void clear() {}
	void set_target_state(const CWorldState&) {}
	void add_evaluator(u32 id, CPropertyEvaluator<T>* evaluator) { evaluators[id] = evaluator; }
	void add_operator(u32 id, CActionBase<T>* action) { operators[id] = action; }
	void update()
	{
		CActionBase<T>* next = nullptr;
		for (auto& one : operators)
			if (is_possible(*one.second))
			{
				if (next)
					std::abort();
				next = one.second;
			}
		if (doing != next)
		{
			if (doing)
				doing->finalize();
			doing = next;
			doing->initialize();
		}
		doing->execute();
	}
};
namespace xr_rs_evaluators
{
	enum { Group };
	template <class Action>
	struct Lists
	{
		Action* action;
		void condition(u32 id, bool value) const { action->needs.push_back({id, value}); }
		void effect(u32, bool) const {}
	};
	template <class Action, class Fill> void rules(int, u32, Action* action, const Fill& fill) { fill(Lists<Action>{action}); }
}
#endif

// ---- the engine's estimates, scripts and the level ----
struct RigNonAlife
{
	const CObject *the_member = nullptr, *the_enemy = nullptr;
	int item = 0, their_item = 0;
	const CObject*& member() { return the_member; }
	const CEntityAlive*& enemy() { return (const CEntityAlive*&)the_enemy; }
	int& member_item() { return item; }
	int& enemy_item() { return their_item; }
};
enum class XrRsRating { VictoryProbability, Expediency };
struct CEF_Storage;
struct RigEstimate
{
	CEF_Storage* storage;
	float ffGetValue();
	u32 dwfGetDiscreteValue();
};
struct CEF_Storage
{
	RigNonAlife now;
	RigEstimate all{this};
	RigEstimate *m_pfVictoryProbability = &all, *m_pfExpediency = &all;
	float rate(XrRsRating) { return all.ffGetValue(); }
	u32 step(XrRsRating, u32) { return all.dwfGetDiscreteValue(); }
	RigNonAlife& non_alife() { return now; }
};
struct RigScriptError {};
bool script_answer(LPCSTR name, const CScriptGameObject* who, const CScriptGameObject* whom);
namespace luabind
{
	template <class T> struct functor
	{
		LPCSTR name;
		void operator()(CScriptGameObject* who, CScriptGameObject* whom) { script_answer(name, who, whom); }
	};
}
struct RigScripts
{
	bool is_there = true;
	template <class T> bool functor(LPCSTR name, T& f) { f.name = name; return is_there; }
};
struct RigLevelGraph { bool valid_vertex_id(u32 v) const { return v < 95; } };
struct CAI_Space
{
	RigScripts scripts;
	CEF_Storage storage;
	RigLevelGraph graph;
	RigScripts& script_engine() { return scripts; }
	CEF_Storage& ef_storage() { return storage; }
	RigLevelGraph& level_graph() { return graph; }
	RigLevelGraph* get_level_graph() { return &graph; }
};
CAI_Space& ai();
struct CLevel
{
	struct { std::map<u16, CObject*> all; CObject* net_Find(u16 id) const { auto i = all.find(id); return i == all.end() ? nullptr : i->second; } } Objects;
};
CLevel& Level();
struct RigVectors // object_broker.h
{
};
template <class T> void delete_data(xr_vector<T*>& list) { for (T*& i : list) xr_delete(i); list.clear(); }
struct XrRsObjects;
#include "danger_object.h"
