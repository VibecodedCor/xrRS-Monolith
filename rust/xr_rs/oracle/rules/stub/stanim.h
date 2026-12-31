// Test-rig stand-in for what the animations of stalkers include: a stalker whose movement, hands, wounds
// and voice are whatever the rig says, and a skeleton that writes down what is played.
#pragma once
#include "common.h"
#include <alloca.h>
#include <deque>

#define PI_DIV_4 0.7853981633974483096156608458199f
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_quaternion.h"
#include "_plane.h"
#pragma pack(pop)
#include "_angles_excerpt.h"
#include "_rotation_excerpt.h"
#include "_motion_id.h"
struct SRotation { float yaw = 0.f, pitch = 0.f, roll = 0.f; };
#include "ai_monster_space.h"
#include "object_handler_space.h"
#include "ai_stalker_space.h"
using namespace MonsterSpace;

#define _BCL
#define _alloca alloca
#define HOLDERCUSTOM_NEW
#define PROF_CAT(x) 0
#define START_PROFILE(...)
#define STOP_PROFILE
#define make_string(...) ""
#define strconcat concat // this piece wants to have the text back
#define itoa(number, text, base) (sprintf(text, "%d", number), text)
template <class... S> LPSTR concat(int size, char* d, S... s) { *d = 0; (strncat(d, s, size - 1 - strlen(d)), ...); return d; }
#define eLuaMessageTypeError 0
template <class T> using xr_deque = std::deque<T>;
template <class T> struct buffer_vector : std::vector<T>
{
	template <class I> buffer_vector(void*, u32, I a, I b) : std::vector<T>(a, b) {}
};
template <class T> void clone(T* from, T*& to) { to = new T(*from); }
void note_at(LPCSTR what, const Fmatrix& m);

template <class F> struct xr_delegate;
template <class R, class... A> struct xr_delegate<R(A...)>
{
	std::function<R(A...)> f;
	int id = 0;
	operator bool() const { return !!f; }
	R operator()(A... a) const { return f(a...); }
	bool operator==(const xr_delegate& o) const { return id == o.id; }
};
typedef xr_vector<MotionID> ANIM_VECTOR;
class CPropertyStorage;
namespace GraphEngineSpace { typedef u32 _solver_condition_type; typedef bool _solver_value_type; }
namespace GameObject { enum { eScriptAnimation = 7 }; }

// ---- the skeleton ----
#include "_motion_defs.h"
enum { esmSyncPart = 1 << 3, esmRootMover = 1 << 5 };
class CAI_Stalker;
class CBlend;
class CBoneInstance;
typedef void (*BoneCallback)(CBoneInstance*);
typedef void (*PlayCallback)(CBlend*);
class CBlend
{
public:
	float blendAmount, timeCurrent, timeTotal;
	void* CallbackParam;
	PlayCallback Callback;
	int number;
};
struct CMotionDef { u16 bone_or_part, flags; };
struct IRenderVisual { virtual ~IRenderVisual() {} };
struct IKinematics : IRenderVisual {};
struct IKinematicsAnimated : IKinematics
{
	std::vector<std::string> names; // of the animations that the model has
	std::map<std::string, u16> places, on_top;
	std::vector<CMotionDef> kinds;
	std::vector<int> files; // that they come from
	std::deque<CBlend> blends;
	static MotionID find(const std::map<std::string, u16>& in, LPCSTR name) { auto i = in.find(name); return i == in.end() ? MotionID() : MotionID(0, i->second); }
	MotionID ID_Cycle_Safe(LPCSTR name) const { return find(places, name); }
	MotionID ID_FX_Safe(LPCSTR name) const { return find(on_top, name); }
	u16 LL_MotionsSlotCount() const { return u16(files.size()); }
	const int* LL_MotionsSlot(u16 i) const { return file_names + files[i]; }
	static const int file_names[4];
	bool has(MotionID m) const { return m.valid() && m.idx < names.size(); } // it may be one of another model
	LPCSTR name(MotionID m) const { return has(m) ? names[m.idx].c_str() : m.valid() ? "something" : "nothing"; }
	CMotionDef* LL_GetMotionDef(MotionID m) { static CMotionDef none = {0, 0}; return has(m) ? &kinds[m.idx] : &none; }
	CBlend* play(LPCSTR how, int part, MotionID m, bool mix, PlayCallback f, void* who);
	CBlend* PlayCycle(MotionID m, BOOL mix, PlayCallback f, void* who) { return play("plays", -1, m, mix, f, who); }
	CBlend* LL_PlayCycle(u16 part, MotionID m, BOOL mix, PlayCallback f, void* who) { return play("plays for", part, m, mix, f, who); }
	void PlayFX(MotionID m, float power) { note("effect %s %g", name(m), power); }
	void UpdateTracks();
};

