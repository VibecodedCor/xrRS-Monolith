// Plays a stalker who looks around, turns, aims and shoots: `rig <seed> <steps>`.
// All angles, bones and decisions go to stdout, bit by bit, to be compared between modes.
#include "game.h"
#include "sight_manager.h"
#include "main.h"
#include "_settings.h"

Fmatrix Fidentity;
static CAI_Space the_ai;
static CLevel the_level;
CAI_Space& ai() { return the_ai; }
CLevel& Level() { return the_level; }
float g_ai_fire_range_extension = 2.5f, g_ai_fire_max_height_diff = 2.f, g_ai_fire_min_dist = 2.5f;
u32 g_ai_fire_make_sense_interval = 10000;
float g_aim_predict_time = .4f;
#ifdef XR_USE_RUST
float g_ai_aim_min_speed = .24f, g_ai_aim_min_angle = PI_DIV_8 / 2.f, g_ai_aim_max_angle = PI_DIV_4;
#endif

static void note(LPCSTR what, const float* v, int count)
{
	printf("%s", what);
	for (int i = 0; i < count; ++i)
		printf(" %08x", *(const u32*)&v[i]);
	putchar('\n');
}
static void note(LPCSTR what, const Fvector& v) { note(what, &v.x, 3); }
static void note(LPCSTR what, const SRotation& r) { note(what, &r.yaw, 3); }
static void note(LPCSTR what, const Fmatrix& m) { note(what, &m._11, 16); }

static CAI_Stalker* npc;
static CActor player;
static CAI_Stalker other;
static CGameObject thing;
static CGameObject* const all[] = {&player, &other, &thing};
static CWeapon gun;
static CMissile grenade;
static CInventoryItem knife;

// What is called differently since Rust has the looks
#if __has_include("xr_rs_looks.h")
static void add_look(u32 id, float weight, u32 lasts, const CSightAction& look) { npc->sight().add_action(id, weight, lasts, look); }
static void set_vector(u32 id, const Fvector& to) { npc->sight().set_vector3d(id, to); }
static bool is_reached() { return npc->sight().target_reached(); }
#else
static void add_look(u32 id, float weight, u32 lasts, const CSightAction& look)
{
	auto* const action = new CSightControlAction(weight, lasts, look);
	action->m_start_time = 0; // never set
	npc->sight().add_action(id, action);
}
static void set_vector(u32 id, const Fvector& to) { npc->sight().action(id).set_vector3d(to); }
static bool is_reached() { return npc->sight().current_action().target_reached(); }
#endif
#ifdef XR_USE_RUST
// ---- what Rust knows ----
#define RIG_PLACES(object) place(&object.form.c), place(&object.moments)
#include "_known.h"
#include "xr_rs_stalker_shots.h"
CDangerObject::~CDangerObject() {}
const Fvector& rig_place(const CObject* object) { return object->Position(); }
float rig_middle(const CObject* object)
{
	Fvector middle;
	object->Center(middle);
	return middle.y;
}
const CEntityAlive* rig_find(u16 id) { return id == player.id ? (const CEntityAlive*)&player : &other; }
xr_rs_stalker::Himself::Himself(CAI_Stalker& object) : call(*object.mind)
{
	own.mind = call.mind.get();
	own.mind_game = &call.host;
	own.fighter = object.fighter();
	own.moves = object.movement().rust();
	own.looks = object.sight().rust();
	own.squad = nullptr;
	own.head = &object.movement().m_head;
	own.body = &object.movement().m_body;
	own.notes = own.above = nullptr;
	own.journey = object.movement().journey();
	own.now = Device.dwTimeGlobal;
}
const xr_rs_nav_level& CLevelGraph::rust_view() const
{
	static const u32 all_of_them = 255;
	static const xr_rs_nav_level view = {&header, all, &all_of_them, ROW, ROW, ROW - 1, ROW - 1, nullptr};
	return view;
}
void CStalkerMovement::tell_rust() const
{
	struct Way { const RigPoint* points; const void* velocities; u32 count, velocity_count, at; char more[1000]; }; // how SSmoothWay begins
	static Way way = {};
	way.points = the_detail.points.data();
	way.count = the_detail.points.size();
	way.at = the_detail.point;
	m_journey->smooth = (SSmoothWay*)&way;
	m_journey->speed = the_speed;
	static void* const some = calloc(1, 4096); // nobody looks what is in the cover
	stalker_movement_params& now = *xr_rs_stalker_moves_now(m_moves);
	now.m_body_state = body;
	now.m_movement_type = pace;
	xr_rs_stalker_orders_set_cover(&now, nullptr, is_in_cover && !is_entering ? (const xr_rs_smart_cover*)some : nullptr);
	xr_rs_stalker_moves_visit(m_moves)->is_entering = is_in_cover && is_entering;
}
void CAI_Stalker::tell_rust()
{
	const auto tell = [&](XrRsStalkerSetting which, float value) { set(which, *(const u32*)&value); };
	tell(XrRsStalkerSetting::AimMinSpeed, min_speed);
	tell(XrRsStalkerSetting::AimMinAngle, min_angle);
	tell(XrRsStalkerSetting::AimMaxAngle, max_angle);
	tell(XrRsStalkerSetting::AimPredictTime, predict_time);
	static xr_rs_npc_squad* shared = nullptr;
	if (!mind)
		mind = new CNpcMind(this, this);
	xr_vector<RigKnown> known;
	if (const CEntityAlive* const enemy = the_memory.the_enemy)
	{
		const u32 now = Device.dwTimeGlobal;
		const bool was_seen = the_memory.seen != u32(-1);
		const RigKnown::Moment seen = {the_memory.seen, the_memory.seen, the_memory.remembered}, hit = {now, now, the_memory.remembered};
		if (the_memory.remembers)
			known.push_back({enemy, was_seen, the_memory.sees, !was_seen, seen, hit});
	}
	rig_know(*mind, shared, known); // he forgets everything else
	mind->m_rust->enemy = the_memory.the_enemy;
	mind->m_rust->last_look = the_memory.last_look;
}
#endif
static int looks; // how many of them take turns

