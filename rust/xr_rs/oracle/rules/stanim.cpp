// Has a stalker stand, walk, run, fight, talk, get hurt and follow scripts while his animations end and
// blend: `rig <seed> <steps>`. All that is played for him and what is
// remembered about it goes to stdout, to be compared between modes.
//
// In 2 of 1000 scenes of 400 steps (359, 637) the original goes on with the choice of another model: the lists of the new
// one lie where those of the old one were, and it only compares addresses. With a free() that does nothing they are the same.
#include "game.h"
#include "main.h"
#include <thread>

RigAI the_ai;
RigAI& ai() { return the_ai; }
static CUIGameSP screen;
static CUIGameCustom other_screen;
static RigTalk talk;
static int screens = 1; // 0: there is none, 1: the one with the talk, 2: another one
CUIGameCustom* CurrentGameUI() { return screens == 0 ? nullptr : screens == 1 ? &screen : &other_screen; }
extern int g_npc_relaxed_idle_mode;

const int IKinematicsAnimated::file_names[4] = {};
static IKinematicsAnimated models[4];
static int model_now;
#define model models[model_now]

static CAI_Stalker npc;
static CInventoryOwner somebody;
static CWeapon weapon;
static CMissile grenade;
static CInventoryItem bread;
static bool breaks; // a script goes wrong

#ifdef XR_USE_RUST
void CAI_Stalker::tell_rust()
{
	stalker_movement_params& now = *xr_rs_stalker_moves_now(legs.m_moves);
	now.m_body_state = legs.body;
	now.m_mental_state = legs.mental;
	now.m_movement_type = legs.move;
	float speeds[19];
	for (u32 i = 0; i < 19; ++i) speeds[i] = legs.table(i);
	xr_rs_stalker_moves_pretend(legs.m_moves, speeds);
	eyes.m_rust->turning_in_place = eyes.turning;
	xr_rs_stalker_hands_pretend(m_hands, doing);
}
#endif

static u32 raw(float x) { return *(const u32*)&x; }
void note_at(LPCSTR what, const Fmatrix& m) { note("  %s %08x %08x %08x %08x", what, raw(m.i.x), raw(m.c.x), raw(m.c.y), raw(m.c.z)); }

CBlend* IKinematicsAnimated::play(LPCSTR how, int part, MotionID m, bool mix, PlayCallback f, void* who)
{
	note("%s %d: %s, mix %d, told %d", how, part, name(m), mix, f != nullptr);
	if (chance(4)) // not for this part, or there is no room
		return nullptr;
	const int number = int(blends.size());
	blends.push_back({chance(30) ? 1.f : real(0.f, 1.f), chance(20) ? 0.f : real(0.f, 2.f), real(.2f, 2.f), who, f, number});
	return &blends.back();
}

static CStalkerAnimationPair* pairs(int i)
{
	auto& all = npc.animation();
	CStalkerAnimationPair* const p[] = {&all.m_global, &all.m_head, &all.m_torso, &all.m_legs, &all.m_script};
	return p[i];
}

static void end(CBlend* b)
{
	if (b->Callback)
		b->Callback(b);
}

// `beside`: the bones are worked out on another thread, and what ends there counts when he is updated the next time, which
// comes right after. The original is told just before that, one part after the other.
static void time_goes_on(bool beside)
{
	CBlend* over[5] = {};
	for (int i = 0; i < 5; ++i)
		if (CBlend* b = pairs(i)->blend())
		{
			b->timeCurrent += real(0.f, .3f);
			b->blendAmount = std::min(1.f, b->blendAmount + real(0.f, .5f));
			if ((b->timeCurrent > b->timeTotal && chance(60)) || chance(5))
			{
				note("animation %d is over", b->number);
				if (beside)
					over[i] = b;
				else
					end(b);
			}
		}
	const auto tell = [&] { std::for_each(over, over + 5, [](CBlend* b) { if (b) end(b); }); };
#ifdef XR_USE_RUST
	if (beside)
		std::thread(tell).join();
#else
	tell();
#endif
}

void IKinematicsAnimated::UpdateTracks()
{
	note("tracks");
	if (chance(50))
		time_goes_on(false);
}

static LPCSTR const bodies[] = {"cr_", "norm_", "dmg_norm_", 0};
static LPCSTR const hand_actions[] = {"draw_", "attack_", "drop_", "holster_", "reload_", "pick_", "aim_", "walk_", "run_", "idle_",
	"prepare_", "strap_", "unstrap_", "look_beack_ls_", "look_beack_rs_", "escape_", 0};