// ---- things ----
struct CInventoryItem
{
	shared_str m_section_id, m_name;
	virtual ~CInventoryItem() {}
	CInventoryItem& object() { return *this; }
	const shared_str& cName() const { return m_name; }
};
struct CHudItem : CInventoryItem
{
	enum { eIdle, eShowing, eHiding, eHidden, eBore, eLastBaseState = eBore };
	u32 state = eIdle, slot = 0;
	u32 GetState() const { return state; }
	u32 animation_slot() const { return slot; }
};
struct CWeapon : CHudItem
{
	enum { eFire = eLastBaseState + 1, eFire2, eReload, eMisfire, eSwitch };
	enum { eSubstateReloadBegin, eSubstateReloadInProcess, eSubstateReloadEnd, eSubstateReloadInProcessEmptyEnd, eSubstateReloadUnjam };
	u32 stage = 0;
	bool strapped = false;
	u32 GetReloadState() const { return stage; }
};
struct CMissile : CHudItem { enum { eThrowStart = eLastBaseState + 1, eReady, eThrow, eThrowEnd }; };

// ---- the stalker ----
struct CPHMovementControl { CPHMovementControl* movement() const { return const_cast<CPHMovementControl*>(this); } };
#ifdef XR_USE_RUST
#define DECLARE_SCRIPT_REGISTER_FUNCTION
#include "movement_manager_space.h"
#include "detail_path_manager_space.h"
#include "xr_rs_stalker_moves.h"
#include "stalker_movement_params.h"
#include "xr_rs_looks.h"
#include "_fighter.h"
struct xr_rs_stalker_hands;
extern "C"
{
	xr_rs_stalker_hands* xr_rs_stalker_hands_new();
	void xr_rs_stalker_moves_pretend(xr_rs_stalker_moves* moves, const float (&speeds)[19]);
	void xr_rs_stalker_hands_pretend(const xr_rs_stalker_hands* hands, u32 doing); // only for the rigs
}
#endif
struct stalker_movement_manager_smart_cover
{
#ifdef XR_USE_RUST
	xr_rs_stalker_moves* m_moves = xr_rs_stalker_moves_new();
	const xr_rs_stalker_moves* rust() const { return m_moves; }
#endif
	EBodyState body = eBodyStateStand;
	EMentalState mental = eMentalStateDanger;
	EMovementType move = eMovementTypeWalk;
	SBoneRotation m_head, m_body;
	float now = 0.f, wanted = 1.f;
	EBodyState body_state() const { return body; }
	EMentalState mental_state() const { return mental; }
	EMovementType movement_type() const { return move; }
	float speed(CPHMovementControl*) const { return now; }
	float table(u32 i) const { return i < 19 ? wanted * float(1 + i) : 0.f; }
	float speed(EMovementDirection d) const { return table(mental == eMentalStateDanger ? body * 8 + move * 4 + d : mental == eMentalStateFree ? 16 + move : 18); }
	const SBoneRotation& head_orientation() const { return m_head; }
	const SBoneRotation& body_orientation() const { return m_body; }
	void setup_speed_from_animation(float s) { note("moves at %08x", *(const u32*)&s); }
};
struct CSightManager
{
	float yaw = 0.f;
	bool turning = false;
#ifdef XR_USE_RUST
	xr_rs_looks* m_rust = xr_rs_looks_new();
	const xr_rs_looks* rust() const { return m_rust; }
#endif
	bool GetDirectionAngles(float& y, float& p) { y = yaw; p = 0.f; return true; }
	bool turning_in_place() const { return turning; }
};
struct CSoundPlayer
{
	u32 count = 0, type = 0;
	u32 active_sound_count(bool) const { return count; }
	bool active_sound_type(u32 mask) const { return count && (type & mask) != 0; }
};
struct CInventoryOwner
{
	CInventoryOwner* m_inventory = this;
	std::vector<CInventoryItem*> m_all;
	CInventoryItem* active = nullptr;
	virtual ~CInventoryOwner() {}
	CInventoryItem* ActiveItem() const { return active; }
	CInventoryOwner& CharacterInfo() { return *this; }
	shared_str GetSpecificCharacterId() { return "someone"; }
};
struct animation_movement_controller { void stop() { note("is not moved by an animation any more"); } };
struct CStepManager { void on_animation_start(MotionID m, CBlend* b) { note("steps of %d, %d", m.val, b ? b->number : -1); } };
struct CObjectHandler
{
	u32 doing = 0;
	CObjectHandler& planner() { return *this; }
	const CObjectHandler& planner() const { return *this; }
	u32 current_action_state_id() const { return doing; }
	u32 object_act() const { return doing; }
	bool weapon_strapped(CWeapon* w) const { return w->strapped; }
};
class CObject
{
public:
	Fmatrix place;
	virtual ~CObject() {}
	const Fmatrix& XFORM() const { return place; }
};
struct RigListener
{
	bool is_there = false;
	std::function<void()> f;
	operator bool() const { return is_there; }
	void operator()() const { if (is_there) f(); } // the engine's does nothing without a listener
};
#include "stalker_animation_manager.h"
class CAI_Stalker : public CObject, public CInventoryOwner, public CObjectHandler, public CStepManager
{
public:
	CStalkerAnimationManager* m_animation;
	mutable stalker_movement_manager_smart_cover legs;
#ifdef XR_USE_RUST
	RigFighter fights;
	xr_rs_stalker_hands* m_hands = xr_rs_stalker_hands_new();
	const xr_rs_stalker_hands* hands() const { return m_hands; }
	const xr_rs_stalker_fighter* fighter() const { return fights.m_fighter; }
	void tell_rust(); // how he is
#endif
	CSightManager eyes;
	CSoundPlayer mouth;
	IKinematicsAnimated* skeleton;
	CPHMovementControl control;
	RigListener listener;
	animation_movement_controller mover;
	bool alive = true, hurt = false, is_moved = false, drives = false;
	u32 m_critical_wound_type = 4;
	xr_vector<float> weights;
	u16 id = 7;
	int crouch = -1;
	CStalkerAnimationManager& animation() const { return *m_animation; }
	stalker_movement_manager_smart_cover& movement() const { return legs; }
	CSightManager& sight() { return eyes; }
	const CSightManager& sight() const { return eyes; }
	CSoundPlayer& sound() { return mouth; }
	CInventoryOwner& inventory() const { return const_cast<CAI_Stalker&>(*this); }
	CInventoryOwner* cast_inventory_owner() { return this; }
	const CPHMovementControl* character_physics_support() const { return &control; }
	IRenderVisual* Visual() { return skeleton; }
	CAI_Stalker& SpecificCharacter() { return *this; }
	int crouch_type() const { return crouch; }
	bool already_dead() const { return false; }
	bool g_Alive() const { return alive; }
	u16 ID() const { return id; }
	shared_str cName() const { return "npc"; }
	shared_str cNameSect() const { return "stalker"; }
	shared_str cNameVisual() const { return "model"; }
	bool critically_wounded() const { return hurt; }
	const u32& critical_wound_type() const { return m_critical_wound_type; }
	const xr_vector<float>& critical_wound_weights() const { return weights; }
	const float* critical_wound_weights(u32& count) const { count = weights.size(); return weights.data(); }
	const RigListener& callback(int) const { return listener; }
	void* Holder() { return drives ? this : nullptr; }
	animation_movement_controller* animation_movement() { return is_moved ? &mover : nullptr; }
	void create_anim_mov_ctrl(CBlend* b, Fmatrix* m, bool local)
	{
		note("is moved by %d, local %d", b ? b->number : -1, local);
		if (m)
			note_at("from", *m);
		is_moved = b != nullptr;
	}
	void destroy_anim_mov_ctrl() { note("drops what moves him"); is_moved = false; }
};

#ifndef XR_USE_RUST
#include "stalker_animation_data.h"
#include "stalker_animation_data_storage.h"
#endif

// ---- the player's screen ----
struct RigTalk
{
	bool shown = false, speaks = false;
	CInventoryOwner* other = nullptr;
	bool IsShown() const { return shown; }
	bool playing_sound() const { return speaks; }
	CInventoryOwner* OthersInvOwner() const { return other; }
};
typedef RigTalk CUITalkWnd;
struct CUIGameCustom { RigTalk* TalkMenu = nullptr; virtual ~CUIGameCustom() {} };
struct CUIGameSP : CUIGameCustom {};
CUIGameCustom* CurrentGameUI();
struct RigAI
{
	RigAI& script_engine() { return *this; }
	void script_log(int, LPCSTR, LPCSTR name, LPCSTR) { note("no animation %s", name); }
};
RigAI& ai();
ICF bool left_angle(float y1, float y2) { return (_sin(y1) * _cos(y2) - _sin(y2) * _cos(y1) <= 0.f); }
