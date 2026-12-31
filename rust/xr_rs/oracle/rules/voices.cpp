// Plays stalkers who talk, listen and are afraid: `rig <seed> <steps>`.
// Everything that they say, learn and fear goes to stdout, to be compared between modes.
#include "game.h"
#include "danger_object.h"
#ifndef XR_USE_RUST
#include "danger_object_location.h"
#include "danger_cover_location.h"
#endif
#include "xr_rs_dangers.h"
#include "cover_point.h"
#include "memory_space_impl.h"
#include "main.h"
#include "xr_rs_voices.h"

static CAI_Space the_ai;
CAI_Space& ai() { return the_ai; }
CLevel& Level() { static CLevel l; return l; }
float g_ai_cover_danger_radius = 5;
u32 g_ai_cover_danger_time = 60000;

static std::vector<CAgentManager*> squads;
static std::vector<CAI_Stalker*> stalkers;
static std::vector<CEntityAlive*> people;
static std::vector<CGameObject*> things; // grenades, bolts and the like
static std::vector<CCoverPoint*> covers;
static CGameObject anomaly;
static CActor* actor;
static u16 next_id = 1;
static bool scripts_fail;

// ---- what the engine does elsewhere ----
const CDangerObject* CDangerManager::selected() const { return worst < 0 ? nullptr : &all[worst]; }
void CDangerManager::add(const CDangerObject& d)
{
	note("  danger %d from %d at %.9g, %u, noticed by %d, thing %d", d.type(), d.object() ? d.object()->ID() : -1, d.position().x, d.time(),
	     d.perceive_type(), d.dependent_object() ? d.dependent_object()->ID() : -1);
	all.push_back(d);
}
bool CItemManager::useful(const CGameObject* o) const
{
	note("  is %d of use?", o->ID());
	if (scripts_fail && o->ID() % 5 == 0)
		throw RigScriptError();
	return o->ID() % 4 != 0 && (dynamic_cast<const CInventoryItem*>(o) || dynamic_cast<const CBolt*>(o));
}
void CMemoryManager::make_object_visible_somewhen(const CEntityAlive* enemy, CMemoryManager& theirs)
{
	note("  %d hears from %d of %d", owner->ID(), theirs.owner->ID(), enemy->ID());
	if (enemy->ID() % 2)
		the_enemy.now = enemy;
}
void CAgentManager::begin_avoiding(const Fvector& position, u32 since, u32 lasts, float radius)
{
	note("  avoid %.9g from %u for %u, %.9g", position.x, since, lasts, radius);
	for (CMemberOrder* m : members.all)
		m->object().on_danger_location_add(position, radius);
}
#ifndef XR_USE_RUST
// The original's places are objects
struct RigOldPlace : CDangerLocation
{
	Fvector at;
	RigOldPlace(const Fvector& p, float radius) : at(p) { m_radius = radius; }
	const Fvector& position() const override { return at; }
};
void CAI_Stalker::on_danger_location_add(const Fvector& position, float radius) { on_danger_location_add(RigOldPlace(position, radius)); }
void CAI_Stalker::on_danger_location_remove(const Fvector& position, float radius) { on_danger_location_remove(RigOldPlace(position, radius)); }
void RigPlaces::add(intrusive_ptr<CDangerLocation> place)
{
	squad->begin_avoiding(place->position(), place->m_level_time, place->m_interval, place->m_radius);
}
static bool is_dangerous(const CCoverPoint* cover, u32 since, u32 lasts, float radius)
{
	return CDangerCoverLocation(cover, since, lasts, radius).useful();
}
#else
// What today's squad does with a single member is all that counts here
bool CAgentMemberManager::can_cry_noninfo_phrase() const
{
	return std::none_of(fighters.begin(), fighters.end(), [](CMemberOrder* m) { return m->object().sound().active_sound_count(false); });
}
const CGameObject* CAgentManager::reaction(const CAI_Stalker* o, Reaction to, u32& since) const
{
	CMemberOrder& m = members.member(o);
	const auto& of = to == Reaction::Corpse ? (const CMemberOrder::Reaction&)m.corpse : m.grenade;
	since = of.m_time;
	if (!of.m_processing)
		return nullptr;
	return to == Reaction::Corpse ? m.corpse.m_member : dynamic_cast<const CGameObject*>(m.grenade.m_grenade);
}
void CAgentManager::clear_reaction(const CAI_Stalker* o, Reaction to)
{
	CMemberOrder& m = members.member(o);
	(to == Reaction::Corpse ? (CMemberOrder::Reaction&)m.corpse : m.grenade).m_processing = false;
}
void CAgentManager::avoid(const CCoverPoint* cover, u32 lasts, float radius) { begin_avoiding(cover->position(), Device.dwTimeGlobal, lasts, radius); }
static bool is_dangerous(const CCoverPoint*, u32 since, u32 lasts, float)
{
	return xr_rs_dangers_is_place_dangerous(since, lasts, Device.dwTimeGlobal);
}
#endif
void script_is_called(LPCSTR name, const std::string& with)
{
	note("  script %s(%s)", name, with.c_str());
	if (scripts_fail && (with.size() + Device.dwTimeGlobal) % 7 == 0)
		throw RigScriptError();
}

