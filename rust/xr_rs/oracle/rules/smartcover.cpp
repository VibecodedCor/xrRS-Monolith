// Plays a stalker who walks from one smart cover to the next, sits in them, looks and fires:
// `rig <seed> <steps>`. With RIG_NOISE=1 in the environment a second thread draws random
// numbers all the time, like others do in the game: then only what check mode finds counts.
#include "game.h"
#include "smart_cover.h"
#include "smart_cover_description.h"
#include "stalker_movement_manager_smart_cover.h"
#include "main.h"
#include <thread>
#if __has_include("xr_rs_smart_covers.h")
#include "xr_rs_smart_covers.h"
#endif
#ifdef XR_USE_RUST
#include "xr_rs_navigation.h"
#include "xr_rs_stalker_covers.h"
#else
#include "smart_cover_animation_selector.h"
#include "smart_cover_planner_target_selector.h"
#include "smart_cover_storage.h"
#include "smart_cover_transition.hpp"
#include "smart_cover_transition_animation.hpp"
#endif

using namespace smart_cover;
using namespace StalkerDecisionSpace;
RigBigDevice TheDevice;
static CAI_Space the_ai;
CAI_Space& ai() { return the_ai; }

void note(LPCSTR what, float v) { note("%s %08x", what, *(const u32*)&v); }
void note(LPCSTR what, const Fvector& v) { note("%s %08x %08x %08x", what, *(const u32*)&v.x, *(const u32*)&v.y, *(const u32*)&v.z); }
static Fvector vector(float size) { return Fvector().set(real(-size, size), real(-size, size), real(-size, size)); }
static Fvector near_to(const Fvector& v, float size) { return Fvector().add(v, vector(size)); }

// ---- the parts of the engine that the rig plays ----
MotionID IKinematicsAnimated::ID_Cycle(LPCSTR name)
{
	MotionID m;
	for (LPCSTR c = name; *c; ++c)
		m.id = m.id * 31 + *c;
	if (!all.count(m.id))
	{
		CMotionDef& d = all[m.id];
		d.speed = real(.5f, 2);
		d.marks.resize(chance(30) ? pick(3) : 3 + pick(2));
		for (motion_marks& k : d.marks)
			k.at = real(0, 1);
	}
	return m;
}
#ifndef XR_USE_RUST
void CSightManager::tell() const
{
	note("looks: kind %d, thing %d, %d %d", now.type, now.thing ? now.thing->id : -1, now.torso, now.more);
	note("looks at", now.where);
}
void CSightManager::setup(const CSightAction& a)
{
	// as the game does: a look that is nearly the same stays
	if (a.type == SightManager::eSightTypeDirection && now.type == a.type && now.torso == a.torso && now.where.similar(a.where))
		return;
	const bool reached = now.reached;
	now = a;
	now.reached = reached;
}
#endif
#ifdef XR_USE_RUST // where the fields have other names, and the names of covers are entries of the store
#define m_apply_loophole_direction_distance m_visit.near_enough
#define m_entering_smart_cover_with_animation m_visit.is_entering
#define m_non_animated_loophole_change m_visit.is_between
#define m_default_behaviour m_visit.wants_default
#define m_check_can_kill_enemy m_visit.checks_for_kill
#define m_combat_behaviour m_visit.fights_here
#define m_desired_position_impl m_desired_position
#define m_desired_direction_impl m_desired_direction
#define m_cover_fire_position_impl m_cover_fire_position
static LPCSTR text_of(const str_value* name) { return name ? name->value : ""; }
static const str_value* name_like(const str_value*, LPCSTR name) { return shared_str(name)._get(); }
#else
static LPCSTR text_of(const shared_str& name) { return *name; }
static shared_str name_like(const shared_str&, LPCSTR name) { return name; }
#endif
static void note(const stalker_movement_params& p)
{
	note("in %s at %s, body %d, moves %d, fires at %d %d", *p.cover_id(), text_of(p.m_cover_loophole_id), p.m_body_state, p.m_movement_type,
	     p.cover_fire_object() ? p.cover_fire_object()->id : -1, p.cover_fire_position() != nullptr);
	note("wants to stand at", p.m_desired_position_impl);
	note("wants to look to", p.m_desired_direction_impl);
}
void stalker_movement_manager_obstacles::update(const stalker_movement_params& p)
{
	note("walks as told");
	::note(p);
}

