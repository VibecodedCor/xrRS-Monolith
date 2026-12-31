// Test-rig stand-in for what smart covers include: a stalker with a gun, eyes and animations, covers
// with loopholes made up by the rig, and the shortest routes between them. What is done is written down.
#pragma once
#include "common.h"

struct RigTimer { void Begin() {} void End() {} };
struct RigStatistic { RigTimer AI_Path; };
struct RigBigDevice : RigDevice { RigStatistic numbers, *Statistic = &numbers; };
extern RigBigDevice TheDevice;
#define Device TheDevice

template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_quaternion.h"
#include "_plane.h"
#pragma pack(pop)
#define PI_MUL_4 12.566370614359172953850573533118f
#pragma pack(push, 1) // as in vector.h
#include "_sphere.h"
#pragma pack(pop)
#include <alloca.h>
#define _alloca alloca
#define xr_stdcall
#define SAMPLE_SPF (1.f / 30.f)
#define DECLARE_SCRIPT_REGISTER_FUNCTION
#define R_ASSERT3(e, m, n) R_ASSERT(e)
typedef void* LPVOID;
inline bool operator!=(const shared_str& a, const shared_str& b) { return !(a == b); }
inline bool operator==(const shared_str& a, LPCSTR b) { return a == shared_str(b); }
template <class T> struct buffer_vector : xr_vector<T>
{
	template <class I> buffer_vector(void*, size_t, I b, I e) : xr_vector<T>(b, e) {}
};
#define xr_strcat(to, from) strcat(to, from)
typedef char string256[256];
#include "scripts.h"
#ifndef XR_USE_RUST
#define XR_RS_STEER(kind, original, rust) (original)
#endif
struct SRotation { float yaw = 0, pitch = 0, roll = 0; };
namespace ALife { typedef u16 _OBJECT_ID; }
namespace MonsterSpace { enum EPathType { eNoSuchPath }; } // declared, but never there
#include "ai_monster_space.h"
#include "object_handler_space.h"
#include "stalker_decision_space.h"
#include "sight_manager_space.h"
#include "movement_manager_space.h"
#include "detail_path_manager_space.h"
#include "debug_make_final.hpp"
using namespace MonsterSpace;
#include "ai_stalker_space.h"

void note(LPCSTR what, const Fvector& v);
void note(LPCSTR what, float v);
template <class T, class = std::enable_if_t<std::is_integral_v<T> || std::is_enum_v<T>>> 
void note(LPCSTR what, T v) { strchr(what, '%') ? note(what, v, 0) : note("%s %lld", what, (long long)v); } // not as a float

// ---- animations ----
struct MotionID
{
	u32 id = 0;
	bool operator==(const MotionID& m) const { return id == m.id; }
};
struct CBlend { MotionID motionID; float timeCurrent = 0, timeTotal = 1, speed = 1; };
struct motion_marks
{
	float at;
	bool is_mark_between(float const& a, float const& b) const { note("marks from", a); note("marks to", b); return a <= at && at < b; }
};
template <class T> using motion_list = xr_vector<T>;
struct CMotionDef { float speed = 1; xr_vector<motion_marks> marks; float Speed() const { return speed; } };
struct IKinematicsAnimated
{
	std::map<u32, CMotionDef> all;
	virtual ~IKinematicsAnimated() {}
	MotionID ID_Cycle(LPCSTR name);
	MotionID ID_Cycle(const shared_str& name) { return ID_Cycle(*name); }
	CMotionDef* LL_GetMotionDef(const MotionID& m) { return &all[m.id]; }
};