// ---- the scene ----
template <class T> static T* any(const std::vector<T*>& list) { return list[pick(u32(list.size()))]; }
static Fvector somewhere()
{
	Fvector p;
	if (chance(40)) p.set(float(pick(4) * 5), 0, float(pick(3) * 5)); // equal and round distances
	else p.set(real(-15, 15), real(-1, 1), real(-15, 15));
	return p;
}
template <class T> static T* add(T* o)
{
	o->Props.net_ID = next_id++;
	o->position = somewhere();
	Level().Objects.all[o->ID()] = o;
	return o;
}
static CEntityAlive* anybody() { return chance(8) ? nullptr : any(people); }
static CGameObject* anything()
{
	const u32 kind = pick(6);
	CGameObject* o;
	if (kind == 0) o = add(new CBolt());
	else if (kind == 1) o = add(new RigThing());
	else if (kind == 2) o = add(new CBarrel());
	else
	{
		CGrenade* g = kind == 3 ? add(new CGrenade()) : add(new RigGrenade());
		g->end = chance(20) ? Device.dwTimeGlobal : chance(30) ? 0 : Device.dwTimeGlobal + pick(4000);
		g->thrower = chance(25) ? 0xffff : chance(8) ? 999 : any(people)->ID();
		o = g;
	}
	if (auto* i = dynamic_cast<CInventoryItem*>(o)) i->fits = chance(80);
	things.push_back(o);
	return o;
}

void set_up()
{
	Device.dwTimeGlobal = 100000;
	the_ai.scripts.is_there = !chance(20);
	scripts_fail = chance(30);
	anomaly.Props.net_ID = 900;
	for (int i = 0; i < 6; ++i)
		covers.push_back(new CCoverPoint{somewhere(), 100u + i});
	actor = add(new CActor());
	actor->is_human = true;
	people.push_back(actor);
	for (int i = 0; i < 3; ++i)
	{
		CEntityAlive* o = add(new CEntityAlive());
		o->side = 1 + pick(3);
		people.push_back(o);
	}
	for (int i = 0; i < 2; ++i)
	{
		CAgentManager* squad = new CAgentManager();
		squads.push_back(squad);
		for (int n = 1 + pick(4); n; --n)
		{
			CAI_Stalker* s = add(new CAI_Stalker());
			s->is_human = true;
			s->side = i;
			s->squad = squad;
			s->is_cover_good() = true;
			s->voice.owner = s;
			s->memories.owner = s;
			s->memories.dangers = new CDangerManager();
			squad->members.all.push_back(new CMemberOrder(s));
			stalkers.push_back(s);
			people.push_back(s);
		}
	}
}

static void change_world()
{
	CEntityAlive* o = any(people);
	CAI_Stalker* s = any(stalkers);
	CAgentManager& squad = s->agent_manager();
	switch (pick(20))
	{
	case 0: case 1: case 2: o->position = somewhere(); break;
	case 3: o->alive = chance(60); o->killer = chance(70) ? any(people)->ID() : 0xffff; break;
	case 4: case 5: case 6: case 7: s->memories.the_enemy.now = chance(45) ? nullptr : o; break;
	case 8: case 9: if (!s->memories.eyes.in_view.insert(o).second) s->memories.eyes.in_view.erase(o); break;
	case 10: o->Props.bDestroy = chance(30); break;
	case 11: squad.members.is_group = chance(70); break;
	case 12: squad.members.is_from_side = chance(50); break;
	case 13:
		squad.members.fighters.clear();
		for (CMemberOrder* m : squad.members.all)
			if (chance(60)) squad.members.fighters.push_back(m);
		break;
	case 14:
		squad.enemies.all.clear();
		for (u32 n = pick(4); n; --n) squad.enemies.all.push_back(any(people));
		break;
	case 15: squad.enemies.wounded[o] = {chance(30), chance(30) ? 0xffff : any(stalkers)->ID()}; break;
	case 16: s->is_hurt = chance(30); s->is_badly_hurt = chance(30); s->is_immortal = chance(20); break;
	case 17: s->shoots = chance(70); s->hold(chance(30) ? nullptr : any(covers)); squad.members.member(s).cover(chance(30) ? nullptr : any(covers)); break;
	case 18:
		s->legs.gait = MonsterSpace::EMovementType(pick(3));
		s->legs.mood = MonsterSpace::EMentalState(pick(5) / 2);
		s->legs.body = chance(70) ? MonsterSpace::eBodyStateStand : MonsterSpace::eBodyStateCrouch;
		s->legs.now = chance(20) ? 0 : chance(20) ? .001f : real(0, 4);
		break;
	case 19: o->side = pick(3); break;
	}
}