static LPCSTR const ways_to_move[] = {"walk_", "run_", "escape_", 0};
static LPCSTR const directions[] = {"fwd_", "back_", "ls_", "rs_", "0", 0};
static LPCSTR const in_place[] = {"idle_0", "idle_1", "turn_right_0", "turn_left_0", "turn_right_1", "turn_left_1", "jump_begin", "jump_idle", "jump_end", "jump_end_1", 0};
static LPCSTR const wounds[] = {"head_", "torso_", "hend_left_", "hend_right_", "legs_left_", "legs_right_"};

// The model has most of the animations. Those that the engine takes without a look are always there.
static void make_model()
{
	const auto add = [](const std::string& name, bool on_top = false)
	{
		(on_top ? model.on_top : model.places)[name] = u16(model.names.size());
		model.names.push_back(name);
		model.kinds.push_back({u16(pick(MAX_PARTS)), u16((chance(50) ? esmSyncPart : 0) | (chance(15) ? esmRootMover : 0))});
	};
	const auto several = [&](const std::string& name, int count) 
	{
		for (int i = 0; i < count; ++i)
			add(name + std::to_string(i), chance(5));
		if (chance(20)) // one is missing, but there are more
			add(name + std::to_string(count + 1));
		if (chance(5)) // nobody looks that far
			add(name + "12");
	};
	model.files.assign(1 + pick(2), 0);
	for (int& file : model.files)
		file = pick(4);
	for (LPCSTR const* s = bodies; *s; ++s)
	{
		const std::string state = *s;
		for (int w = 0; w < 11; ++w)
			for (int a = 0; hand_actions[a]; ++a)
				several(state + "torso_" + std::to_string(w) + "_" + hand_actions[a], a == 6 ? (chance(60) ? 7 : 4 + pick(3)) : a == 9 ? 2 + pick(3) : a == 1 ? 4 : a == 4 ? 3 : 2 + pick(3));
		for (LPCSTR const* m = ways_to_move; *m; ++m)
			for (LPCSTR const* a = directions; *a; ++a)
				several(state + *m + *a, 2);
		for (LPCSTR const* p = in_place; *p; ++p)
			if (chance(85))
				add(state + *p);
		for (LPCSTR g : {"damage_", "escape_", "dead_stop_", "hello_", "panic_stand_"})
			several(state + g, 2 + pick(4));
		for (LPCSTR slot : {"1", "2", "3"})
			for (LPCSTR w : wounds)
				several(state + slot + "_critical_hit_" + w, 1 + pick(5));
	}
	add("head_idle_0");
	add("head_talk_0");
	several("script_", 6);
}

// Turning bones towards what he looks at belongs to another file
void CStalkerAnimationManager::assign_bone_callbacks() { note("bones"); }
void CStalkerAnimationManager::clear_unsafe_callbacks() { note("bones as usual"); }

void set_up()
{
	screen.TalkMenu = &talk;
	for (model_now = 4; model_now;)
	{
		--model_now;
		make_model();
	}
	for (int i = 1; i < 4; ++i) // those with the same files have the same animations
		for (int k = 0; k < i; ++k)
			if (models[i].files == models[k].files)
			{
				models[i] = models[k];
				break;
			}
	npc.skeleton = &model;
	npc.crouch = int(pick(3)) - 1;
	npc.id = u16(pick(100));
	npc.place.identity();
	npc.place.c.set(1.f, 2.f, 3.f);
	npc.weights = {chance(30) ? 0.f : 40.f, 10.f, 0.f, 25.f};
	npc.weights.resize(1 + pick(4));
	npc.m_all.push_back(&weapon);
#ifdef XR_USE_RUST
	std::string weights;
	for (float w : npc.weights)
		weights += (weights.empty() ? "" : ",") + std::to_string(int(w));
	xr_rs_stalker_fighter_begin(npc.fighter(), weights.c_str());
	npc.tell_rust();
#endif
	npc.listener.f = []
	{
		note("the script is told");
		if (breaks)
		{
			breaks = false;
			throw 5;
		}
	};
	g_npc_relaxed_idle_mode = pick(3);
	npc.m_animation = new CStalkerAnimationManager(&npc);
	auto& all = npc.animation();
#ifndef XR_USE_RUST
	all.m_previous_speed_direction = eMovementDirectionForward; // the engine leaves these as they are
	all.m_call_global_callback = false;
#endif
	all.reinit();
	all.reload();
}

static float some_angle(float near_to)
{
	const float exact[] = {0.f, PI_DIV_4, -PI_DIV_4, PI - PI_DIV_4, PI_DIV_2, PI, .0005f, .001f, .002f};
	return chance(30) ? near_to + exact[pick(9)] : chance(50) ? near_to + real(-.01f, .01f) : real(-7.f, 7.f);
}