// ---- covers ----
static CAI_Stalker* npc;
// Walking between loopholes without an animation makes the game forget in which cover he is. It crashes
// if he is close to the next loophole then, or if he is to leave. So he stays far away from it.
static bool walks_inside;
static bool always_animated;
// What there are animations for. Looking out is what he wants at first, so that is always there
static bool has_fire, has_fire_no_lookout;
static CEntityAlive enemies[2];
static CEntityAlive thing;
static xr_vector<cover*> covers;
static xr_vector<smart_cover::object*> objects;
static shared_str name_of(LPCSTR what, int a, int b = 0) { char s[64]; snprintf(s, sizeof(s), "%s_%d_%d", what, a, b); return s; }

#ifdef XR_USE_RUST
// ---- what Rust knows ----
#include "_known.h"
CDangerObject::~CDangerObject() {}
const Fvector& rig_place(const CObject* object) { return object->Position(); }
float rig_middle(const CObject* object) { return rig_place(object).y; } // nobody asks for it here
const CEntityAlive* rig_find(u16 id) { return id == thing.id ? &thing : &enemies[id - enemies[0].id]; }
void xr_rs_stalker::look_at(xr_rs_stalker_himself& himself, CAI_Stalker& object, const CNpcMind::Call& game, const CPropertyStorage*, const CPropertyStorage*)
{
	himself.mind = game.mind.get();
	himself.mind_game = &game.host;
	himself.fighter = nullptr;
	himself.moves = object.moves->rust();
	himself.looks = object.eyes.m_rust;
	himself.squad = object.squad;
	himself.head = &object.moves->m_head;
	himself.body = &object.moves->m_body;
	himself.notes = himself.above = nullptr;
	himself.journey = object.moves->on_the_way();
	himself.now = Device.dwTimeGlobal;
}
xr_rs_stalker::Himself::Himself(CAI_Stalker& object) : call(*object.mind) { look_at(own, object, call, nullptr, nullptr); }

// His squad knows of as many enemies as `group` has
static u64 about_group(void* group, const CObject* object, XrRsStalkerSquadAsk what, u64 a)
{
	const CObject* const all[] = {&enemies[0], &enemies[1], &thing};
	if (what != XrRsStalkerSquadAsk::NextEnemy)
		return about_squad(nullptr, object, what, a);
	const u32 i = (*(u32*)a)++;
	return i < ((std::vector<int>*)group)->size() ? (u64)all[i] : 0;
}
static void tell_rust(CAI_Stalker& me)
{
	static xr_rs_npc_squad* shared = nullptr;
	if (!me.mind)
		me.mind = new CNpcMind((CCustomMonster*)&me, &me);
	xr_vector<RigKnown> known;
	for (const CEntityAlive* who : {(const CEntityAlive*)&enemies[0], (const CEntityAlive*)&enemies[1], (const CEntityAlive*)&thing})
	{
		const auto& i = me.memories.all[who];
		const RigKnown::Moment at = {Device.dwTimeGlobal, Device.dwTimeGlobal, i.m_object_params.m_position};
		if (i.m_visual_info | i.m_sound_info | i.m_hit_info)
			known.push_back({who, !!i.m_visual_info, me.memories.sees && who == me.memories.the_enemy, i.m_sound_info || i.m_hit_info, at, at});
	}
	rig_know(*me.mind, shared, known); // he forgets everything else
	me.mind->m_rust->enemy = me.memories.the_enemy;

	if (me.squad)
		xr_rs_stalker_squad_free(me.squad);
	me.squad = xr_rs_stalker_squad_new(nullptr);
	const XrRsStalkerSquadHost host = {&me.group, &about_group, Device.dwTimeGlobal, 0};
	xr_rs_stalker_squad_add(me.squad, &me, nullptr, &host);
	xr_rs_stalker_squad_set_fighting(me.squad, &me, 1);
	xr_rs_stalker_squad_share_enemies(me.squad, &host);
	R_ASSERT(xr_rs_stalker_squad_enemy_count(me.squad) == me.group.size());
}
#endif

