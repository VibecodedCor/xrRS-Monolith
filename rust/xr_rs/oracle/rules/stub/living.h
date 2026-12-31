// Test-rig stand-in for what CustomMonster.cpp includes: bodies with a few bones, and movement that only says what it is told.
#pragma once
#include <deque>
// Lines of a section that only name something
#define RIG_CONFIG_EXTRA \
	struct Item { shared_str first, second; }; \
	struct Sect { xr_vector<Item> Data; }; \
	typedef xr_vector<Item>::const_iterator SectCIt; \
	mutable std::map<std::string, Sect> lists; \
	Sect& r_section(const shared_str& s) const { return lists[*s]; }
#include "common.h"

#define ECORE_API
#define HOLDERCUSTOM_NEW
#define USE_STALKER_VISION_FOR_MONSTERS
#define PI_MUL_4 12.566370614359172953850573533118f
#define flt_max std::numeric_limits<float>::max()
#define START_PROFILE(...) {
#define STOP_PROFILE }
#define PROF_CAT(x) 0
#define PROF_EVENT(...)
#define BI_NONE u16(-1)
#define make_string(...) ""
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_quaternion.h"
#include "_plane.h"
#pragma pack(pop)
#include "_angles_excerpt.h"
#include "_rotation_excerpt.h"
#pragma pack(push, 1) // as in vector.h
#include "_sphere.h"
#include "_fbox.h"
#pragma pack(pop)
typedef char string16[16];
typedef u64 CLASS_ID;
CLASS_ID TEXT2CLSID(LPCSTR);
template <class T> using xr_deque = std::deque<T>;
void note(LPCSTR what, const Fvector& v);

struct SRotation
{
	float yaw, pitch, roll;
	SRotation() { yaw = pitch = roll = 0; }
};
namespace MonsterSpace { struct SBoneRotation { SRotation current, target; }; }

// ---- bodies ----
struct CBoneInstance { Fmatrix mTransform; };
struct IKinematics
{
	virtual ~IKinematics() {}
	std::vector<CBoneInstance> bones;
	CBoneInstance& LL_GetBoneInstance(u16 i) { return bones[i]; }
	Fmatrix& LL_GetTransform(u16 i) { return bones[i].mTransform; }
	u16 LL_BoneID(const shared_str& name) const { return LL_BoneID(*name); }
	u16 LL_BoneID(LPCSTR name) const { return name[0] == 'h' ? 1 : name[0] == '?' ? BI_NONE : u16(name[0] - '0'); }
};

struct RigVisual;
struct CObject
{
	virtual ~CObject() {}
	u16 id = 0;
	u64 CLS_ID = 0;
	Fmatrix form;
	struct { Fmatrix xform; IKinematics* visual = nullptr; } renderable;
	u16 ID() const { return id; }
	Fmatrix& XFORM() { return form; }
	const Fmatrix& XFORM() const { return form; }
	Fvector& Position() { return form.c; }
	const Fvector& Direction() const { return form.k; }
	IKinematics* Visual() const { return renderable.visual; }
};
struct CLevel { u32 now = 0; u32 timeServer() const { return now; } };
CLevel& Level();
#define NET_Latency 50

struct CSE_Abstract { virtual ~CSE_Abstract() {} u16 ID_Parent = 0xffff; };
struct CSE_ALifeMonsterAbstract : CSE_Abstract { SRotation o_torso; u16 m_tGraphID = 0, m_tNextGraphID = 0; float health = 1; float get_health() const { return health; } };
struct CBlend;
struct RigPart { void reinit() {} void reload(LPCSTR) {} };
struct CEntity : CObject, RigPart
{
	float health = 1;
	bool is_local = true;
	BOOL g_Alive() const { return health > 0; }
	void SetfHealth(float h) { health = h; }
	bool Local() const { return is_local; }
	void UpdateCL() {}
	BOOL net_Spawn(CSE_Abstract*) { return TRUE; }
	void destroy_anim_mov_ctrl() {}
};
struct RigHolder {};
struct CAI_Stalker { RigHolder* holder = nullptr; RigHolder* Holder() const { return holder; } };
struct CEntityAlive : CEntity {};