// After this seed the engine's next number is 0
static u32 no_chance()
{
	static u32 seed = 0;
	for (CRandom r; !seed; seed = r.randF() == 0.f ? seed : 0)
	{
		static u32 next = 0;
		r.seed(seed = ++next);
	}
	return seed;
}

// How he moves and what he holds
static void change_him()
{
	auto& legs = npc.legs;
	if (chance(25))
	{
		legs.mental = EMentalState(pick(3));
		legs.body = legs.mental == eMentalStateFree || chance(60) ? eBodyStateStand : eBodyStateCrouch;
	}
	if (chance(25))
	{
		legs.move = EMovementType(pick(3));
		const float speeds[] = {0.f, .00000005f, .0000001f, .0009f, .001f, .0011f, 1.f, 3.f};
		legs.now = legs.move == eMovementTypeStand && chance(80) ? 0.f : speeds[chance(70) ? 6 + pick(2) : pick(8)];
		legs.wanted = chance(10) ? 0.f : real(.1f, 3.f);
	}
	if (chance(30))
		legs.m_body.current.yaw = real(-3.f, 3.f);
	if (chance(50))
		legs.m_body.current.yaw = chance(50) ? legs.m_body.target.yaw : legs.m_body.current.yaw + real(-.5f, .5f);
	if (chance(20))
		legs.m_body.target.yaw = some_angle(legs.m_body.current.yaw);
	if (chance(30))
		legs.m_head.current.yaw = some_angle(-npc.eyes.yaw);
	if (chance(30))
		legs.m_head.target.yaw = some_angle(legs.m_body.current.yaw);
	if (chance(20)) // often behind him, so that he looks back
		npc.eyes.yaw = -some_angle(legs.m_body.current.yaw + (chance(60) ? PI : 0.f));
	npc.eyes.turning = chance(40);

	if (chance(10) && !npc.hurt)
	{
		CInventoryItem* const items[] = {nullptr, &weapon, &weapon, &weapon, &weapon, &grenade, &bread};
		npc.active = items[pick(7)];
		weapon.slot = chance(60) ? 2 : pick(11);
		grenade.slot = 6 + pick(3);
		weapon.strapped = chance(10);
	}
	if (chance(25))
	{
		weapon.state = chance(60) ? u32(CHudItem::eIdle) : pick(10);
		const u32 stages[] = {0, 1, 2, 4};
		weapon.stage = stages[pick(4)];
		grenade.state = pick(10);
	}
	if (chance(25))
	{
		using namespace ObjectHandlerSpace;
		const u32 most[] = {eWorldOperatorFire1, eWorldOperatorFire2, eWorldOperatorAim1, eWorldOperatorAim2, eWorldOperatorAimingReady1,
			eWorldOperatorAimingReady2, eWorldOperatorQueueWait1, eWorldOperatorQueueWait2, eWorldOperatorStrapping, eWorldOperatorUnstrapping,
			eWorldOperatorStrapping2Idle, eWorldOperatorUnstrapping2Idle};
		npc.doing = chance(75) ? most[pick(12)] : pick(36);
	}
	if (chance(10))
		npc.animation().special_danger_move(chance(50));

	if (chance(10)) // wounds need a weapon with one of three ways to hold it
	{
		npc.hurt = !npc.hurt && chance(50);
		if (npc.hurt)
		{
			npc.active = &weapon;
			weapon.slot = 1 + pick(3);
			npc.m_critical_wound_type = 4 + pick(6);
		}
	}
	if (chance(20))
	{
		npc.mouth.count = pick(2);
		npc.mouth.type = chance(50) ? u32(StalkerSpace::eStalkerSoundMaskMovingInDanger) : ~u32(StalkerSpace::eStalkerSoundMaskMovingInDanger);
		screens = chance(80) ? 1 : pick(3);
		talk.shown = chance(50);
		talk.speaks = chance(50);
		talk.other = chance(60) ? static_cast<CInventoryOwner*>(&npc) : &somebody;
	}
	npc.alive = !chance(2);
	npc.drives = chance(3);
	npc.listener.is_there = chance(70);
	breaks = chance(2);
	if (chance(10))
		npc.is_moved = !npc.is_moved;
}

