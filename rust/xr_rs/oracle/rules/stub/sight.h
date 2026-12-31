// Test-rig stand-in for what looking and aiming include: a stalker, whom he looks at, a skeleton that
// is one chain of bones, and answers made up by the rig. What is done is written down.
#pragma once
#include "common.h"

#define PI_DIV_4 0.7853981633974483096156608458199f
#define PI_DIV_8 0.3926990816987241548078304229099f
#define PI_DIV_6 0.5235987755982988730771072305466f
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_quaternion.h"
#include "_plane.h"
#include "_fbox2.h"
#pragma pack(pop)
#include "_angles_excerpt.h"
#include "_rotation_excerpt.h"
#include "_openness.h"
extern Fmatrix Fidentity;

#define START_PROFILE(...) {
#define STOP_PROFILE }
#define PROF_CAT(x) 0
#define PROF_EVENT(...)
#define STATIC_CHECK(...)
#define _BCL
#define HOLDERCUSTOM_NEW
#define BI_NONE u16(-1)
#define PKinematics(v) ((v)->dcast_PKinematics())
typedef void* LPVOID;
template <class T> void delete_data(T& all) { for (auto& p : all) xr_delete(p.second); all.clear(); }
namespace xray { class noncopyable {}; }
enum class ECoreParams { dbgbullet };
struct SRotation
{
	float yaw, pitch, roll;
	SRotation() { yaw = pitch = roll = 0; }
};
#include "ai_monster_space.h"
#include "object_handler_space.h"
#include "stalker_decision_space.h"
#include "ai_stalker_space.h"
using namespace MonsterSpace;

// ---- bones ----
struct CBoneInstance;
typedef void (*BoneCallback)(CBoneInstance*);
enum { bctCustom = 1 };
#include "_motion_defs.h"
struct CBoneInstance
{
	Fmatrix mTransform;
	BoneCallback f = nullptr;
	void* param = nullptr;
	BoneCallback callback() const { return f; }
	void* callback_param() const { return param; }
	void set_callback(u32, BoneCallback _f, void* p) { f = _f; param = p; }
};
struct MotionID { u32 id; };
struct CBlend { MotionID motionID; float timeCurrent, timeTotal; u32 channel; };
struct CBoneData { u16 parent; u16 GetParentID() const { return parent; } };
LPCSTR const bone_names[] = {"root", "spin", "shoulder", "bip01_head", "hand", "weapon_bone0", "weapon_bone2"};
enum { BoneCount = 7 };
struct IKinematics
{
	CBoneInstance bones[BoneCount];
	Fmatrix local[BoneCount];
	int whose = -1;
	u16 parents[BoneCount] = {BI_NONE, 0, 1, 2, 2, 4, 4};
	u16 LL_BoneID(LPCSTR name) const { for (u16 i = 0; i < BoneCount; ++i) if (!strcmp(name, bone_names[i])) return i; rig_fail(name); }
	u16 LL_GetBoneRoot() const { return 0; }
	CBoneInstance& LL_GetBoneInstance(u16 i) { return bones[i]; }
	CBoneData LL_GetData(u16 i) const { return {parents[i]}; }
	void Bone_GetAnimPos(Fmatrix& out, u16 bone, u32, bool)
	{
		if (parents[bone] == BI_NONE)
			bones[bone].mTransform = local[bone];
		else
		{
			Fmatrix parent;
			Bone_GetAnimPos(parent, parents[bone], 0, false);
			bones[bone].mTransform.mul_43(parent, local[bone]);
		}
		if (bones[bone].f)
			bones[bone].f(&bones[bone]);
		out = bones[bone].mTransform;
	}
	void LL_GetBoneWorldPosition(u16 bone, const Fmatrix& start, Fvector& p) const { start.transform_tiny(p, local[bone].c); }
	void CalculateBBox(BOOL) { note("measured %d", whose); }
};
struct IKinematicsAnimated
{
	CBlend blend{};
	MotionID LL_MotionID(LPCSTR) { return {1}; }
	u32 LL_PartBlendsCount(u32) { return 1; }
	CBlend* LL_PartBlend(u32, u32) { return &blend; }
	template <class... A> CBlend* LL_PlayCycle(A...) { return &blend; }
	void LL_CloseCycle(u32, u32) {}
};
struct IRenderVisual
{
	IKinematics skeleton;
	IKinematicsAnimated animated;
	IKinematics* dcast_PKinematics() { return &skeleton; }
	IKinematicsAnimated* dcast_PKinematicsAnimated() { return &animated; }
};
struct animation_movement_controller
{
	Fmatrix start;
	bool blends;
	const Fmatrix& start_transform() const { return start; }
	bool IsBlending() const { return blends; }
};