// ---- what scripts say about covers ----
typedef luabind::object Table;
template <> bool luabind::functor<bool>::operator()(LPCSTR what) const { note("%s %s is asked", name.c_str(), what); return name == "yes" || chance(50); }
static std::string text(const shared_str& s) { return *s; }

// Exact, so that no two ways between the same loopholes cost the same
static double cost() { return real(.1f, 5); }
static Table animations(LPCSTR a, char b)
{
	Table list = Table::table();
	for (int n = 1 + pick(4); n > 0; --n)
		list.add(std::to_string(n), text(name_of(a, b, n)));
	return list;
}
// Without acts nobody stays there
static Table hole(const std::string& name, bool has_acts)
{
	Table h = Table::table(), actions = Table::table(), changes = Table::table();
	// Some are at the same place, so that the ways to them can cost the same
	static Fvector last;
	static Fvector looks;
	const bool is_twin = chance(25); // looks the same way too, so that one is as good as the other
	if (!is_twin && !chance(35))
		last = vector(5);
	h.add("id", name);
	h.add("usable", true);
	h.add("fov_position", last);
	if (!is_twin && chance(35)) // nearly the same way
		looks.add(vector(.3f)).normalize();
	else if (!is_twin)
		looks = chance(20) ? Fvector().set(0, chance(50) ? 1 : -1, 0) : vector(1);
	h.add("fov_direction", looks);
	h.add("danger_fov_direction", looks);
	h.add("enter_direction", vector(1));
	const double view = chance(20) ? 360 : real(5, 170);
	h.add("fov", view);
	h.add("danger_fov", chance(50) ? view : double(real(5, 170)));
	h.add("range", double(real(5, 60)));
	const auto is_missing = [](LPCSTR a) { return !strcmp(a, "fire") ? !has_fire : !strcmp(a, "fire_no_lookout") && !has_fire_no_lookout; };
	for (LPCSTR a : {"idle", "lookout", "fire", "fire_no_lookout", "reload"})
	{
		if (is_missing(a) || !has_acts)
			continue;
		Table act = Table::table(), shows = Table::table();
		for (LPCSTR s : {"idle", "shoot"})
			shows.add(s, animations(a, *s));
		act.add("animations", shows);
		actions.add(a, act);
		for (LPCSTR b : {"idle", "lookout", "fire", "fire_no_lookout"}) // he hides while he loads
		{
			Table change = Table::table();
			change.add("action_from", std::string(a));
			change.add("action_to", std::string(b));
			change.add("animations", animations(a, *b));
			change.add("weight", 1.);
			changes.add(std::to_string(int(changes.value->lines.size())), change);
		}
	}
	h.add("actions", actions);
	h.add("transitions", changes);
	return h;
}
// The last passage can always be used, and he walks for the last of its steps, so that there is a way out in any case
static Table way(const std::string& from, const std::string& to, bool always_animated, double weight)
{
	static Fvector last;
	Table w = Table::table(), passages = Table::table();
	w.add("vertex0", from);
	w.add("vertex1", to);
	w.add("weight", weight);
	for (int n = pick(3); n >= 0; --n)
	{
		Table passage = Table::table(), steps = Table::table();
		passage.add("precondition_functor", std::string(n ? "maybe" : "yes"));
		passage.add("precondition_params", text(name_of("way", pick(9))));
		for (int i = pick(3); i >= 0; --i)
		{
			Table step = Table::table();
			if (!chance(20)) // or as near as the one before
				last = vector(4);
			step.add("position", last);
			const bool walks = !always_animated && (chance(50) || (!n && !i));
			step.add("animation", walks ? std::string() : text(name_of("move", pick(20))));
			step.add("body_state", double(chance(50) ? eBodyStateStand : eBodyStateCrouch));
			step.add("movement_type", double(eMovementTypeRun));
			steps.add(std::to_string(i), step);
		}
		passage.add("actions", steps);
		passages.add(std::to_string(n), passage);
	}
	w.add("actions", passages);
	return w;
}
// Returns which loopholes the cover in the level has
static Table describe(const std::string& table)
{
	Table loopholes = Table::table(), ways = Table::table(), open = Table::table();
	const int count = 1 + pick(5), in = pick(count), out = pick(count), there = pick(count);
	std::vector<bool> has_acts;
	for (int i = 0; i < count; ++i)
		has_acts.push_back(i == in || i == out || i == there || chance(80));
	const auto name = [&](int i) { return (has_acts[i] ? "hole_" : "passage_") + std::to_string(i); };
	const double to_there = cost(); // from everywhere, so that he may go in at one loophole as well as at another
	const auto connect = [&](const std::string& from, const std::string& to, bool animated) { ways.add(std::to_string(int(ways.value->lines.size())), way(from, to, animated, to == name(there) ? to_there : cost())); };
	for (int i = 0; i < count; ++i)
	{
		loopholes.add(std::to_string(i), hole(name(i), has_acts[i]));
		if (i == there || chance(85))
			open.add(name(i), true);
		else if (chance(50))
			open.add(name(i), false);
		if (i == in || chance(50))
			connect("", name(i), false);
		if (i == out || chance(50))
			connect(name(i), "", false);
		for (int j = 0; j < count; ++j)
			if (i != j && (j == (i + 1) % count || chance(40)))
				connect(name(i), name(j), !walks_inside);
	}
	the_ai.tables["smart_covers.descriptions." + table + ".loopholes"] = loopholes;
	the_ai.tables["smart_covers.descriptions." + table + ".transitions"] = ways;
	return open;
}

