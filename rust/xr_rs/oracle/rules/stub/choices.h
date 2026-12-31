// Test-rig stand-in for the engine headers of what NPCs keep to: covers of all kinds, a stalker, his squad and scripts.
#pragma once
#include "common.h"

#define PROF_EVENT(...)
template <class T> void delete_data(T& list) { for (auto& i : list) delete i.second; list.clear(); }

// ---- scripts ----
struct RigScriptError {};
struct CScriptGameObject { u32 id; };
bool script_is_there(LPCSTR name);
float script_says(LPCSTR name, float value);
namespace luabind
{
	template <class T> struct functor
	{
		LPCSTR name = nullptr;
		template <class... A> T operator()(CScriptGameObject* o, A... a) const { return T(script_says(name, (0.f + ... + float(a)))); }
	};
}
struct ScriptStorage { enum { eLuaMessageTypeError }; };
struct CScriptEngine
{
	template <class T> bool functor(LPCSTR name, T& f) { f.name = name; return script_is_there(name); }
	template <class... A> void script_log(int, LPCSTR text, A... a) { note(text, a...); }
};

// ---- covers ----
class CAI_Stalker;
class CCoverPoint
{
public:
	u32 id = 0;
	Fvector at;
	bool m_is_smart_cover = false;
	float rating = 0.f;
	const Fvector& position() const { return at; }
};
namespace smart_cover
{
	struct loophole { u32 id = 0; float sees = 0.f, rating = 0.f; };
	class cover : public CCoverPoint
	{
	public:
		mutable std::vector<loophole> loopholes;
		loophole* best_loophole(Fvector const& position, float& value, bool const& use_default_behaviour, bool is_entered) const;
		bool is_position_in_danger_fov(loophole const& l, Fvector const& position) const;
		const cover* rust() const { return this; }
	};
}
inline const smart_cover::loophole* xr_rs_smart_cover_best(const smart_cover::cover* cover, const Fvector* target, bool is_inside)
{
	float value;
	return cover->best_loophole(*target, value, false, is_inside);
}
struct CStalkerMovementRestrictor
{
	CAI_Stalker* who;
	CStalkerMovementRestrictor(CAI_Stalker* o, bool) : who(o) {}
	float weight(const CCoverPoint* c) const { return c->id % 3 ? 1.f : .7f; }
};

class CCoverEvaluatorBase
{
public:
	CCoverPoint const* m_selected = nullptr;
	u32 m_last_update = 0, m_inertia_time = 0;
	float m_best_value = flt_max;
	Fvector m_start_position;
	CAI_Stalker* m_stalker = nullptr;
	bool m_actuality = true;
	float m_last_radius = flt_max;
	smart_cover::loophole* m_loophole = nullptr;
	bool m_can_use_smart_covers = false;
	bool inertia(Fvector const& position, float radius);
	void can_use_smart_covers(bool value) { m_can_use_smart_covers = value; }
	void invalidate() { note("  forgets the search"); m_selected = nullptr; m_actuality = false; }
	float best_value() const { return m_best_value; }
};
class CCoverEvaluatorBest : public CCoverEvaluatorBase
{
public:
	Fvector m_enemy_position;
	float m_min_distance, m_max_distance, m_deviation;
	void setup(const Fvector& enemy, float least, float most, float deviation);
	void initialize(const Fvector& from, bool fake_call = false);
	void evaluate(const CCoverPoint* cover, float weight);
	float value_of(const struct CCoverManager&, const CCoverPoint* cover, const Fvector& from, const CStalkerMovementRestrictor& r) { return value_of(cover, from, r); }
	const CCoverPoint* best_cover(const Fvector& from, float radius, const CStalkerMovementRestrictor& r);
	float value_of(const CCoverPoint* cover, const Fvector& from, const CStalkerMovementRestrictor& r)
	{
		initialize(from, true);
		evaluate(cover, r.weight(cover));
		return best_value();
	}
	virtual void evaluate_smart_cover(smart_cover::cover const* smart_cover, float const& weight);
};
struct CCoverManager { const CCoverPoint* best_cover(const Fvector& from, float radius, CCoverEvaluatorBest& e, const CStalkerMovementRestrictor& r); };
inline const CCoverPoint* CCoverEvaluatorBest::best_cover(const Fvector& from, float radius, const CStalkerMovementRestrictor& r) { return CCoverManager().best_cover(from, radius, *this, r); }

// ---- who is there ----
struct CWeapon;
enum { INV_SLOT_3 = 3 };
struct CInventoryItem
{
	bool is_weapon = false;
	u32 kind = 0, slot = 0;
	const CInventoryItem* cast_weapon() const { return is_weapon ? this : nullptr; }
	u32 BaseSlot() const { return slot; }
	const CInventoryItem& object() const { return *this; }
	u32 ef_weapon_type() const { note("  asked for its kind"); return kind; }
};
struct RigParams { const CCoverPoint* in = nullptr; const CCoverPoint* cover() const { return in; } };
struct RigMovement { RigParams now; const RigParams& current_params() const { return now; } };
struct RigSquad
{
	RigSquad& agent_manager() { return *this; }
	RigSquad& member() { return *this; }
	RigSquad& member(const CAI_Stalker*) { return *this; }
	void cover(const CAI_Stalker*, const CCoverPoint* c) { cover(c); }
	void cover(const CCoverPoint* c) { note("  the squad hears of cover %d", c ? int(c->id) : -1); }
};
#ifdef XR_USE_RUST
struct Fmatrix;
#include "_fighter.h"
#endif
class CAI_Stalker
#ifdef XR_USE_RUST
	: public RigFighter
#endif
{
public:
	CScriptGameObject lua;
	Fvector place;
	shared_str name = "stalker";
	CInventoryItem item, *weapon = nullptr;
	RigMovement move;
	RigSquad squad;
	const smart_cover::loophole* at = nullptr;
	bool can_fire = false;

	CCoverEvaluatorBest* m_ce_best = nullptr;
#ifdef XR_USE_RUST
	const CCoverPoint* held() const { return m_fight.cover; }
	void doubt() { xr_rs_stalker_fighter_doubt_cover(m_fighter); }
#else
	const CCoverPoint* m_best_cover = nullptr;
	float m_best_cover_value = flt_max;
	bool m_best_cover_actual = false, m_best_cover_can_try_advance = false;
	const CCoverPoint* m_best_cover_advance_cover = nullptr;
	const CCoverPoint* held() const { return m_best_cover; }
	void doubt() { m_best_cover_actual = false; }
#endif

	CScriptGameObject* lua_game_object() { return &lua; }
	const shared_str& cName() const { return name; }
	const Fvector& Position() const { return place; }
	CInventoryItem* best_weapon() { return weapon; }
	RigMovement& movement() { return move; }
	RigSquad& agent_manager() { return squad; }
	smart_cover::cover const* get_current_smart_cover() { return static_cast<smart_cover::cover const*>(move.now.in); }
	smart_cover::loophole const* get_current_loophole() { return at; }
	bool can_fire_right_now() { note("  asked whether he can fire"); return can_fire; }
	void on_best_cover_changed(const CCoverPoint* now, const CCoverPoint* before);

	void compute_enemy_distances(float&, float&);
	const CCoverPoint* find_best_cover(const Fvector&);
	float best_cover_value(const Fvector&);
	void update_best_cover_actuality(const Fvector&);
	const CCoverPoint* best_cover(const Fvector&);
};
struct CAI_Space
{
	CScriptEngine scripts;
	CCoverManager covers;
	CScriptEngine& script_engine() { return scripts; }
	CCoverManager& cover_manager() { return covers; }
};
CAI_Space& ai();