// ---- things and people ----
class CActor;
class CAI_Stalker;
class CEntityAlive;
class CObject
{
public:
	struct SavedPosition { u32 dwTime; Fvector vPosition; };
	u32 props = 0;
	CObject* parent = nullptr;
	u16& id = (u16&)props; // the lower half, as in the engine
	Fmatrix form;
	Fvector middle; // above the position
	struct // as svector
	{
		SavedPosition all[4];
		u32 count = 0;
		u32 size() const { return count; }
		void clear() { count = 0; }
		SavedPosition& operator[](u32 i) { return all[i]; }
		const SavedPosition& operator[](u32 i) const { return all[i]; }
		SavedPosition& back() { return all[count - 1]; }
		void push_back(const SavedPosition& one)
		{
			if (count == 4)
				std::copy(all + 1, all + 4, all), --count;
			all[count++] = one;
		}
	} moments;
	mutable IRenderVisual visual;
	virtual ~CObject() {}
	u16 ID() const { return id; }
	Fmatrix& XFORM() const { return const_cast<Fmatrix&>(form); }
	const Fvector& Position() const { return form.c; }
	void Center(Fvector& c) const { form.transform_tiny(c, middle); }
	u32 ps_Size() const { return moments.size(); }
	SavedPosition ps_Element(u32 i) const;
	IRenderVisual* Visual() const { return &visual; }
};
class CGameObject : public CObject
{
public:
	shared_str section = "stalker";
	bool aims_at_center = false;
	animation_movement_controller controller{}, *moved_by = nullptr;
	const shared_str& cNameSect() const { return section; }
	const shared_str& cName() const { return section; }
	bool use_center_to_aim() const { return aims_at_center; }
	animation_movement_controller* animation_movement() const { return moved_by; }
	bool animation_movement_controlled() const { return moved_by != nullptr; }
	virtual CActor* cast_actor() { return nullptr; }
	virtual CAI_Stalker* cast_stalker() { return nullptr; }
	virtual CEntityAlive* cast_entity() { return nullptr; }
};
struct CScriptGameObject;
class CInventoryItem
{
public:
	u32 kind = 6;
	virtual ~CInventoryItem() {}
	const CInventoryItem& object() const { return *this; }
	u32 ef_weapon_type() const { return kind; }
	void modify_holder_params(float& range, float& fov) const { range *= 1.5f; fov *= .5f; }
};
typedef CInventoryItem* PIItem;
struct CHudItem {};
class CWeapon : public CInventoryItem
{
public:
	shared_str section = "gun";
	Fvector fire_point, fire_way;
	u32 slot = 1;
	const shared_str& cNameSect() const { return section; }
	const Fvector& get_LastFP() const { return fire_point; }
	const Fvector& get_LastFD() const { return fire_way; }
	u32 animation_slot() const { return slot; }
};
class CMissile : public CInventoryItem {};
struct CInventory { PIItem item = nullptr; PIItem ActiveItem() const { return item; } };
class CEntityAlive : public CGameObject
{
public:
	bool is_alive = true;
	BOOL g_Alive() const { return is_alive; }
	CEntityAlive* cast_entity() override { return this; }
};
struct CCameraBase { Fvector vPosition; const Fvector& Position() const { return vPosition; } };
class CActor : public CEntityAlive
{
public:
	bool is_first_eye = false;
	CCameraBase camera;
	CActor* cast_actor() override { return this; }
	bool HUDview() const { return is_first_eye; }
	CCameraBase* cam_Active() { return &camera; }
	CCameraBase* cam_FirstEye() { return &camera; }
};