typedef stalker_movement_manager_smart_cover Moves;
static bool sees_all;
bool Moves::test_pick(Fvector from, Fvector to) const
{
	return sees_all || int(floorf((from.x + to.z) * 8)) % 3;
}
// Where one can stay
static std::vector<const loophole*> holes(const cover& c)
{
	std::vector<const loophole*> all;
#ifdef XR_USE_RUST
	for (u32 i = 0; i < xr_rs_smart_loophole_count(c.description()); ++i)
		all.push_back(xr_rs_smart_loophole(c.description(), i));
#else
	all.assign(c.description()->loopholes().begin(), c.description()->loopholes().end());
#endif
	all.erase(std::remove_if(all.begin(), all.end(), [](const loophole* h) { return **h->id() == 'p'; }), all.end());
	return all;
}
#ifdef XR_USE_RUST
const xr_rs_nav_level& CLevelGraph::rust_view() const
{
#pragma pack(push, 1)
	struct Vertex { u8 links[13]; u16 high, low, plane; u32 xz; u16 y; };
#pragma pack(pop)
	static struct { u32 version, count; float cell_size, factor_y; Fvector min, max; u64 guid[2]; } header;
	static std::vector<Vertex> vertices;
	static xr_rs_nav_level level;
	if (vertices.empty())
	{
		header.count = row * row;
		header.cell_size = header.factor_y = 1;
		header.min.set(-half, 0, -half);
		header.max.set(half, 0, half);
		for (u32 i = 0; i < header.count; ++i)
			vertices.push_back({{}, 0, 0, 126, i, 0}); // 126: straight up
		level = {&header, vertices.data(), nullptr, row, row, u32(row - 1), u32(row - 1), [](u32, const Fvector*) {}};
	}
	return level;
}
#endif