static float angle()
{
	static const float some[] = {0, PI, -PI, PI_DIV_2, -PI_DIV_2, PI_MUL_2, -PI_MUL_2, .0000001f, 3.1415925f};
	return chance(25) ? some[pick(9)] : chance(5) ? real(-20, 20) : real(-PI, PI);
}
static u32 one_of(std::initializer_list<u32> l) { return l.begin()[pick(u32(l.size()))]; }
static Fvector vector(float size) { return Fvector().set(real(-size, size), real(-size, size), real(-size, size)); }
static Fvector near_to(const Fvector& v, float size) { return Fvector().add(v, vector(size)); }

u32 CLevelGraph::check_position_in_direction(u32 from, const Fvector& start, const Fvector& finish) const
{
	// check_position_in_direction_slow, as it was in C++. The cells are where chance has put them, so it may go round for ever:
	// Rust gives up
	const auto middle = [](u32 xz) { return Fvector2().set(float(xz / ROW) * 16.f - 56.f, float(xz % ROW) * 16.f - 56.f); };
	if (inside(vertex(from), finish))
		return from;
	const Fvector2 way = {finish.x - start.x, finish.z - start.z}, start_2d = {start.x, start.z}, half = {8, 8};
	const auto apart = [&](const Fvector2& p) { return _sqr(p.x - finish.x) + _sqr(p.y - finish.z); };
	u32 last = u32(-1);
	float best = apart(middle(vertex(from)->xz));
	for (int n = 0; n < 100; ++n)
	{
		u32 next = 0, i = 0;
		for (; i < 4; ++i)
		{
			next = vertex(from)->link(i);
			if (next == last || !valid_vertex_id(next))
				continue;
			Fbox2 box;
			box.min = box.max = middle(vertex(next)->xz);
			box.grow(half);
			if (!box.pick_exact(start_2d, way))
				continue;
			if (inside(vertex(next), finish))
				return next;
			const float now = apart(Fvector2().add(box.min, box.max).mul(.5f));
			if (now > best)
				continue;
			best = now;
			break;
		}
		if (i == 4)
			return u32(-1);
		last = from;
		from = next;
	}
	return u32(-1);
}
void CAI_Stalker::feel_vision_get(xr_vector<CObject*>& seen)
{
	seen.clear();
	for (CGameObject* o : all)
		if (sees_the_point || o == &thing)
			seen.push_back(o);
}
void RigSpace::RayQuery(collide::rq_results&, collide::ray_defs& ray, BOOL (*meets)(collide::rq_result&, LPVOID), LPVOID to, void*, CObject*)
{
	note("shot from", ray.start);
	note("shot to", ray.dir);
	float range = 0;
	for (int n = pick(5); n > 0; --n)
	{
		collide::rq_result r;
		range += real(0, ray.range / 4);
		r.range = range;
		r.element = chance(20) ? 10 : pick(11);
		r.O = chance(55) ? nullptr : all[pick(3)];
		if (!meets(r, to))
			break;
	}
}