// ---- the level ----
namespace collide
{
	struct rq_result { CObject* O; float range; int element; };
	struct rq_results { void r_clear() {} };
	enum { rqtBoth = 3 };
}
namespace CDB { enum { OPT_CULL = 1 }; }
struct RigSpace { void RayQuery(collide::rq_results&, collide::ray_defs&, BOOL (*)(collide::rq_result&, LPVOID), LPVOID, void*, CObject*); };
struct CLevel { RigSpace ObjectSpace; int server_ahead; int timeServer_Delta() const { return server_ahead; } };
CLevel& Level();
inline CObject::SavedPosition CObject::ps_Element(u32 i) const { return {moments[i].dwTime + Level().timeServer_Delta(), moments[i].vPosition}; }
#pragma pack(push, 1) // as in xrLevel.h
namespace LevelGraph
{
	class CVertex
	{
	public:
		u8 links[13];
		u16 high, low, plane;
		u32 xz;
		u16 y;
		u32 link(u32 i) const { u32 all; memcpy(&all, links + i * 26 / 8, 4); return all >> i * 26 % 8 & (1 << 26) - 1; }
		void link(u32 i, u32 to)
		{
			u32 all;
			memcpy(&all, links + i * 26 / 8, 4);
			all = all & ~((1 << 26) - 1 << i * 26 % 8) | to << i * 26 % 8;
			memcpy(links + i * 26 / 8, &all, 4);
		}
		float openness(u32 i) const { return float(high >> i * 4 & 15) / 15.f; }
	};
	static_assert(sizeof(CVertex) == 25);
	struct CHeader { u32 version, count; float cell_size, factor_y; Fvector min, max; u64 guid[2]; };
}
#pragma pack(pop)
struct xr_rs_nav_level;
class CLevelGraph
{
public:
	typedef LevelGraph::CVertex CVertex;
	typedef u32 const_iterator;
	enum { ROW = 8 }; // cells of 16 metres
	LevelGraph::CHeader header = {13, 8, 16.f, 100.f, {-56, -50, -56}, {56, 50, 56}};
	CVertex all[8] = {};
	void begin(const CVertex*, const_iterator& i, const_iterator& e) const { i = 0; e = 4; }
	u32 value(const CVertex* v, const_iterator i) const { return v->link(i); }
	bool valid_vertex_id(u32 id) const { return id < 8; }
	CVertex* vertex(u32 id) const { return const_cast<CVertex*>(&all[id]); }
	static u32 cell(float x) { return u32(floorf((x + 56.f) / 16.f + .5f)); }
	bool inside(const CVertex* v, const Fvector& p) const
	{
		return p.x >= -64 && p.x <= 64 && p.z >= -64 && p.z <= 64 && cell(p.x) < ROW && cell(p.z) < ROW && cell(p.x) * ROW + cell(p.z) == v->xz;
	}
	float compute_high_square(float angle, float view, const CVertex* v) const
	{
		return compute_square(angle, view, v->openness(0), v->openness(1), v->openness(2), v->openness(3));
	}
	const xr_rs_nav_level& rust_view() const;
	u32 check_position_in_direction(u32 from, const Fvector& start, const Fvector& finish) const;
};
struct CAI_Space { CLevelGraph graph; CLevelGraph& level_graph() { return graph; } const CLevelGraph* get_level_graph() const { return &graph; } };
CAI_Space& ai();