// What others do with his animations
static void meddle()
{
	auto& all = npc.animation();
	if (chance(6))
	{
		const std::string name = "script_" + std::to_string(pick(7));
		if (chance(50))
			all.add_script_animation(name.c_str(), chance(50), chance(40));
		else
			all.add_script_animation(name.c_str(), chance(50), Fvector().set(real(-5, 5), 0, 1), Fvector().set(real(-90, 90), 10, 0), chance(50));
	}
	if (chance(2))
		all.clear_script_animations();
	if (chance(5))
	{
		CStalkerAnimationManager::AnimationSelector selector;
		if (chance(40))
			selector.f = [](bool& moves)
			{
				note("selects, %d so far", moves);
				moves = chance(50);
				return chance(30) ? MotionID() : MotionID(0, u16(pick(u32(model.names.size()))));
			};
		all.global_selector(selector);
	}
	if (chance(5))
	{
		CStalkerAnimationManager::AnimationCallback callback;
		if (chance(50))
			callback.f = [] { note("the end of the whole one is told"); };
		all.global_callback(callback);
	}
	if (chance(10))
	{
		const int which = pick(4);
		CStalkerAnimationPair::CALLBACK_ID callback;
		callback.id = 1 + pick(2);
		callback.f = [=] { note("part %d is over, %d is told", which, callback.id); };
		if (pairs(which)->callback(callback))
			pairs(which)->remove_callback(callback);
		else
			pairs(which)->add_callback(callback);
	}
	if (chance(3))
		pairs(pick(4))->reset();
	if (chance(3))
		all.play_delayed_callbacks();
	if (chance(3))
	{
		if (chance(60))
			all.global().target_matrix(Fvector().set(real(-5, 5), 1, 0), Fvector().set(chance(50) ? 1.f : -1.f, 0, 0));
		else
			all.global().target_matrix();
	}
	if (chance(3)) // as mounted guns do
		all.torso().animation(MotionID(0, u16(pick(u32(model.names.size())))));
	if (chance(3))
		all.global().make_inactual();
	if (chance(3))
	{
		bool moves = chance(50);
		const MotionID motion = all.assign_global_animation(moves);
		note("for the whole body: %s, %d", model.name(motion), moves);
	}
	if (chance(2)) // another suit, or the next level
	{
		if (chance(30))
#ifdef XR_USE_RUST
			xr_rs_stalker_animations_forget_models();
#else
			stalker_animation_data_storage().clear();
#endif
		model_now = pick(4);
		npc.alive = chance(80);
		npc.skeleton = &model;
		if (npc.crouch == -1) // the original does not choose how to crouch again, and reads in front of a list
			all.reinit();
		all.reload();
	}
	if (chance(1))
		all.reinit();
}

void step()
{
	auto& all = npc.animation();
	const u32 exact[] = {0, 1, 500, 501}; // at the very moment, and just after what he waits for
	Device.dwTimeGlobal += chance(30) ? exact[pick(4)] : pick(300);
	change_him();
#ifdef XR_USE_RUST
	npc.tell_rust();
#endif
	if (chance(5)) // just as much as makes a difference
		npc.legs.m_body.target.yaw = (npc.legs.m_body.current.yaw = 0.f) + EPS_L;
	if (chance(10))
		Random.seed(no_chance());
	meddle();
	time_goes_on(true);
	all.update();
	for (int i = 0; i < 5; ++i)
	{
		const auto& p = *pairs(i);
		note("part %d: %s, %d, %d", i, model.name(p.animation()), p.actual(), p.blend() ? p.blend()->number : -1);
		if (p.blend())
			note("  at %08x", raw(p.blend()->timeCurrent));
	}
#ifdef XR_USE_RUST
	const auto& mind = all.m_state.mind;
	const u32 remembered[] = {mind.current_direction, mind.target_direction, mind.speed_direction, mind.direction_start, mind.change_direction_time,
		mind.looking_back, u32(mind.crouch), mind.stands_still, raw(mind.previous_speed), raw(mind.target_speed), raw(mind.last_speed),
		mind.special_danger_move, all.m_state.has_script_ended, all.m_state.has_whole_ended, all.m_state.is_script_new, all.script_animation_count(),
		all.script_animation_uses_hands()};
#else
	const auto& scripts = all.m_script_animations;
	const u32 remembered[] = {u32(all.m_current_direction), u32(all.m_target_direction), u32(all.m_previous_speed_direction), all.m_direction_start,
		all.m_change_direction_time, u32(all.m_looking_back), u32(all.m_crouch_state), all.m_no_move_actual, raw(all.m_previous_speed), raw(all.m_target_speed),
		raw(all.m_last_non_zero_speed), all.m_special_danger_move, all.m_call_script_callback, all.m_call_global_callback, all.m_start_new_script_animation,
		u32(scripts.size()), !scripts.empty() && scripts.front().hand_usage()};
#endif
	note("directions %d %d %d since %d %d, looks back %d, crouches %d, still %d", remembered[0], remembered[1], remembered[2], remembered[3], remembered[4],
	     remembered[5], remembered[6], remembered[7]);
	note("speeds %08x %08x %08x, special %d, body to %08x", remembered[8], remembered[9], remembered[10], remembered[11], raw(npc.legs.m_body.target.yaw));
	note("ended %d %d, new %d, scripts %d, hands %d", remembered[12], remembered[13], remembered[14], remembered[15], remembered[16]);
}