static void place(CGameObject& o)
{
	Fmatrix& m = o.form;
	m.setHPB(angle(), chance(80) ? 0 : real(-1, 1), chance(90) ? 0 : real(-1, 1));
	m.c = vector(chance(30) ? 3 : 40);
	if (chance(5))
		m.c = npc->form.c;
	if (chance(30))
		m.c.mad(npc->form.c, vector(1).normalize_safe(), real(4, 7));
	if (chance(5))
		m.c.set(npc->form.c.x, npc->form.c.y + 3, npc->form.c.z);
	o.middle.set(real(-.1f, .1f), real(.5f, 1), real(-.1f, .1f));
}
static void walk(CGameObject& o)
{
	if (chance(20))
		place(o);
	else if (chance(60))
		o.form.c = near_to(o.form.c, chance(20) ? .0004f : chance(50) ? .04f : 1.f);
	if (chance(10))
		o.moments.clear();
	if (chance(80))
		o.moments.push_back({Device.dwTimeGlobal - (chance(50) ? 0 : pick(40)), o.form.c});
	if (o.moments.size() > 1 && (chance(10) || o.moments.back().dwTime < o.moments[o.moments.size() - 2].dwTime))
		o.moments.back().dwTime = o.moments[o.moments.size() - 2].dwTime;
	o.aims_at_center = chance(40);
}
static void pose(IKinematics& k)
{
	for (int i = 0; i < BoneCount; ++i)
	{
		k.local[i].setHPB(real(-1, 1), real(-1, 1), real(-1, 1));
		k.local[i].c = vector(.3f);
		if (i == 2 && chance(5))
			k.local[i].setHPB(0, 0, 0), k.local[i].c.set(0, 0, 0);
		if (i == 6 && chance(5)) // both hands at one place
			k.local[i].c = k.local[5].c;
	}
}

void set_up()
{
	Fidentity.identity();
	Device.dwTimeGlobal = 1000; // nobody saw anything at 0
	npc = new CAI_Stalker();
	npc->id = 10;
	player.id = pick(2);
	other.id = 2 + pick(2);
	thing.id = 4;
	npc->visual.skeleton.whose = 10;
	for (CGameObject* o : all)
		o->visual.skeleton.whose = o->id;
	void* const memory = calloc(1, sizeof(CSightManager)); // the engine's own memory is not cleared, but then it is all set
	npc->the_sight = new(memory) CSightManager(npc);
	for (LPCSTR b : {"bone_spin", "bone_shoulder", "bone_head"})
		config.lines[b] = !strcmp(b, "bone_spin") ? "spin" : !strcmp(b, "bone_shoulder") ? "shoulder" : "bip01_head";
	config.lines["weapon_bone0"] = "weapon_bone0";
	config.lines["weapon_bone2"] = "weapon_bone2";
	config.set("position", vector(.3f));
	config.set("orientation", vector(chance(50) ? 10 : 180));
	config.set("fire_point", vector(1));
	if (chance(50))
		config.set("max_left_torso_angle", real(10, 180));
	if (chance(50))
		config.set("max_right_torso_angle", real(10, 180));
	place(*npc);
	for (CGameObject* o : all)
		place(*o);
	pose(npc->visual.skeleton);
	pose(player.visual.skeleton);
	pose(other.visual.skeleton);
	npc->controller.start.setHPB(angle(), 0, 0);
	npc->controller.start.c = npc->form.c;
	npc->sight().reload("stalker");
	npc->sight().reinit();
	npc->sight().enable(false);
	npc->moved_by = &npc->controller;
	npc->sight().enable(true); // sets all bones
	npc->moved_by = nullptr;
	npc->sight().setup(SightManager::eSightTypeCurrentDirection);
	npc->sight().update();
}