// ---- a stalker ----
class CSightManager;
struct RigPoint { Fvector position; u32 vertex_id, velocity; };
struct RigDetail
{
	xr_vector<RigPoint> points;
	u32 point = 0;
	const xr_vector<RigPoint>& path() const { return points; }
	u32 curr_travel_point_index() const { return point; }
};
#ifdef XR_USE_RUST
struct xr_rs_stalker_moves;
extern "C" xr_rs_stalker_moves* xr_rs_stalker_moves_new();
struct SJourney;
extern "C" SJourney* xr_rs_journey_new();
#endif
struct CStalkerMovement
{
	SBoneRotation m_body, m_head;
	RigDetail the_detail;
	float the_speed = 0;
	EMovementType pace = eMovementTypeStand;
	EBodyState body = eBodyStateStand;
	bool has_arrived = true, is_in_cover = false, is_entering = false; // the cover, if not there yet
	RigDetail& detail() { return the_detail; }
	const RigDetail& detail() const { return the_detail; }
	const xr_vector<RigPoint>& path() const { return the_detail.points; }
	float speed() const { return the_speed; }
	EMovementType movement_type() const { return pace; }
	EBodyState body_state() const { return body; }
	bool path_completed() const { return has_arrived; }
	bool in_smart_cover() const { return is_in_cover; }
#ifdef XR_USE_RUST
	xr_rs_stalker_moves* m_moves = xr_rs_stalker_moves_new();
	const xr_rs_stalker_moves* rust() const { return m_moves; }
	const SBoneRotation& body_orientation() const { return m_body; }
	SJourney* m_journey = xr_rs_journey_new();
	const SJourney* journey() const { return m_journey; }
	void tell_rust() const; // how he stands
#endif
};
#ifdef XR_USE_RUST
#define DECLARE_SCRIPT_REGISTER_FUNCTION
enum ESoundTypes : u32 {};
class CCustomMonster;
class CScriptGameObject;
#include "movement_manager_space.h"
#include "detail_path_manager_space.h"
#include "xr_rs_stalker_himself.h"
#include "stalker_movement_params.h"
#include "danger_object.h"
template <class T> IC MemorySpace::CMemoryObject<T>::CMemoryObject() { m_squad_mask.one(); m_object = 0; }
#endif
struct CStalkerAnimations
{
	xr_vector<int> scripts;
	bool is_global = false, is_due = false, forward = false, backward = false;
	const xr_vector<int>& script_animations() const { return scripts; }
	u32 script_animation_count() const { return u32(scripts.size()); }
	bool global_selector() const { return is_global; }
	bool non_script_need_update() const { return is_due; }
	CStalkerAnimations& global() { return *this; }
	void make_inactual() { note("the whole body's animation is chosen again"); }
	bool forward_blend_callbacks() const { return forward; }
	bool backward_blend_callbacks() const { return backward; }
	void remove_bone_callbacks() {}
	void assign_bone_callbacks() {}
	void assign_bone_blend_callbacks(bool) {}
};
typedef CStalkerAnimations CStalkerAnimationManager;
#ifdef XR_USE_RUST
#define CMemoryInfo RigMemoryInfo // the engine's is there too
#endif
namespace MemorySpace { struct CMemoryInfo { const CObject* m_object; struct { Fvector m_position; } m_object_params; }; }
struct RigMemory
{
	const CEntityAlive* the_enemy = nullptr;
	bool sees = false, sees_right_now = false, remembers = false;
	u32 seen = 0, last_look = 0;
	float threshold = .25f;
	Fvector remembered;
	const CEntityAlive* own = nullptr; // the dead remember nothing
	const RigMemory& enemy() const { return *this; }
	const RigMemory& visual() const { return *this; }
	const CEntityAlive* selected() const { return the_enemy; }
	bool visible_now(const CEntityAlive*) const { return sees; }
	bool visible_right_now(const CEntityAlive*) const { return sees_right_now; }
	u32 visible_object_time_last_seen(const CEntityAlive*) const { return seen; }
	float transparency_threshold() const { return threshold; }
	MemorySpace::CMemoryInfo memory(const CEntityAlive* e) const { MemorySpace::CMemoryInfo i; i.m_object = remembers && own->g_Alive() ? e : nullptr; i.m_object_params.m_position = remembered; return i; }
};
struct RigAction { u32 id = 0; virtual ~RigAction() {} };
template <class T> struct CActionPlannerActionScript : RigAction { u32 current_action_id() const { return id; } };
struct CStalkerPlanner
{
	bool is_ready = true;
	u32 action = 0;
	mutable CActionPlannerActionScript<CAI_Stalker> fight;
	bool initialized() const { return is_ready; }
	u32 current_action_id() const { return action; }
	RigAction& current_action() const { return fight; }
};
struct RigGroup
{
	bool fights = true, is_group = true;
	RigGroup& member() { return *this; }
	bool registered_in_combat(const CAI_Stalker*) const { return fights; }
	bool group_behaviour() const { return is_group; }
};
struct RigShake { bool active = false; bool IsActive() const { return active; } };
struct CObjectHandler { u32 hands = 0; const CObjectHandler& planner() const { return *this; } u32 current_action_state_id() const { return hands; } u32 object_act() const { return hands; } };
class CCustomMonster : public CEntityAlive
{
public:
	Fmatrix eye_matrix;
	float eye_range = 100, eye_fov = 120;
	void update_range_fov(float& range, float& fov, float r, float f) { range = r; fov = f; }
	void vfNormalizeSafe(Fvector&);
	static IC bool angle_lerp_bounds(float& a, float b, float c, float d);
	bool is_relation_enemy(const CEntityAlive* e) const { return e->id % 2 != 0; }
	float feel_vision_mtl_transp(CObject*, u32 element) { return float(element) * .1f; }
};
#include "CustomMonster_inline.h"
struct RigLocation { u32 vertex = 0; const LevelGraph::CVertex* level_vertex() const { return &ai().graph.all[vertex]; } u32 level_vertex_id() const { return vertex; } };
#ifdef XR_USE_RUST
#include "_fighter.h"
struct RigKnown // as in the piece "stalker"
{
	struct Moment { u32 time, previous; Fvector place; u32 vertex; Fvector own; u32 own_vertex; };
	const CEntityAlive* who;
	bool seen, visible, hit;
	Moment as_seen, as_hit;
};
#endif
extern float g_aim_predict_time, g_ai_aim_min_speed, g_ai_aim_min_angle, g_ai_aim_max_angle;
class CAI_Stalker : public CCustomMonster, public CObjectHandler
#ifdef XR_USE_RUST
	, public RigFighter