// ---- scripts ----
// They may ask for something else, as Anomaly's do
template <> void CScriptCallbackEx<void>::operator()(CScriptGameObject* who) const
{
	if (!is_set)
		return;
	note("a script is asked about %d", who->who->id);
	Moves& moves = *npc->moves;
	switch (pick(14))
	{
	case 0: moves.target_idle(); break;
	case 1: moves.target_lookout(); break;
	case 2: if (has_fire) moves.target_fire(); break;
	case 3: if (has_fire_no_lookout) moves.target_fire_no_lookout(); break;
	case 4: moves.target_default(chance(50)); break;
	}
}

// ---- the game ----
void set_up()
{
	if (getenv("RIG_NOISE")) std::thread([] { while (true) ::Random.randI(); }).detach();
	npc = new CAI_Stalker;
	walks_inside = chance(25);
	has_fire = chance(80);
	has_fire_no_lookout = chance(80);
	npc->id = 9;
	npc->form.identity();
	enemies[0].id = 1;
	enemies[1].id = 2;
	thing.id = 3;
	for (int i = 0; i < 4; ++i)
	{
		auto* o = new smart_cover::object;
		o->id = 20 + i;
		o->form.setHPB(real(-4, 4), chance(70) ? 0 : real(-1, 1), chance(70) ? 0 : real(-1, 1));
		o->form.c = vector(20);
		o->enter_distance = real(0, 4);
		o->exit_distance = real(0, 4);
		auto* shape = new CCF_Shape;
		for (int n = pick(3); n > 0; --n)
		{
			CCF_Shape::shape_def s;
			memset(&s, 0, sizeof(s));
			s.type = pick(2);
			if (!s.type)
				s.data.sphere.set(vector(8), real(1, 8));
			else
			{
				s.data.box.setHPB(real(-4, 4), real(-1, 1), 0);
				Fmatrix size;
				size.scale(real(1, 9), real(1, 9), real(1, 9));
				s.data.box.mulB_43(size);
				s.data.box.c = vector(3);
				if (chance(20)) // a flat one
					s.data.box.j.set(0, 0, 0);
			}
			shape->shapes.push_back(s);
		}
		o->collidable.model = shape;
		objects.push_back(o);
		o->name = name_of("cover", i);
		const std::string table = "table_" + std::to_string(i);
		const Table open = describe(table);
		static storage all;
		covers.push_back(new cover(*o, all.description(table.c_str()), chance(30), chance(70), open));
		the_ai.covers[*o->name] = covers.back();
#ifndef XR_USE_RUST
		// Who walks to a loophole that is not there had read from behind the list
		for (const loophole* h : covers.back()->description()->loopholes())
			if (std::find(covers.back()->loopholes().begin(), covers.back()->loopholes().end(), h) == covers.back()->loopholes().end())
			{
				loophole_data data;
				data.m_level_vertex_id = the_ai.level_graph().vertex_id(covers.back()->fov_position(*h));
				covers.back()->m_vertices.push_back({const_cast<loophole*>(h), data});
			}
#endif
	}
	npc->moves = new Moves(npc);
#ifdef XR_USE_RUST
	tell_rust(*npc);
#endif
	npc->moves->reinit();
	npc->moves->m_target.m_body_state = eBodyStateStand;
}