// Something to look at, in the order of the cases of make()
struct Wish
{
	u32 kind;
	bool torso, minds_path;
	Fvector to;
	CGameObject* at;
	CSightAction make() const
	{
		using namespace SightManager;
		switch (kind)
		{
		case 0: return CSightAction(eSightTypeCurrentDirection, torso);
		case 1: return CSightAction(eSightTypePathDirection, torso);
		case 2: return CSightAction(eSightTypeDirection, Fvector(to).normalize_safe(), torso);
		case 3: return CSightAction(eSightTypePosition, to, torso);
		case 4: return CSightAction(eSightTypeFirePosition, &to);
		case 5: return CSightAction(at, torso, false, minds_path);
		case 6: return CSightAction(eSightTypeCover, torso, minds_path);
		case 7: return CSightAction(eSightTypeSearch, torso, minds_path);
		case 8: return CSightAction(eSightTypeCoverLookOver, torso, minds_path);
		case 9: return CSightAction(at, torso, true);
		default: return CSightAction(eSightTypeAnimationDirection, torso);
		}
	}
};
static Wish wish(u32 kind)
{
	Wish wish = {kind, chance(50), chance(50), chance(5) ? npc->eye_matrix.c : vector(50), all[pick(3)]};
	if (chance(10)) // right where the first bone is that turns
	{
		const IKinematics& k = npc->visual.skeleton;
		k.local[0].transform_tiny(wish.to, k.local[1].c);
		npc->form.transform_tiny(wish.to);
	}
	return wish;
}

// Nobody walks and time runs, as when two shoot from covers
static bool is_calm()
{
	static const bool is_calm = chance(25);
	return is_calm;
}

// So long ago, or when the game began
static u32 before(u32 ago) { return Device.dwTimeGlobal - std::min(ago, Device.dwTimeGlobal - 1); }

static void look_somewhere()
{
	CSightManager& sight = npc->sight();
	static Wish last = wish(0);
	if (looks && chance(is_calm() ? 2 : 15)) // at one thing more
	{
		add_look(looks++ * 2 + 1, chance(50) ? 1.f : real(.1f, 4), pick(200000), wish(one_of({0, 1, 3, 5, 6, 7, 8, 9, 10})).make());
		return;
	}
	if (chance(is_calm() ? 90 : 20)) // at several things in turn
	{
		sight.clear();
		looks = 1 + pick(3);
		for (int i = 0; i < looks; ++i)
		{
			const Wish next = wish(is_calm() && !i ? 9 : one_of({0, 1, 3, 3, 3, 5, 6, 7, 8, 9, 9, 10}));
			if (!i)
				last = next;
			const float weight = chance(50) ? 1.f : real(.1f, 4);
			const u32 lasts = chance(50) ? 3000 : pick(is_calm() ? 20000 : 200000);
			add_look(i * 2 + 1, weight, lasts, next.make());
		}
		return;
	}
	looks = 0;
	if (chance(30)) // the same again, or nearly
	{
		if (chance(20))
			last.torso = !last.torso;
		if (chance(20))
			last.minds_path = !last.minds_path;
		if (chance(20))
			last.at = all[pick(3)];
		if (chance(20))
			last.to = near_to(last.to, chance(50) ? .0002f : .1f);
	}
	else
		last = wish(chance(40) ? 8 + pick(2) : pick(11));
	sight.setup(last.make());
}