// ---- monsters ----
u32 any_answer(LPCSTR what, u32 n); // made up, and written down
struct RigVertex { u32 level_id() const { return any_answer("level of the point", 2); } u32 level_vertex_id() const { return 77; } };
struct RigGameGraph { RigVertex v; bool valid_vertex_id(u32 i) const { note("  point %u", i); return any_answer("is there", 2) != 0; } const RigVertex* vertex(u32) const { return &v; } };
struct RigLevelGraph { u32 level_id() const { return 1; } Fvector vertex_position(u32 i) const { return Fvector().set(float(i), 0, 0); } };
struct RigALife { float online_distance() const { return 150; } };
struct CAI_Space
{
	RigGameGraph points;
	RigLevelGraph level;
	RigALife life;
	bool has_life = true;
	RigGameGraph& game_graph() { return points; }
	RigLevelGraph& level_graph() { return level; }
	RigLevelGraph* get_level_graph() { return &level; }
	RigALife* get_alife() { return has_life ? &life : nullptr; }
	RigALife& alife() { return life; }
};
CAI_Space& ai();
struct RigLocation { u32 level_vertex_id() const { return 5; } void game_vertex(u16 i) { note("  is at point %d", i); } };
struct RigRestrictions
{
	bool accessible(u32 i) const { note("  place %u", i); return any_answer("may be there", 2) != 0; }
	u32 accessible_nearest(const Fvector& from, Fvector& to) const { note("  nearest to", from); to = from; to.y += 3; return any_answer("there is one", 3) ? 9 : u32(-1); }
};
struct RigDetail { Fvector direction() const { return Fvector().set(0, 0, 1); } void set_dest_position(const Fvector& p) { note("  goes to", p); } };
struct RigMovement : RigPart
{
	MonsterSpace::SBoneRotation m_body;
	RigDetail path;
	RigRestrictions zones;
	RigDetail& detail() { return path; }
	RigRestrictions& restrictions() { return zones; }
	float speed() const { return 1; }
	void on_frame(int, Fvector& p) { note("  moves", p); }
	bool net_Spawn(CSE_Abstract*) { return true; }
	void set_game_dest_vertex(u16 i) { note("  goes to point %d", i); }
	void set_level_dest_vertex(u32 i) { note("  goes to place %u", i); }
	void enable_movement(bool on) { note("  can move: %d", on); }
};
struct RigPhysics { int movement() const { return 0; } };
struct RigSounds : RigPart { void update(float) {} };
struct RigVisualMemory { struct State { float m_max_view_distance; } state; const State& current_state() const { return state; } };
struct RigMemories { RigVisualMemory seen; RigVisualMemory& visual() { return seen; } void reload(LPCSTR) {} void reinit() {} };
struct RigEnvironment { struct Now { float fog_density, far_plane; } now, *CurrentEnv = &now; };
struct RigPersistent { RigEnvironment env; RigEnvironment& Environment() { return env; } };
RigPersistent& GamePersistent();
struct RigTimer { void Begin() {} void End() {} };
struct RigStatistic { RigTimer AI_Vis_Query; };
struct RigParallel { template <class T> void push_back(T) {} };
struct RigBigDevice : RigDevice { RigStatistic numbers, *Statistic = &numbers; RigParallel seqParallel; };
extern RigBigDevice big_device;
#define Device big_device
struct RigSwitches { bool test(int) const { return false; } };
extern RigSwitches g_mt_config;
enum { mtSoundPlayer, STYPE_VISIBLEFORAI = 1, STYPE_REACTTOSOUND = 2 };
#define xr_make_delegate(...) 0
struct moving_object { moving_object(void*) {} };
struct RigSpatial { struct { u32 type = 0; } spatial; };

struct CScriptEntity { void reinit() {} BOOL net_Spawn(CSE_Abstract*) { return TRUE; } bool bfScriptAnimation() const { return false; } };
#ifdef XR_USE_RUST
#include "xr_rs_living.h"
#include "xr_rs_config.h"
#endif

struct CCustomMonster : CEntityAlive, CScriptEntity
#ifdef XR_USE_RUST
	, SLivingPresent