// The way that he goes, and how it begins
static std::vector<LPCSTR> stops(const Moves& m)
{
	std::vector<LPCSTR> all;
#ifdef XR_USE_RUST
	for (u32 i = 0; i < xr_rs_smart_route_length(m.m_route); ++i)
	{
		const str_value* const stop = xr_rs_smart_route_stop(m.m_route, i);
		all.push_back(stop ? stop->value : "the world");
	}
#else
	for (const shared_str& i : m.m_path)
		all.push_back(**i == '<' ? "the world" : *i);
#endif
	return all;
}
static const smart_cover::transitions::animation_action* next_step(const Moves& m)
{
#ifdef XR_USE_RUST
	return xr_rs_smart_route_step(m.m_route);
#else
	return m.m_current_transition_animation;
#endif
}
// The game crashes if he walks to another loophole to leave from there. (See crashes.smartcover for those that are left.)
static bool would_crash(Moves& m)
{
	return m.m_current.cover() && m.m_current.cover() != m.m_target.cover() && stops(m).size() > 2 && !m.current_transition().animation().has_animation();
}

static CGameObject* somebody() { return chance(40) ? (CGameObject*)&enemies[pick(2)] : &thing; }

// Where he is told to go. The game has a stack overflow if he has to change the cover for a loophole
// that has no way in from outside, so he is not told to.
static void tell(Moves& m)
{
	stalker_movement_params& to = m.m_target;
	if (chance(25) && !walks_inside && !m.m_non_animated_loophole_change)
		to.cover_id("");
	else
	{
		const cover* c = walks_inside ? covers[0] : chance(50) && to.cover() ? to.cover() : covers[pick(covers.size())];
		const cover* in = m.m_current.cover();
		const bool may_be_closed = !m.m_entering_smart_cover_with_animation && (!in || in == c) &&
			(m.m_enter_cover_id == "" || m.m_enter_cover_id == c->id());
		const auto holes = ::holes(*c);
		bool all_open = true;
		for (const loophole* h : holes)
			all_open &= h->enterable();
		to.cover_id(c->id());
		if ((may_be_closed || all_open) && chance(30))
			to.cover_loophole_id("");
		else
		{
			const loophole* h;
			do
				h = holes[pick(holes.size())];
			while (!may_be_closed && !h->enterable());
			to.cover_loophole_id(h->id());
		}
	}
	if (to.cover() && chance(40))
	{
		const Fvector p = near_to(to.cover()->object().form.c, 25);
		const bool at_place = chance(50), changes_his_mind = chance(30);
		if (at_place || changes_his_mind)
			to.cover_fire_position(&p);
		if (!at_place || changes_his_mind)
			to.cover_fire_object(somebody());
		if (at_place && changes_his_mind)
			to.cover_fire_position(&p);
	}
	else if (!walks_inside && !m.m_non_animated_loophole_change && chance(30)) // that has him leave the cover
	{
		const Fvector d = vector(1);
		to.desired_direction(&d);
	}
	if (!to.cover() && chance(50) && !walks_inside)
	{
		const Fvector p = vector(30);
		to.desired_position(&p);
	}
	to.m_body_state = chance(50) ? eBodyStateStand : eBodyStateCrouch;
}