// ---- things ----
class CObject
{
public:
	u32 props = 0;
	CObject* parent = nullptr;
	u16& id = (u16&)props; // the lower half, as in the engine
	virtual ~CObject() {}
	Fmatrix form;
	bool is_alive = true;
	struct { void* model = nullptr; } collidable;
	const Fmatrix& XFORM() const { return form; }
	const Fvector& Position() const { return form.c; }
	bool g_Alive() const { return is_alive; }
	bool getDestroy() const { return false; }
	u16 ID() const { return id; }
	const shared_str& cName() const { static const shared_str name = "somebody"; return name; }
};
class CScriptGameObject;
class CGameObject : public CObject { public: CScriptGameObject* lua_game_object() const; };
class CEntityAlive : public CGameObject {};
enum { INV_SLOT_2 = 2, INV_SLOT_3 = 3 };
class CInventoryItem : public CGameObject
{
public:
	u32 slot = INV_SLOT_3;
	u16 BaseSlot() const { return u16(slot); }
};
class CWeapon : public CInventoryItem
{
public:
	enum { eIdle, eReload = 4 };
	int ammo = 30, size = 30;
	u32 state = 0;
	float left = 0;
	int GetAmmoElapsed() const { return ammo; }
	int GetAmmoMagSize() const { return size; }
	u32 GetState() const { return state; }
	float MotionTimeLeft() const { return left; }
};
class CCF_Shape
{
public:
	union shape_data
	{
		Fsphere sphere;
		struct { Fmatrix box, ibox; };
	};
	struct shape_def { int type; shape_data data; };
	xr_vector<shape_def> shapes;
};
class CCoverPoint
{
public:
	Fvector at;
	u32 m_is_smart_cover;
	CCoverPoint(const Fvector& p, u32) : at(p) {}
};
namespace smart_cover
{
	class cover;
	class object : public CGameObject
	{
	public:
		float enter_distance, exit_distance;
		shared_str name;
		const shared_str& cName() const { return name; }
		const object& ai_location() const { return *this; }
		u32 level_vertex_id() const { return 0; }
		float const& enter_min_enemy_distance() const { return enter_distance; }
		float const& exit_min_enemy_distance() const { return exit_distance; }
		bool inside(Fvector const& position) const;
	};
}

// ---- graphs ----
namespace GraphEngineSpace
{
	struct CBaseParameters { CBaseParameters(u32, u32, u32) {} };
	typedef u16 _solver_dist_type;
	typedef u32 _solver_condition_type;
	typedef bool _solver_value_type;
}

// ---- what planners are made of ----
// The engine's own classes. Both programs plan with the Rust, whose planners ../planner compares with those of before.
#define DECLARE_SCRIPT_REGISTER_FUNCTION
#define make_string(...) ""
enum class ECoreParams { dbgact };
struct NET_Packet { void w_u32(u32) {} void w(const void*, size_t) {} };
struct IReader { u32 r_u32() { return 0; } void r(void*, size_t) {} };
class CAI_Stalker;
class CScriptGameObject
{
public:
	CGameObject* who;
	CGameObject& object() const { return *who; }
};
// A script that may choose what he does
template <class T> struct CScriptCallbackEx
{
	bool is_set = false;
	explicit operator bool() const { return is_set; }
	bool operator!() const { return !is_set; }
	void operator()(CScriptGameObject* who) const;
};
struct SHit
{
	CObject* who;
	float power;
	Fvector dir;
	u16 boneID;
	float damage() const { return power; }
	const Fvector& direction() const { return dir; }
};
namespace GameObject { enum ECallbackType { eHit }; }
#ifndef XR_USE_RUST
#include "action_base.h"
#include "action_planner_script.h"
#include "action_planner_action.h"
#include "property_evaluator_const.h"
#include "property_evaluator_member.h"
#include "wrapper_abstract.h"
// The two classes below his actions
class CStalkerActionCombatBase : public CWrapperAbstract2<CAI_Stalker, CActionBase>
{
	typedef CWrapperAbstract2<CAI_Stalker, CActionBase> inherited;
public:
	CStalkerActionCombatBase(CAI_Stalker* object, LPCSTR name) : inherited((CScriptGameObject*)nullptr, name) { m_object = object; }
	void initialize() override;
	void finalize() override;
};
#endif