template <class T, class M> static M memory_of(const T* o, const CAI_Stalker* s)
{
	M memory;
	memory.template CMemoryObject<T>::fill(o, s, chance(70) ? 1 : 2);
	memory.m_enabled = !chance(10);
	memory.m_level_time = Device.dwTimeGlobal - pick(3) * 500;
	return memory;
}

static void act()
{
	CAI_Stalker* s = any(stalkers);
	CMemoryManager& memory = s->memory();
	CMemberOrder& member = s->agent_manager().member().member(s);
	static CPropertyStorage storage;
	const auto plan = [&](auto action) { action.m_object = s; action.m_storage = &storage; return action; };
	const CEntityAlive* enemy = memory.the_enemy.now;
	const u32 a = pick(3000), b = pick(1000), id = chance(70) ? u32(-1) : pick(9);
	const u32 what = pick(24);
	note(" %d does %u, fights %d", s->ID(), what, enemy ? enemy->ID() : -1);
	switch (what)
	{
	case 0: if (enemy) plan(CStalkerActionCombatBase()).play_panic_sound(a, b, a + 1, b + 1, id); break;
	case 1: case 2: if (enemy) plan(CStalkerActionCombatBase()).play_attack_sound(a, b, a + 1, b + 1, id); break;
	case 3: plan(CStalkerActionCombatBase()).play_start_search_sound(a, b, a + 1, b + 1, id); break;
	case 4: plan(CStalkerActionCombatBase()).play_enemy_lost_sound(a, b, a + 1, b + 1, id); break;
	case 5: case 6: plan(CStalkerActionTakeCover()).initialize(); break;
	case 7: plan(CStalkerActionHoldPosition()).execute(); break;
	case 8: plan(CStalkerActionDetourEnemy()).initialize(); break;
	case 9: plan(CStalkerActionHoldPositionLowCover()).execute(); break;
	case 12:
	{
		if (!enemy)
			break;
		CStalkerCombatPlanner planner;
		planner.m_object = s;
		planner.m_storage.all[StalkerDecisionSpace::eWorldPropertyUseSuddenness] = chance(40);
		planner.initialize();
		break;
	}
	case 13: case 14:
	{
		CStalkerSoundDataVisitor visitor{s};
		CStalkerSoundData data{any(stalkers)};
		visitor.visit(&data);
		break;
	}
	case 15: case 16:
	{
		CObject* const thing = anything();
		auto& reaction = member.grenade_reaction();
		reaction.m_grenade = dynamic_cast<CExplosive*>(thing);
		reaction.m_time = Device.dwTimeGlobal + (chance(10) ? 1 : 0) - pick(2);
		reaction.m_processing = reaction.m_grenade && chance(95);
		s->react_on_grenades();
		note("  still to do: %d", reaction.m_processing);
		break;
	}
	case 17:
	{
		auto& reaction = member.member_death_reaction();
		reaction.m_member = any(stalkers);
		reaction.m_time = Device.dwTimeGlobal - (chance(30) ? 1999 + pick(3) : pick(4000));
		reaction.m_processing = chance(95);
		s->react_on_member_death();
		note("  still to do: %d", reaction.m_processing);
		break;
	}
	case 20:
	{
		xr_rs_voices::About about;
		about.hitter = chance(10) ? nullptr : chance(20) ? s : dynamic_cast<CEntityAlive*>(anybody());
		xr_rs_voices::say(*s, xr_rs_voices::Occasion::Hit, about);
		break;
	}
	case 21:
		s->make_noise(!chance(10));
		s->Die(chance(30) ? &anomaly : (CObject*)anybody());
		break;
	case 22: note("  is it of use: %d", s->useful(nullptr, anything())); break;
	case 23:
	{
		const CCoverPoint* const cover = any(covers);
		const u32 since = Device.dwTimeGlobal - pick(3) * 500, lasts = pick(3) * 500;
		const float radius = chance(50) ? 5.f : real(1, 15);
		note("  the place at %.9g is dangerous: %d", cover->position().x, is_dangerous(cover, since, lasts, radius));
		s->is_cover_good() = true;
		s->on_danger_location_remove(cover->position(), radius);
		note("  the cover is still good: %d", s->is_cover_good());
		s->is_cover_good() = true;
		s->on_danger_location_add(cover->position(), radius);
		break;
	}
	}
}

void step()
{
	Device.dwTimeGlobal += pick(300);
	for (int i = 0; i < 3; ++i)
		change_world();
	try
	{
		act();
	}
	catch (RigScriptError)
	{
		note("  a script has failed");
	}
	for (CAI_Stalker* s : stalkers)
	{
		s->UpdateCL();
		CDangerManager& dangers = s->memory().danger();
		if (chance(20)) dangers.worst = dangers.all.empty() || chance(50) ? -1 : pick(u32(dangers.all.size()));
		if (dangers.all.size() > 20 && dangers.worst < 0) dangers.all.clear();
		note(" %d fights %d, fears %d of %u, cover %d", s->ID(), s->memories.the_enemy.now ? s->memories.the_enemy.now->ID() : -1,
		     dangers.worst, u32(dangers.all.size()), s->is_cover_good());
	}
}