// Is he as he should be, and still so if one thing is different?
static void compare(const Moves& m)
{
	// Copies that nobody makes or takes away
	alignas(stalker_movement_params) static char copies[2][sizeof(stalker_movement_params)];
	stalker_movement_params &here = *(stalker_movement_params*)copies[0], &there = *(stalker_movement_params*)copies[1];
	note("is as he should be", m.m_current.equal_to_target(m.m_target));
	memcpy(&there, &m.m_target, sizeof there);
	for (Fvector* v : {&there.m_desired_position_impl, &there.m_desired_direction_impl, &there.m_cover_fire_position_impl})
		if (v->x == flt_max) // that is, none
			*v = vector(1);
	if (chance(50)) // one that was found for him before he was told
		there.m_cover_selected_loophole = (const loophole*)&there;
	there.m_cover_loophole = chance(50) ? m.m_target.m_cover_loophole : (const loophole*)&m; // which = leaves out
	memcpy(&here, &there, sizeof here);
	const auto chosen = there.m_cover_loophole ? there.m_cover_loophole : there.m_cover_selected_loophole;
	here.m_cover_loophole = chosen;
	const float little = (chance(50) ? 1.f : -1.f) * EPS_L * float(1 + pick(5)) * .4f;
	const u32 what = pick(16);
	switch (what)
	{
	case 0: here.m_body_state = EBodyState(here.m_body_state + 1); break;
	case 1: here.m_movement_type = EMovementType(here.m_movement_type + 1); break;
	case 2: here.m_mental_state = EMentalState(here.m_mental_state + 1); break;
	case 3: here.m_path_type = stalker_movement_params::EPathType(u32(here.m_path_type) + 1); break;
	case 4: here.m_detail_path_type = stalker_movement_params::EDetailPathType(u32(here.m_detail_path_type) + 1); break;
	case 5: here.m_desired_position_impl[pick(3)] += little; break;
	case 6: here.m_desired_direction_impl[pick(3)] += little; break;
	case 7: here.m_cover_fire_position_impl[pick(3)] += little; break;
	case 8: { static const auto another = name_like(here.m_cover_id, "another"); memcpy(&here.m_cover_id, &another, sizeof another); } break;
	case 9: here.m_cover_fire_object = (const CGameObject*)&here; break;
	case 10: here.m_cover_loophole = (const loophole*)&here; break;
	case 11: here.m_cover_loophole = there.m_cover_loophole; break;
	case 12: here.m_cover_loophole = there.m_cover_selected_loophole; break;
	}
	note("the same but for %d: %d", what, here.equal_to_target(there));
}