// ---- eyes ----
// Where he looks is written down whenever he turns
#ifdef XR_USE_RUST
class CCustomMonster;
enum ESoundTypes : u32 {};
#include "xr_rs_looks.h"
#include "sight_action.h"
#include "xr_rs_stalker_himself.h"
#include "danger_object.h"
template <class T> IC MemorySpace::CMemoryObject<T>::CMemoryObject() { m_squad_mask.one(); m_object = 0; }
struct CSightManager
{
	enum animation_frame_type { animation_frame_start = 1, animation_frame_end };
	enum aiming_type { aiming_weapon = 1, aiming_head };
	xr_rs_looks* m_rust = xr_rs_looks_new();
	void setup(const CSightAction& a) { xr_rs_looks_set(m_rust, &a); }
	void tell() const
	{
		using namespace SightManager;
		CSightAction now;
		xr_rs_looks_current(m_rust, &now);
		const bool shoots = now.m_sight_type == eSightTypeFireObject;
		note("looks: kind %d, thing %d, %d %d", shoots ? eSightTypeObject : now.m_sight_type, now.m_object_to_look ? now.m_object_to_look->id : -1,
			now.m_torso_look, shoots || now.m_path);
		note("looks at", now.m_vector3d);
	}
#else
struct CSightAction
{
	u32 type;
	Fvector where = {};
	const CGameObject* thing = nullptr;
	int torso, more;
	bool reached = false;
	CSightAction(u32 t, bool a = false, bool b = false) : type(t), torso(a), more(b) {}
	CSightAction(u32 t, const Fvector& w, bool a) : type(t), where(w), torso(a), more(0) {}
	CSightAction(const CGameObject* o, bool a, bool b) : type(SightManager::eSightTypeObject), thing(o), torso(a), more(b) {}
	bool target_reached() const { return reached; }
};
struct CSightManager
{
	enum animation_frame_type { animation_frame_start = 1, animation_frame_end };
	enum aiming_type { aiming_weapon = 1, aiming_head };
	CSightAction now = CSightAction(0);
	void setup(const CSightAction& a);
	void tell() const;
	const CSightAction& current_action() const { return now; }
	bool target_reached() const { return now.target_reached(); }
#endif
	void update() { note("eyes: update"); tell(); }
	void Exec_Look(float) { note("eyes: turn"); }
	void enable(bool v) { note("eyes: enabled %d", v); }
	void bone_aiming(const shared_str& a, int b, int c) { note("aims with %s %d %d", *a, b, c); }
	void bone_aiming() { note("aims with nothing"); }
};
struct RigAnimations
{
	CBlend playing;
	bool is_playing = false, is_new = false;
	std::function<MotionID(bool&)> selector;
	std::function<void()> ended;
	typedef std::function<MotionID(bool&)> Selector;
	RigAnimations& global() { return *this; }
	CBlend* blend() { return is_playing ? &playing : nullptr; }
	void target_matrix(const Fvector& p, const Fvector& d) { note("stands at", p); note("stands towards", d); }
	void target_matrix() { note("stands anywhere"); }
	void global_selector(const std::function<MotionID(bool&)>& f) { note("selector %d", !!f); selector = f; is_new = true; }
	void global_callback(const std::function<void()>& f) { note("callback %d", !!f); ended = f; }
	MotionID assign_global_animation(bool& v) { v = false; note("an animation of his own"); return {}; }
	void update() { note("animations: update"); }
	void remove_bone_callbacks() { note("bones: none"); }
	void assign_bone_callbacks() { note("bones: all"); }
	void clear_script_animations() { note("no animations of scripts"); }
	void assign_bone_blend_callbacks(bool v) { note("bones: blend %d", v); }
};
struct CStalkerAnimationManager : RigAnimations
{
	struct AnimationSelector : std::function<MotionID(bool&)>
	{
		AnimationSelector() {}
		template <class T, class F> AnimationSelector(T* o, F f) : std::function<MotionID(bool&)>([o, f](bool& v) { return (o->*f)(v); }) {}
	};
	struct AnimationCallback : std::function<void()>
	{
		AnimationCallback() {}
		template <class T, class F> AnimationCallback(T* o, F f) : std::function<void()>([o, f] { (o->*f)(); }) {}
	};
};

// ---- the stalker ----
struct RigKnown // what he knows of somebody, for _known.h
{
	struct Moment { u32 time, previous; Fvector place; u32 vertex; Fvector own; u32 own_vertex; };
	const CEntityAlive* who;
	bool seen, visible, hit;
	Moment as_seen, as_hit;
};
#ifdef XR_USE_RUST
#define CMemoryInfo RigMemoryInfo // the engine's is there too
#endif
namespace MemorySpace
{
	struct CMemoryInfo { u32 m_visual_info = 0, m_sound_info = 0, m_hit_info = 0; struct { Fvector m_position = {}; } m_object_params; };
}
class stalker_movement_manager_smart_cover;
struct RigMemory
{
	std::map<const CObject*, MemorySpace::CMemoryInfo> all;
	const CEntityAlive* the_enemy = nullptr;
	bool sees = false, is_alive = true;
	RigMemory& enemy() { return *this; }
	RigMemory& visual() { return *this; }
	const CEntityAlive* selected() const { return the_enemy; }
	bool visible_now(const CObject*) const { return sees; }
	MemorySpace::CMemoryInfo memory(const CObject* o) // the dead remember nothing
	{
		const auto& i = all[o];
		return is_alive && (i.m_visual_info | i.m_sound_info | i.m_hit_info) ? i : MemorySpace::CMemoryInfo();
	}
	Fvector memory_position(const CObject* o) { return memory(o).m_object_params.m_position; }
};
struct CObjectHandler { bool hands_ready = false; bool goal_reached() const { return hands_ready; } };
class CAI_Stalker : public CEntityAlive, public CObjectHandler
{
public:
	stalker_movement_manager_smart_cover* moves = nullptr;
	CSightManager eyes;
	CStalkerAnimationManager animations;
	IKinematicsAnimated skeleton;
	RigMemory memories;
#ifdef XR_USE_RUST
	CNpcMind* mind = nullptr;
	xr_rs_stalker_squad* squad = nullptr;
#endif
	CWeapon gun;
	CInventoryItem* active = nullptr;
	CInventoryItem* m_best_item_to_kill = nullptr;
	struct Fight { CInventoryItem* weapon; };
	Fight fight() const { return {m_best_item_to_kill}; }
	std::vector<int> group;
	bool has_gun = true, is_ready = true, has_sense = true;
	stalker_movement_manager_smart_cover& movement() const { return *moves; }
	CSightManager& sight() { return eyes; }
	CStalkerAnimationManager& animation() { return animations; }
	IKinematicsAnimated* Visual() { return &skeleton; }
	RigMemory& memory() const { return const_cast<RigMemory&>(memories); }
	CAI_Stalker& inventory() { return *this; }
	CInventoryItem* ActiveItem() { return active; }
	CInventoryItem* best_weapon() { return has_gun ? &gun : nullptr; }
	void set_goal(u32 goal, CInventoryItem* item, u32 a = 0, u32 b = 0) { note("hands do %d with %d (%d %d)", goal, item != nullptr, a, b); }
	bool ready_to_kill() const { return is_ready; }
	bool fire_make_sense() const { note("thinks about firing"); return has_sense; }
	CAI_Stalker& agent_manager() { return *this; }
	CAI_Stalker& enemy() { return *this; }
	const std::vector<int>& enemies() const { return group; }
	u32 enemy_count() const { return group.size(); }
	// ---- for his actions ----
	CAI_Stalker& brain() { return *this; }
	CAI_Stalker& sound() { return *this; }
	void affect_cover(bool v) { note("his cover counts %d", v); }
	void remove_active_sounds(u32 mask) { note("silent %x", mask); }
	void set_sound_mask(u32 mask) { note("may say %x", mask); }
	struct HitCallback : std::function<bool(SHit const*)>
	{
		HitCallback() {}
		template <class T, class F> HitCallback(T* o, F f) { bind(o, f); }
		template <class T, class F> void bind(T* o, F f) { *(std::function<bool(SHit const*)>*)this = [o, f](SHit const* hit) { return (o->*f)(hit); }; }
	} on_hit;
	void hit_callback(const HitCallback& f) { note("hears of hits %d", !!f); on_hit = f; }
	struct Teller
	{
		void operator()(CScriptGameObject* a, float power, const Fvector& dir, CScriptGameObject* b, u16 bone) const
		{
			note("%d hit by %d at %d", a->who->id, b->who->id, bone);
			note("with", power);
			note("from", dir);
		}
	};
	Teller callback(GameObject::ECallbackType) const { return {}; }
	CAI_Stalker* character_physics_support() { return this; }
	void set_use_hit_anims(bool v) { note("hits move him %d", v); }
	CAI_Stalker& ai_location() { return *this; }
	u32 level_vertex_id() const { return 1; }
};

// ---- walking, without smart covers ----
class CPHMovementControl;
struct CRestrictedObject;
#ifdef XR_USE_RUST
#include "xr_rs_stalker_moves.h"
#include "xr_rs_journey.h"
#include "xr_rs_smooth_way.h"
#endif
#include "stalker_movement_params.h"
struct CMovementManager
{
	MonsterSpace::SBoneRotation m_head = {{}, {}, 1}, m_body;
	u32 cell = 0;
	void set_level_dest_vertex(u32 v) { note("walks to cell %u", v); cell = v; }
	u32 level_dest_vertex_id() const { return cell; }
};
class stalker_movement_manager_obstacles : public CMovementManager
{
public:
	typedef MonsterSpace::EBodyState EBodyState;
	CAI_Stalker* who;
#ifdef XR_USE_RUST // they belong to Rust
	xr_rs_stalker_moves* moves = xr_rs_stalker_moves_new();
	const xr_rs_stalker_moves* rust() const { return moves; }
	stalker_movement_params &m_current = *xr_rs_stalker_moves_now(moves), &m_target = *xr_rs_stalker_moves_wanted(moves);
	void go_on() { update(m_current); }
	SJourney* journey = xr_rs_journey_new();
	SSmoothWay* way = xr_rs_way_new();
	const SJourney* on_the_way() // where he is, as Rust has it
	{
		const Fvector from = {0, 0, 0}, to = {distance, 0, 0};
		xr_rs_way_go_straight(way, &from, &to);
		xr_rs_way_passes(way);
		way->at = 0;
		way->is_actual = is_detail_actual;
		journey->smooth = way;
		(bool&)journey->is_actual = is_actual;
		(u32&)journey->state = has_arrived ? eJourneyIsOver : eJourneyIsOnThePath;
		return journey;
	}
#else
	stalker_movement_params m_current, m_target;
#endif
	bool has_arrived = false, is_actual = false, is_detail_actual = false, is_free = true, is_place_free = true;
	float distance = 0;
	stalker_movement_manager_obstacles(CAI_Stalker* o) : who(o) {}
	virtual ~stalker_movement_manager_obstacles() {}
	virtual void reinit() {}
	virtual void update(u32) { note("walks on"); }
	void update(const stalker_movement_params& p);
	virtual void on_frame(CPHMovementControl*, Fvector&) {}
	virtual void remove_links(CObject*) {}
	CAI_Stalker& object() const { return *who; }
	const stalker_movement_params& current_params() const { return m_current; }
	const stalker_movement_params& target_params() const { return m_target; }
	EBodyState const& target_body_state() const { return m_target.m_body_state; }
	void set_movement_type(EMovementType t) { m_target.m_movement_type = t; }
	bool accessible(u32) const { note("is the cell free"); return is_free; }
	bool accessible(const Fvector&) const { note("is the place free"); return is_place_free; }
	bool settle(u32& cell, Fvector& place) const { cell += 1000; place.x += 1; return true; }
	bool path_completed() const { return has_arrived; }
	bool actual() const { return is_actual; }
	struct Detail
	{
		const stalker_movement_manager_obstacles* m;
		bool actual() const { return m->is_detail_actual; }
		float distance_to_target() const { return m->distance; }
		void make_inactual() {}
	};
	Detail detail() const { return {this}; }
	Detail level_path() const { return {this}; }
};
namespace collide { struct rq_results {}; struct rq_result; }

// ---- the world ----
// Flat, with cells of a metre around the middle
struct xr_rs_nav_level;
struct CLevelGraph
{
	static const int half = 64, row = 2 * half + 1;
	static int cell(float v) { return int(floorf(v + float(half) + .5f)); }
	bool valid_vertex_position(const Fvector& p) const { return _abs(p.x) <= half + .5f && _abs(p.z) <= half + .5f && cell(p.x) < row && cell(p.z) < row; }
	u32 vertex_id(const Fvector& p) const { return valid_vertex_position(p) ? u32(cell(p.x) * row + cell(p.z)) : u32(-1); }
	u32 vertex(u32, const Fvector& p) const { return vertex_id(p); }
	bool valid_vertex_id(u32 v) const { return v < u32(row * row); }
	Fvector vertex_position(u32 v) const { return Fvector().set(float(int(v) / row - half), 0, float(int(v) % row - half)); }
	float vertex_plane_y(u32, float, float) const { return 0; }
	const xr_rs_nav_level& rust_view() const;
};
struct CAI_Space
{
	std::map<std::string, smart_cover::cover*> covers;
	float cost = 0;
	CAI_Space& cover_manager() { return *this; }
	const smart_cover::cover* smart_cover(const shared_str& id) const { return covers.at(*id); }
	const CLevelGraph& level_graph() const { static const CLevelGraph graph; return graph; }
	CAI_Space& graph_engine() { return *this; }
	float string_path_cost() const { return cost; }
	template <class G> bool search(const G& graph, const shared_str& from, const shared_str& to, xr_vector<shared_str>* path, const GraphEngineSpace::CBaseParameters&)
	{
		return rig_search(graph, from, to, path, cost);
	}
	CAI_Space& script_engine() { return *this; }
	template <class F> bool functor(LPCSTR name, F& f) { f.name = name; return true; }
	std::map<std::string, luabind::object> tables;
	bool function_object(LPCSTR name, luabind::object& o, int) { o = tables.at(name); return true; }
};
CAI_Space& ai();
inline CScriptGameObject* CGameObject::lua_game_object() const
{
	static std::map<const CGameObject*, CScriptGameObject> all;
	return &(all[this] = {const_cast<CGameObject*>(this)});
}
#ifndef XR_USE_RUST
inline void CStalkerActionCombatBase::initialize()
{
	inherited::initialize();
	object().animation().clear_script_animations();
	object().brain().affect_cover(false);
	object().sound().remove_active_sounds(StalkerSpace::eStalkerSoundMaskNoHumming);
}
inline void CStalkerActionCombatBase::finalize()
{
	inherited::finalize();
	object().animation().clear_script_animations();
	if (object().g_Alive())
		object().sound().set_sound_mask(0);
}
#endif