void step()
{
	const u32 passed = is_calm() && chance(40) ? 1500 : chance(8) ? one_of({300, 1500, 3500}) : chance(10) ? pick(3000) : pick(60);
	Device.dwTimeGlobal += passed;
	Device.dwFrame++;
	const float delta = chance(5) ? 0.f : float(passed) / 1000.f;
	CStalkerMovement& movement = npc->the_movement;
	CSightManager& sight = npc->sight();
	if (chance(is_calm() ? 1 : 15))
		walk(*npc);
	for (CGameObject* o : all)
		if (chance(is_calm() ? 1 : 30))
			walk(*o);
	npc->eye_matrix = npc->form;
	npc->eye_matrix.c.y += 1.6f;
	if (chance(20))
		pose(npc->visual.skeleton);
	player.is_first_eye = chance(50);
	player.camera.vPosition = near_to(player.form.c, 2);
	player.is_alive = chance(90);
	other.is_alive = chance(80);
	npc->is_alive = chance(95);

	movement.the_speed = chance(50) ? 0 : real(0, 4);
	movement.pace = EMovementType(pick(3));
	movement.body = EBodyState(pick(2));
	movement.has_arrived = chance(50);
	movement.is_in_cover = chance(20);
	movement.is_entering = chance(40);
	if (chance(30))
	{
		auto& path = movement.the_detail.points;
		path.clear();
		for (int n = pick(5); n > 0; --n)
			path.push_back({path.size() && chance(10) ? path.back().position : vector(chance(5) ? 80 : 20)});
		movement.the_detail.point = path.empty() ? 0 : pick(path.size());
	}
	npc->the_place.vertex = pick(8);
	for (LevelGraph::CVertex& v : the_ai.graph.all)
	{
		static const u32 covers[] = {0, 0xffff, 0xf0f0, 0x0fff}; // where many directions are as open as others
		v.high = chance(50) ? covers[pick(4)] : pick(0x10000);
		v.low = pick(0x10000);
		v.xz = (2 + pick(4)) * CLevelGraph::ROW + 2 + pick(4);
		for (u32 i = 0; i < 4; ++i)
			v.link(i, chance(20) ? (1 << 26) - 1 : pick(9));
	}
	for (SBoneRotation* r : {&movement.m_body, &movement.m_head})
	{
		if (chance(5))
			r->current.yaw = angle();
		if (chance(5))
			r->current.roll = real(-1, 1);
		if (chance(5))
			r->current.pitch = real(-1, 1);
		if (chance(10))
			r->speed = chance(20) ? real(0, .3f) : real(0, 7);
	}
	if (chance(5))
		movement.m_body.target.yaw = angle();
	if (chance(3))
	{
		npc->min_speed = real(.05f, .5f);
		npc->min_angle = real(0, .5f);
		npc->max_angle = npc->min_angle + real(.01f, 1);
		npc->predict_time = real(0, 1);
		for (float* one : {&npc->min_speed, &npc->min_angle, &npc->max_angle, &npc->predict_time})
			if (chance(30))
				*one = -1;
		SET(g_ai_aim_min_speed, real(.05f, .5f));
		SET(g_ai_aim_min_angle, real(0, .5f));
		SET(g_ai_aim_max_angle, g_ai_aim_min_angle + real(.6f, 1));
		SET(g_aim_predict_time, real(0, 1));
		SET(g_ai_fire_range_extension, real(0, 10));
		SET(g_ai_fire_max_height_diff, real(0, 8));
		SET(g_ai_fire_min_dist, real(0, 20));
		SET(g_ai_fire_make_sense_interval, u32(pick(20000)));
		the_level.server_ahead = chance(50) ? 0 : int(pick(2000)) - 1000;
	}
	npc->aim_bone = chance(5) ? "bip01_head" : "";
	npc->target_of_bone = vector(30);
	npc->visible_point = vector(30);
	npc->sees_the_point = chance(80);

	npc->weapon = chance(80) ? &gun : nullptr;
	npc->the_inventory.item = chance(70) ? &gun : chance(30) ? nullptr : chance(50) ? (PIItem)&grenade : &knife;
	gun.fire_point = near_to(npc->form.c, 2);
	gun.fire_way = vector(1);
	gun.kind = pick(12);
	gun.slot = pick(6);
	npc->the_animation.scripts.resize(chance(10));
	npc->the_animation.is_global = chance(10);
	npc->the_animation.is_due = chance(20);
	npc->the_animation.forward = chance(15);
	npc->the_animation.backward = chance(15);
	npc->shakes.active = chance(40);
	npc->is_exact = chance(30);
	npc->hands = pick(32);
	npc->is_wounded = chance(5);
	RigMemory& memory = npc->the_memory;
	memory.the_enemy = chance(80) ? (chance(50) ? (CEntityAlive*)&player : &other) : nullptr;
	memory.sees = chance(40);
	memory.remembers = chance(70);
	memory.remembered = near_to(npc->form.c, chance(50) ? 4 : 40);
	memory.seen = chance(20) ? u32(-1) : before(chance(10) ? 10000 : pick(14000));
	if (memory.seen == u32(-1))
		memory.sees = false;
	else
		memory.remembers = true;
	memory.last_look = chance(50) ? before(pick(14000)) : memory.seen;
	memory.sees_right_now = memory.sees && memory.seen >= memory.last_look;
	memory.own = npc;
	memory.threshold = chance(20) ? .5f : real(0, 1);
	npc->the_brain.is_ready = chance(90);
	npc->the_brain.action = chance(80) ? StalkerDecisionSpace::eWorldOperatorCombatPlanner : 3;
	npc->the_brain.fight.id = one_of({17, 18, 19, 21, 22, 23, 24, 25, 26, 29, 37, 39, 45, 46, 12, 20, 34, 27, 28, 35, 33, 36});
	npc->the_group.fights = chance(80);
	npc->the_group.is_group = chance(80);
	npc->throw_from() = near_to(npc->form.c, 2);
	npc->throw_velocity() = vector(20);
	npc->moved_by = chance(15) ? &npc->controller : nullptr;
	npc->controller.blends = chance(50);
	npc->held_by = chance(10) ? (CObject*)&other : nullptr;

#ifdef XR_USE_RUST
	movement.tell_rust();
	npc->tell_rust();
#endif

	if (chance(3))
		sight.enable(!sight.enabled());
	if (chance(30))
	{
		static const shared_str motion = "aim";
		const auto frame = chance(50) ? CSightManager::animation_frame_start : CSightManager::animation_frame_end;
		if (chance(30))
			sight.bone_aiming();
		else
			sight.bone_aiming(motion, frame, chance(50) ? CSightManager::aiming_weapon : CSightManager::aiming_head);
	}
	bool is_new = false; // where to look is only known after an update
	if (sight.enabled())
	{
		if (is_new = chance(is_calm() ? 1 : 6))
			look_somewhere();
		if (chance(1))
			sight.remove_links(all[pick(3)]);
	}
	if (chance(1)) // begins a new life
	{
		sight.reinit();
		looks = 0;
		is_new = true;
		look_somewhere();
	}
	if (looks && chance(20)) // as with an enemy who walks
		set_vector(pick(looks) * 2 + 1, vector(50));
	if (is_new || chance(85))
	{
		sight.update();
		note("turns in place %d", sight.turning_in_place());
	}
	for (int i = pick(3); i > 0; --i)
		sight.Exec_Look(delta);
	const CSightAction& look = sight.current_action();
	note("looks: %d, at %d, reached %d", look.sight_type(), look.object_to_look() ? look.object_to_look()->ID() : -1, is_reached());
	if (look.sight_type() == SightManager::eSightTypePosition || look.sight_type() == SightManager::eSightTypeDirection)
		note("looks at", look.vector3d());
	if (look.object_to_look())
		note("which is at", sight.object_position());
	float yaw = 0, pitch = 0;
	const bool walks = sight.GetDirectionAngles(yaw, pitch);
	note("walks %d", walks);
	note("towards", Fvector().set(yaw, pitch, 0));
	note("body", movement.m_body.current);
	note("body to", movement.m_body.target);
	note("head", movement.m_head.current);
	note("head to", movement.m_head.target);
	note("spine", sight.current_spine_rotation());
	note("shoulder", sight.current_shoulder_rotation());
	note("head bone", sight.current_head_rotation());
	note("stands", npc->form);
	note("aims from", &npc->visual.animated.blend.timeCurrent, 1); // of the animation
	npc->form.k.normalize_safe();

	Fvector from = {}, way = {};
	npc->g_fireParams(nullptr, from, way);
	note("fires from", from);
	note("fires to", way);
	note("zoom %d, sense %d", npc->zoom_state(), npc->fire_make_sense());
	note("could hit an enemy %d, a member %d", npc->can_kill_enemy(), npc->can_kill_member());
	const float distance = npc->pick_distance();
	note("as far as", &distance, 1);
	npc->throw_target() = vector(20);
	npc->compute_throw_miss(pick(8));
	note("draws %d", ::Random.randI(1000));
	note("throws to", npc->throw_target());
	note("shows a wound %d, cries %d", npc->critical_wound_external_conditions_suitable(), npc->can_cry_enemy_is_wounded());
}