void step()
{
	Device.dwTimeGlobal += chance(1) ? pick(20000) : chance(1) ? 16000 : chance(10) ? pick(4000) : chance(10) ? 500 * pick(4) : pick(200);
	Moves& m = *npc->moves;
	CAI_Stalker& s = *npc;
	if (chance(10))
		tell(m);
	const bool has_arrived = chance(70);
	m.is_actual = chance(85);
	m.has_arrived = has_arrived && m.is_actual;
	m.is_detail_actual = chance(85);
	m.distance = chance(10) ? m.m_apply_loophole_direction_distance : real(m.m_current.cover() || m.m_non_animated_loophole_change ? m.m_apply_loophole_direction_distance : 0, 9);
	m.is_free = chance(80);
	m.is_place_free = chance(80);
	const bool looks_there = chance(70);
#ifdef XR_USE_RUST
	m.m_head.target.yaw = m.m_head.current.yaw + (looks_there ? 0 : 1);
#else
	s.eyes.now.reached = looks_there;
#endif
	s.hands_ready = chance(70);
	s.has_gun = chance(90);
	s.active = chance(10) ? nullptr : &s.gun;
	s.gun.slot = chance(80) ? INV_SLOT_3 : INV_SLOT_2;
	s.gun.ammo = chance(30) ? 4 + pick(3) : pick(31);
	s.gun.size = chance(5) ? 0 : 30 + pick(6);
	s.gun.state = chance(60) ? CWeapon::eReload : 0;
	s.gun.left = chance(20) ? 0 : real(0, 3);
	s.is_ready = chance(80);
	s.has_sense = chance(70);
	s.m_best_item_to_kill = chance(80) ? (CInventoryItem*)&s.gun : nullptr;
	s.group.resize(pick(4));
	s.is_alive = s.memories.is_alive = chance(97);
	s.form.c = near_to(s.form.c, chance(5) ? 9 : .3f);
	s.memories.the_enemy = chance(70) ? &enemies[pick(2)] : nullptr;
	s.memories.sees = chance(50);
	sees_all = chance(50);
	const Fvector middle = m.m_current.cover() ? m.m_current.cover()->object().form.c : s.form.c;
	for (CGameObject* o : {(CGameObject*)&enemies[0], (CGameObject*)&enemies[1], (CGameObject*)&thing})
		if (chance(20))
		{
			o->form.identity();
			o->form.c = near_to(middle, chance(20) ? 3 : 30);
			auto& i = s.memories.all[o];
			i.m_visual_info = chance(40);
			i.m_sound_info = chance(20);
			i.m_hit_info = chance(20);
			i.m_object_params.m_position = near_to(o->form.c, 5);
		}
	s.memories.sees &= !!s.memories.all[s.memories.the_enemy].m_visual_info;
#ifdef XR_USE_RUST
	tell_rust(s);
#endif
	m.m_check_can_kill_enemy = chance(50);
	m.m_default_behaviour = chance(50);
	m.m_combat_behaviour = chance(20);
	if (chance(5))
	{
		CScriptCallbackEx<void> script;
		script.is_set = chance(50);
		m.target_selector(script);
	}
	if (chance(20))
	{
		m.idle_min_time(real(0, 3));
		m.idle_max_time(real(0, 9));
		m.lookout_min_time(real(0, 3));
		m.lookout_max_time(real(0, 9));
	}

	if (s.on_hit && chance(4))
	{
		SHit hit = {somebody(), real(0, 2), vector(1), u16(pick(30))};
		const auto told = s.on_hit;
		note("hit %d", told(&hit));
	}

	m.update(pick(50));

	RigAnimations& a = s.animations;
	a.playing.timeTotal = real(.5f, 2);
	a.playing.timeCurrent = chance(15) ? 0 : a.playing.timeCurrent + real(0, .3f);
	if (m.m_current.cover())
		m.distance = _max(m.distance, m.m_apply_loophole_direction_distance);
	// The game crashes if he only walks since he came in, and is asked for his animation again
	static bool was_animated;
	was_animated &= !a.is_new;
	if (a.selector && (a.is_new || was_animated) && !would_crash(m))
	{
		a.is_new = false;
		bool is_moving = false;
		const auto selector = a.selector;
		const MotionID next = selector(is_moving);
		note("plays %u, moves him %d", next.id, is_moving);
		was_animated |= next.id != 0;
		note("as fast as", a.playing.speed);
		if (!(next == a.playing.motionID))
			a.playing.timeCurrent = 0;
		a.playing.motionID = next;
		a.is_playing = next.id && chance(90);
		if (chance(25) && a.ended)
		{
			note("the animation ends");
			const auto ended = a.ended;
			ended();
		}
	}
	else
		a.is_playing = false;

	if (m.m_current.cover())
	{
		const Fvector p = near_to(m.m_current.cover()->object().form.c, 20);
		note("in range %d", m.in_current_loophole_range(p));
	}
	note("may hide at least", m.idle_min_time());
	note("may hide at most", m.idle_max_time());
	note("may look out at least", m.lookout_min_time());
	note("may look out at most", m.lookout_max_time());
	note("turns his head by", m.m_head.speed);
	if (chance(5))
		m.m_head.speed = real(0, 3);
	s.eyes.tell();
	const cover& c = *covers[pick(covers.size())];
	const auto all = holes(c);
	const loophole& h = *all[pick(all.size())];
	const Fvector p = near_to(c.object().form.c, 12);
	note("in range %d, in view %d, dangerous %d, %d, inside %d", c.is_position_in_range(h, p), c.is_position_in_fov(h, p), c.is_position_in_danger_fov(h, p),
	     c.is_combat_cover(), c.object().inside(chance(30) ? vector(6) : p));
	float value = 0;
	const loophole* const best = c.best_loophole(p, value, chance(20), chance(50));
	note("the best there is %s, %.9g", best ? *best->id() : "none", value);
	compare(m);
	note(m.m_current);
	note("wants %s %s", *m.m_target.cover_id(), text_of(m.m_target.m_cover_loophole_id));
	note("moves then by %d", m.m_target.m_movement_type);
	for (LPCSTR stop : stops(m))
		note("  by %s", stop);
	if (const auto* const next = next_step(m))
	{
		note("  first with %s, body %d", *next->animation_id(), next->body_state());
		note("  from", next->position());
	}
}