#endif
{
	typedef CEntityAlive inherited;
	typedef u32 CriticalWoundType;
	typedef std::map<u16, CriticalWoundType> BODY_PART;
#ifdef XR_USE_RUST
	typedef XrRsLivingMoment net_update;
	XrRsMoments NET;
#else
	struct net_update
	{
		u32 dwTimeStamp;
		float o_model;
		SRotation o_torso;
		Fvector p_pos;
		float fHealth;
		net_update() { dwTimeStamp = 0; o_model = 0; p_pos.set(0, 0, 0); fHealth = 0; }
		void lerp(net_update& A, net_update& B, float f);
	};
	xr_deque<net_update> NET;
	net_update NET_Last;
	BOOL NET_WasInterpolating = FALSE, NET_WasExtrapolating = FALSE;
	u32 m_client_update_delta = 0, m_last_client_update_time = 0, m_dwCurrentTime = 0, eye_pp_stage = 0, m_dwLastUpdateTime = 0;
	bool m_update_rotation_on_frame = true, m_movement_enabled_before_animation_controller = true;
	Fmatrix eye_matrix;
	int eye_bone;
	float eye_fov, eye_range, m_fEyeShiftYaw = 0;
	Fvector m_tEyeShift = {0, 0, 0};
#endif
	u32 NET_Time = 0;
	bool is_animated = false;
	CCustomMonster() { eye_bone = 1, eye_fov = 90, eye_range = 100; }
#ifdef XR_USE_RUST
	SLiving* m_living = xr_rs_living_new();
	float critical_sum(u32& at) const { return xr_rs_living_hurt(m_living, &at); }
	float panic() const { return m_living->panic; }
	void panics_as_usual() { m_living->panic = m_living->usual_panic; }
	void set_panic(float x) { m_living->panic = x; }
	void wound_ends() { m_living->wound = u32(-1); }
	LPCSTR motion() const { LPCSTR m = xr_rs_living_wound_motion(m_living); return m ? m : "no motion"; }
	u32 critical_wound_type() const { return m_living->wound; }
#else
	float m_far_plane_factor = 1, m_fog_density_factor = .05f, m_panic_threshold = 0, m_default_panic_threshold = 0;
	LPCSTR m_critical_wound_anim_head = "", m_critical_wound_anim_torso = "", m_critical_wound_anim_legs = "";
	xr_vector<CLASS_ID> m_killer_clsids;
	u32 m_critical_wound_type = u32(-1);
	BODY_PART m_bones_body_parts;
	u32 critical_wound_type() const { return m_critical_wound_type; }
	float critical_sum(u32& at) const { at = m_last_hit_time; return m_critical_wound_accumulator; }
	float panic() const { return m_panic_threshold; }
	void panics_as_usual() { m_panic_threshold = m_default_panic_threshold; }
	void set_panic(float x) { m_panic_threshold = x; }
	void wound_ends() { m_critical_wound_type = u32(-1); }
	LPCSTR motion() const
	{
		return m_critical_wound_type == 0 ? m_critical_wound_anim_head : m_critical_wound_type == 1 ? m_critical_wound_anim_torso : m_critical_wound_type == 2 ? m_critical_wound_anim_legs : "no motion";
	}
	struct Mutant { enum { critical_wound_type_head, critical_wound_type_torso, critical_wound_type_legs }; };
	struct Person { enum { critical_wound_type_head = 4, critical_wound_type_torso, critical_wound_type_hand_left, critical_wound_type_hand_right, critical_wound_type_leg_left, critical_wound_type_leg_right }; };
	typedef u32 ECriticalWoundType;
	void Mutant_load_critical_wound_bones();
	void Mutant_fill_bones_body_parts(LPCSTR, CriticalWoundType);
	void Person_load_critical_wound_bones();
	void Person_fill_bones_body_parts(LPCSTR, const ECriticalWoundType&);
	void load_critical_wound_bones() { if (as_stalker) Person_load_critical_wound_bones(); else if (is_mutant) Mutant_load_critical_wound_bones(); }
	void load_killer_clsids(LPCSTR);
	float m_critical_wound_threshold = 1, m_critical_wound_decrease_quant = 0, m_critical_wound_accumulator = 0;
	u32 m_last_hit_time = 0;
#endif
	RigMovement legs;
	RigMemories mind;
	RigSounds voice;
	RigLocation where;
	RigPhysics body;
	RigSpatial in_space, *SpatialComponent = &in_space;
	struct { u32 t_min, t_max; } shedule;
	moving_object* m_moving_object = nullptr;
	CAI_Stalker* as_stalker = nullptr;
	bool is_mutant = false;
	bool cast_base_monster() const { return is_mutant; }
	RigPart& material() { static RigPart one; return one; }
	void reinit();
	void reload(LPCSTR);
	bool is_special_killer(CObject*);

	RigMovement& movement() { return legs; }
	RigMemories& memory() { return mind; }
	RigSounds& sound() { return voice; }
	RigLocation& ai_location() { return where; }
	RigPhysics* character_physics_support() { return &body; }
	CAI_Stalker* cast_stalker() { return as_stalker; }
	const MonsterSpace::SBoneRotation& head_orientation() { return legs.m_body; }
	bool UsedAI_Locations() const { return true; }
	bool animation_movement_controlled() const { return is_animated; }
	void update_animation_movement_controller() {}
	float client_update_fdelta() const { return 0; }
	std::string name = "monster";
	shared_str cNameSect() const { return name.c_str(); }
	void set_death_time() {}
	void setVisible(BOOL) {}
	void setEnabled(BOOL) {}
	void SelectAnimation(const Fvector&, const Fvector&, float) { note("  chooses an animation"); }
	void feel_vision_query(const Fmatrix& m) { for (int i = 0; i < 16; ++i) note("  sees %.9g", ((const float*)&m)[i]); }
	bool critical_wound_external_conditions_suitable() { return any_answer("can show the wound", 2) != 0; }
	void critical_wounded_state_start() { note("  critical wound %u", critical_wound_type()); }

	void update_sound_player();
	void UpdateCL();
	void UpdatePositionAnimation();
	void eye_pp_s0();
	void eye_pp_s1();
	void update_range_fov(float&, float&, float, float);
	BOOL net_Spawn(CSE_Abstract*);
	bool update_critical_wounded(const u16&, const float&);
	void destroy_anim_mov_ctrl();
};