#endif
{
public:
	typedef CCustomMonster inherited;
	CSightManager* the_sight = nullptr;
	CStalkerMovement the_movement;
	CStalkerAnimations the_animation;
	CInventory the_inventory;
	RigMemory the_memory;
	CStalkerPlanner the_brain;
	RigGroup the_group;
	RigShake shakes;
	RigLocation the_place;
	CWeapon* weapon = nullptr;
	shared_str aim_bone;
	bool is_exact = false, is_wounded = false, sees_the_point = true;
	float predict_time = .4f, min_speed = .24f, min_angle = .2f, max_angle = .8f;
	Fvector visible_point, target_of_bone;
	collide::rq_results rq_storage;

#ifdef XR_USE_RUST
	CNpcMind* mind = nullptr;
	void tell_rust(); // whom he knows
	const xr_rs_stalker_fighter* fighter() const { return m_fighter; }
	Fvector& throw_from() { return m_fight.throw_from; }
	Fvector& throw_velocity() { return m_fight.throw_velocity; }
	Fvector& throw_target() { return m_fight.throw_target; }
	bool can_kill_member() { update_can_kill_info(); return m_fight.can_kill_member; }
	bool can_kill_enemy() { update_can_kill_info(); return m_fight.can_kill_enemy; }
	u32 can_kill_entity(const Fvector&, const Fvector&, float&);
#else
	float m_pick_distance = 0, m_fRankImmunity = 1;
	u32 m_pick_frame_id = 0;
	bool m_can_kill_member = false, m_can_kill_enemy = false;
	Fvector m_throw_position, m_throw_velocity, m_throw_target_position;
	Fvector& throw_from() { return m_throw_position; }
	Fvector& throw_velocity() { return m_throw_velocity; }
	Fvector& throw_target() { return m_throw_target_position; }
	bool can_kill_member() { update_can_kill_info(); return m_can_kill_member; }
	bool can_kill_enemy() { update_can_kill_info(); return m_can_kill_enemy; }
	void can_kill_entity(const Fvector&, const Fvector&, float, collide::rq_results&);
	void can_kill_entity_from(const Fvector&, Fvector, float);
#endif

	CAI_Stalker* cast_stalker() override { return this; }
	CObject* held_by = nullptr; // what he rides in
	CObject* Holder() const { return held_by; }
	CSightManager& sight() const { return *the_sight; }
	CStalkerMovement& movement() { return the_movement; }
	const CStalkerMovement& movement() const { return the_movement; }
	CStalkerAnimations& animation() { return the_animation; }
	CInventory& inventory() { return the_inventory; }
	const CInventory& inventory() const { return the_inventory; }
	const RigMemory& memory() const { return the_memory; }
	const CStalkerPlanner& brain() const { return the_brain; }
	RigGroup& agent_manager() const { return const_cast<RigGroup&>(the_group); }
	const RigLocation& ai_location() const { return the_place; }
	CInventoryItem* best_weapon() const { return weapon; }
	const RigShake& weapon_shot_effector() const { return shakes; }
	Fvector weapon_shot_effector_direction(const Fvector& d) const { return Fvector().set(d.z, d.y, d.x); }
	bool sniper_fire_mode() const { return is_exact; }
	bool wounded() const { return is_wounded; }
	const shared_str& aim_bone_id() const { return aim_bone; }
	void aim_target(Fvector& to, const CGameObject*) const { to = target_of_bone; }
	float aim_predict_time() const { return predict_time < 0 ? g_aim_predict_time : predict_time; }
	float aim_min_speed() const { return min_speed < 0 ? g_ai_aim_min_speed : min_speed; }
	float aim_min_angle() const { return min_angle < 0 ? g_ai_aim_min_angle : min_angle; }
	float aim_max_angle() const { return max_angle < 0 ? g_ai_aim_max_angle : max_angle; }
	void feel_vision_get(xr_vector<CObject*>& all);
	Fvector feel_vision_get_vispoint(CObject*) { return visible_point; }
	void update_throw_params() { note("throws"); }

	void g_fireParams(const CHudItem*, Fvector& P, Fvector& D);
	float start_pick_distance() const;
	float pick_distance();
	void update_can_kill_info();
	bool zoom_state() const;
	void update_range_fov(float&, float&, float, float);
	Fvector known_enemy_position(const CEntityAlive*) const;
	bool fire_make_sense();
	void compute_throw_miss(u32);
	bool critical_wound_external_conditions_suitable();
	bool can_cry_enemy_is_wounded() const;
};
extern float g_ai_fire_range_extension, g_ai_fire_max_height_diff, g_ai_fire_min_dist;
extern u32 g_ai_fire_make_sense_interval;
