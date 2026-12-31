// Plays squads of NPCs who fight each other, monsters and the player: `rig <seed> <steps>`.
// Everything that they decide goes to stdout, to be compared between modes.
#include "game.h"
#include "agent_manager.h"
#include "cover_point.h"
#ifdef XR_USE_RUST
extern "C" int xr_rs_stalker_squad_can_throw(const xr_rs_stalker_squad* squad, const Fvector* at, u32 now);
static const u32* fields() // of an object that Rust reads
{
	static const CObject one;
	static CObject::ObjectProperties gone;
	gone.storage = 0;
	gone.bDestroy = 1;
	static const u32 measured[] = {u32((const u8*)&one.Props - (const u8*)&one), u32((const u8*)&one.Parent - (const u8*)&one), gone.storage};
	return measured;
}
struct Sync // Rust has what the rig has made up, and the rig what Rust has changed
{
	Sync();
	~Sync();
};
struct Agents : CAgentManager // with what only Rust asks in the engine
{
	void update() { const Sync sync; CAgentManager::update(); }
	void distribute_enemies() { const Sync sync; CAgentManager::distribute_enemies(); }
	void remove(CEntity* member) { const Sync sync; CAgentManager::remove(member); }
	bool can_throw_grenade(const Fvector& at) const { return !!xr_rs_stalker_squad_can_throw(m_squad, &at, Device.dwTimeGlobal); }
	void detour(const CAI_Stalker* member, bool value) { xr_rs_stalker_squad_set_detour(m_squad, member, value); }
	bool can_detour() const
	{
		const u32 count = xr_rs_stalker_squad_detour_count(m_squad);
		return !count || count < member_count() / 2;
	}
	u16 wounded_processor(const CEntityAlive* enemy) const { return xr_rs_stalker_squad_finisher(m_squad, enemy); }
	void set_wounded_processed(const CEntityAlive* enemy) { xr_rs_stalker_squad_finish(m_squad, enemy); }
	bool wounded_processed(const CEntityAlive* enemy) const { return !!xr_rs_stalker_squad_is_finished(m_squad, enemy); }
	u32 teammates_near(const CAI_Stalker* member, const Fvector& at) const { return xr_rs_stalker_squad_teammates_near(m_squad, member, &at); }
	explicit Agents(const xr_rs_npc_squad* lists) : CAgentManager(lists) {}
};
#else
#include "stub/squad_original.h"
#endif
#include "memory_space_impl.h"
#include "main.h"

static CAI_Space the_ai;
CAI_Space& ai() { return the_ai; }
CLevel& Level() { static CLevel l; return l; }

struct Squad
{
	xr_vector<CVisibleObject> seen;
	xr_vector<CSoundObject> heard;
	xr_vector<CHitObject> hits;
#ifdef XR_USE_RUST
	xr_rs_npc_squad* const shared = xr_rs_npc_squad_new(fields());
	Agents agents{shared};
#else
	xr_rs_npc_squad lists{&seen, &heard, &hits};
	Agents agents{&lists};
#endif
};
static std::vector<Squad*> squads;
static std::vector<CAI_Stalker*> stalkers; // that live and are in a squad
static std::vector<CCustomMonster*> npcs; // that live
static std::vector<CEntityAlive*> people; // that are on the level
static std::vector<CGameObject*> grenades;
static std::vector<CCoverPoint*> covers;
static CEntityAlive* actor;
static u32 mood; // changes the estimates
static u16 next_id = 1;

static u32 mix(u32 a, u32 b, u32 c) { a = (a * 7919 + b) * 104729 + c * 31 + mood; return (a ^ a >> 13) * 2654435761u >> 8; }

// ---- what the engine does elsewhere ----
void CAI_Stalker::on_cover_blocked(const CCoverPoint*) { note("%d loses his cover", ID()); }
void CAI_Stalker::on_danger_location_add(const Fvector& place, float radius)
{
	note("%d has a place to avoid, %.9g %.9g, %.9g", ID(), place.x, place.z, radius);
	script_answer("OnDangerLocationAdd", lua_game_object(), nullptr);
}
void CAI_Stalker::on_danger_location_remove(const Fvector& place, float radius) { note("%d does not avoid %.9g %.9g any more, %.9g", ID(), place.x, place.z, radius); }
bool CVisualMemoryManager::visible_now(const CGameObject* o) const
{
	const CBaseMonster* const monster = dynamic_cast<const CBaseMonster*>(o);
	if (!o || (monster && !monster->can_be_seen()))
		return false;
	CAI_Stalker* const self = dynamic_cast<CAI_Stalker*>(owner);
	for (const CVisibleObject& known : *seen)
		if (known.m_object && known.m_object->ID() == o->ID())
			return known.m_visible.get() & (self ? self->agent_manager().mask(self) : u64(-1));
	return false;
}
void CVisualMemoryManager::add_visible_object(const CObject* o)
{
	const CGameObject* const object = dynamic_cast<const CGameObject*>(o);
	const u64 mask = static_cast<CAI_Stalker*>(owner)->agent_manager().mask(static_cast<CAI_Stalker*>(owner));
	for (CVisibleObject& known : *seen)
		if (known.m_object == object)
			return known.fill(object, owner, mask | known.m_squad_mask.get(), mask);
	seen->push_back(CVisibleObject());
	seen->back().fill(object, owner, mask, mask);
}
bool CMemoryManager::is_useful(const CEntityAlive* o) const
{
	return o->g_Alive() && owner->is_relation_enemy(o) && (!asks_script || script_answer("useful", owner->lua_game_object(), o->lua_game_object()));
}
#ifndef XR_USE_RUST
template <class F> static void all_memories(const xr_rs_npc_squad* of, const F& change)
{
	for (auto& m : *of->seen) change(m);
	for (auto& m : *of->heard) change(m);
	for (auto& m : *of->hits) change(m);
}
void xr_rs_npc_squad_share(const xr_rs_npc_squad* lists, u64 fighting)
{
	all_memories(lists, [&](auto& m) { if (m.m_squad_mask.get() & fighting) m.m_squad_mask.assign(m.m_squad_mask.get() | fighting); });
}
void xr_rs_npc_squad_drop_member(const xr_rs_npc_squad* lists, u64 gone)
{
	const auto drop = [&](auto& mask) { const u64 m = mask.get(); mask.assign((m & ~(gone | (gone - 1))) >> 1 | (m & (gone - 1))); };
	all_memories(lists, [&](auto& m) { drop(m.m_squad_mask); });
	for (auto& m : *lists->seen) drop(m.m_visible);
}
const CMemoryObject<CGameObject>* xr_rs_npc_recall_previous(const xr_rs_npc_squad* lists, u16 id, u32 time)
{
	const CMemoryObject<CGameObject>* last = nullptr;
	const auto look = [&](const auto& all, bool always)
	{
		const auto m = std::find_if(all.begin(), all.end(), [&](const auto& m) { return m.m_object && m.m_object->ID() == id; });
		if (m == all.end() || (!always && time >= m->m_last_level_time)) return;
		time = m->m_last_level_time;
		last = (const CMemoryObject<CGameObject>*)&*m;
	};
	look(*lists->seen, true), look(*lists->heard, false), look(*lists->hits, false);
	return last;
}
void xr_rs_npc_squad_tell(const xr_rs_npc_squad* lists, u16 id, u64 mask)
{
	const auto tell_one = [&](auto& all)
	{
		for (auto& m : all)
			if (m.m_object && m.m_object->ID() == id)
			{
				m.m_squad_mask.assign(m.m_squad_mask.get() | mask);
				break;
			}
	};
	tell_one(*lists->seen), tell_one(*lists->heard), tell_one(*lists->hits);
}
void CAgentMemoryManager::update() { xr_rs_npc_squad_share(lists, squad->member().combat_mask()); }
#endif
float RigEstimate::ffGetValue()
{
	// Nobody is sure to win: with that the engine never comes to an end
	static const float chances[] = {0, 5, 25, 25, 50, 50, 50, 50.0004f, 50.002f, 75, 99, 99};
	return chances[mix(storage->now.member()->ID(), storage->now.the_enemy->ID(), 1) % 12];
}
u32 RigEstimate::dwfGetDiscreteValue() { return mix(storage->now.member()->ID(), storage->now.the_enemy->ID(), 2) % 3 == 0; }
bool script_answer(LPCSTR name, const CScriptGameObject* who, const CScriptGameObject* whom)
{
	const u32 answer = mix(who->of->ID(), whom ? whom->of->ID() : 0, Device.dwTimeGlobal / 700);
	note("script %s(%d, %d)", name, who->of->ID(), whom ? whom->of->ID() : -1);
	if (answer % 61 == 0)
		throw RigScriptError();
	if (answer % 7 == 0 && whom) // it changes the other one, too
		const_cast<CEntityAlive*>(dynamic_cast<const CEntityAlive*>(whom->of))->side = answer % 3;
	return answer % 5 != 0;
}
// ---- the scene ----
template <class T> static T* any(const std::vector<T*>& list) { return list.empty() ? nullptr : list[pick(u32(list.size()))]; }
static Fvector somewhere()
{
	Fvector p;
	// Often the same few places, so that distances are equal
	if (chance(40)) p.set(float(pick(4) * 4), 0, float(pick(4) * 3));
	else p.set(real(-25, 25), real(-1, 1), real(-25, 25));
	return p;
}
static CGameObject* add(CGameObject* o)
{
	o->Props.net_ID = next_id++;
	o->position = somewhere();
	o->place.vertex = pick(90);
	Level().Objects.all[o->ID()] = o;
	return o;
}
static void give_memory(CCustomMonster* m, Squad* squad)
{
	m->m_memory = new CMemoryManager(m);
	CMemoryManager& memory = m->memory();
	memory.visual().seen = &squad->seen;
	memory.heard = &squad->heard;
	memory.hits = &squad->hits;
	memory.asks_script = chance(40);
#ifdef XR_USE_RUST
	memory.shared = squad->shared;
	memory.m_mind.m = xr_rs_npc_mind_new(m, dynamic_cast<CAI_Stalker*>(m) != nullptr, nullptr, fields());
	memory.m_mind.owner = &memory;
	xr_rs_npc_join(memory.m_mind.m, squad->shared);
#endif
	if (CAI_Stalker* s = dynamic_cast<CAI_Stalker*>(m))
	{
		s->squad = &squad->agents;
		squad->agents.add(s);
		stalkers.push_back(s);
	}
	npcs.push_back(m);
}
static void add_person()
{
	CEntityAlive* o;
	Squad* squad = any(squads);
	const u32 members = u32(squad->agents.member_count());
	const bool is_stalker = chance(65) && members < (chance(3) ? 14 : 7);
	if (is_stalker)
	{
		o = new CAI_Stalker();
		o->is_human = true;
		o->side = int(std::find(squads.begin(), squads.end(), squad) - squads.begin()) % 3;
	}
	else if (chance(60)) { CBaseMonster* const m = new CBaseMonster(); m->hides = chance(20); o = m, o->side = pick(4); }
	else o = new CEntityAlive(), o->side = pick(4), o->is_human = chance(50);
	add(o);
	people.push_back(o);
	if (CCustomMonster* m = dynamic_cast<CCustomMonster*>(o))
	{
		if (!is_stalker) // a monster remembers for itself
		{
			squad = new Squad();
		}
		give_memory(m, squad);
	}
}
template <class T, class M>
static void remember(xr_vector<M>& list, const T* o, const CGameObject* self, u64 mask)
{
	for (M& memory : list)
		if (memory.m_object == o)
		{
			memory.CMemoryObject<T>::fill(o, self, memory.m_squad_mask.get() | mask);
			memory.m_enabled = !chance(10);
			return;
		}
	M memory;
	memory.CMemoryObject<T>::fill(o, self, mask);
	list.push_back(memory);
	if (list.size() > 11)
		list.erase(list.begin() + pick(u32(list.size())));
}
static u64 mask_of(CCustomMonster* m)
{
	CAI_Stalker* s = dynamic_cast<CAI_Stalker*>(m);
	return s ? s->agent_manager().mask(s) : 1;
}
static void look_at(CCustomMonster* m, const CGameObject* o)
{
	const u64 mask = mask_of(m);
	auto& seen = *m->memory().visual().seen;
	const auto known = [&] { return std::find_if(seen.begin(), seen.end(), [&](const CVisibleObject& memory) { return memory.m_object == o; }); };
	const bool is_new = known() == seen.end();
	if (is_new)
		remember<CGameObject>(seen, o, m, mask);
	if (known() != seen.end())
		known()->visible(mask, is_new || !known()->visible(mask));
}
static void notice(CCustomMonster* m)
{
	CMemoryManager& memory = m->memory();
	const u64 mask = mask_of(m);
	CEntityAlive* o = any(people);
	if (o == m)
		return;
	switch (pick(8))
	{
	case 0: case 1: case 2: case 3:
		remember<CGameObject>(*memory.visual().seen, chance(8) && !grenades.empty() ? any(grenades) : o, m, mask);
		memory.visual().seen->back().visible(mask, chance(50));
		break;
	case 4: remember<CGameObject>(*memory.heard, chance(10) ? nullptr : o, m, mask); break;
	case 5:
		remember<CEntityAlive>(*memory.hits, o, m, mask);
		memory.hit().last = o->ID();
		break;
	default: look_at(m, o);
	}
}

static void forget(CObject* o)
{
	const auto drop = [o](auto& list) { list.erase(std::remove_if(list.begin(), list.end(), [o](auto& memory) { return memory.m_object == o; }), list.end()); };
	for (Squad* s : squads)
	{
		drop(s->seen);
		drop(s->heard);
		drop(s->hits);
		s->agents.remove_links(o);
	}
	for (CCustomMonster* m : npcs)
	{
		if (!dynamic_cast<CAI_Stalker*>(m))
		{
			drop(*m->memory().visual().seen);
			drop(*m->memory().heard);
			drop(*m->memory().hits);
		}
	}
	Level().Objects.all.erase(o->ID());
}
static void die(CEntityAlive* o)
{
	o->alive = false;
	if (CAI_Stalker* s = dynamic_cast<CAI_Stalker*>(o))
	{
		const auto place = std::find(stalkers.begin(), stalkers.end(), s);
		if (place != stalkers.end())
		{
			stalkers.erase(place);
			Agents& agents = s->agent_manager();
			if (chance(70)) agents.register_corpse(s);
			if (chance(20)) agents.register_corpse(s);
			agents.remove(s);
			if (chance(10)) agents.remove(s);
		}
	}
	npcs.erase(std::remove(npcs.begin(), npcs.end(), dynamic_cast<CCustomMonster*>(o)), npcs.end());
}

#ifdef XR_USE_RUST
template <class M, class L> static void take(xr_vector<M>& to, const L& from)
{
	to.assign((const M*)from.first, (const M*)from.first + from.count);
}
void CMemoryManager::pull() const
{
	take(*eyes.seen, shared->seen);
	take(*heard, shared->heard);
	take(*hits, shared->hits);
}
void CMemoryManager::push() const
{
	const u32 counts[] = {u32(eyes.seen->size()), u32(heard->size()), u32(hits->size())};
	xr_rs_npc_squad_take(shared, eyes.seen->data(), heard->data(), hits->data(), counts);
	static const CEntityAlive somebody;
	static CEntityAlive nobody;
	nobody.alive = false;
	xr_rs_npc_mind& mind = *m_mind.m;
	const bool is_given = owner->ID() % 2; // by a smart cover, as long as that one lives
	mind.enemy = an_enemy.is_there && !is_given ? &somebody : nullptr;
	mind.given_enemy = !is_given ? nullptr : an_enemy.is_there ? &somebody : &nobody;
	mind.danger = a_danger.selected();
	mind.item = an_item.selected();
	mind.last_hit_by = last_hit.last;
}
Sync::Sync() { for (const CCustomMonster* m : npcs) m->memory().push(); }
Sync::~Sync() { for (const CCustomMonster* m : npcs) m->memory().pull(); }
#endif

static void show(Squad& squad)
{
	Agents& a = squad.agents;
	const u32 count = a.member_count();
	note("squad: %u, %u in combat, %u enemies, throws after %u, talks %d", count, a.combat_member_count(), a.enemy_count(), a.throw_time_interval(), a.can_cry_noninfo_phrase());
	for (const CEntityAlive* o : people)
		if (a.wounded_processor(o) != u16(-1))
			note("  %d is finished by %d, done %d", o->ID(), a.wounded_processor(o), a.wounded_processed(o));
	for (u32 i = 0; i < count; ++i)
	{
		const CAI_Stalker* m = &a.member(i);
		u32 since[2] = {};
		const CGameObject* const corpse = a.reaction(m, Agents::Reaction::Corpse, since[0]);
		const CGameObject* const grenade = a.reaction(m, Agents::Reaction::Grenade, since[1]);
		const CCoverPoint* const cover = a.cover(m);
		note("  member %d: %llx, fights %d, cover %d, reacts to %d since %u and %d since %u, near %u", m->ID(), a.mask(m), a.registered_in_combat(m),
		     cover ? int(cover->level_vertex_id()) : -1, grenade ? grenade->ID() : -1, since[1], corpse ? corpse->ID() : -1, since[0], a.teammates_near(m, m->Position()));
		std::string takes;
		for (const CEntityAlive* o : people)
			takes += a.useful_enemy(o, m) ? a.assigned_wounded(o, m) ? '+' : '.' : '-';
		note("    enemies %s", takes.c_str());
		for (CCoverPoint* c : covers)
			if (!chance(80))
				note("    cover %u: %d %d, %.9g, near %u", c->level_vertex_id(), a.suitable(m, c, false), a.suitable(m, c, true), a.danger(c, m), a.teammates_near(m, c->position()));
	}
	note("  detours %d, another %d", a.cover_detouring(), a.can_detour());
	const auto list = [](const char* what, const auto& memories)
	{
		for (const auto& m : memories)
			note("  %s %d, %llx, at %u, before %u", what, m.m_object ? m.m_object->ID() : -1, m.m_squad_mask.get(), m.m_level_time, m.m_last_level_time);
	};
	list("seen", squad.seen);
	for (const CVisibleObject& m : squad.seen)
		note("    by %llx", m.m_visible.get());
	list("heard", squad.heard);
	list("hit by", squad.hits);
}
void set_up()
{
	Device.dwTimeGlobal = 100000;
	the_ai.scripts.is_there = !chance(20);
	for (int i = 0; i < 14; ++i)
		covers.push_back(new CCoverPoint{somewhere(), 100u + i});
	actor = new CEntityAlive();
	actor->is_human = true;
	add(actor);
	people.push_back(actor);
	for (u32 i = 1 + pick(3); i--;)
	{
		Squad* s = new Squad();
		s->agents.throw_time_interval(pick(3) * 300);
		squads.push_back(s);
	}
	for (int i = 0; i < 16; ++i)
		add_person();
	for (CAI_Stalker* s : stalkers)
		if (chance(80))
			s->agent_manager().register_in_combat(s);
	for (int i = 0; i < 80; ++i)
		notice(any(npcs));
}

static CEntityAlive* any_wounded(Agents& agents)
{
	std::vector<CEntityAlive*> wounded;
	for (CEntityAlive* o : people)
		if (agents.wounded_processor(o) != u16(-1))
			wounded.push_back(o);
	return any(wounded);
}
static void act()
{
	CAI_Stalker* s = any(stalkers);
	CCustomMonster* m = any(npcs);
	switch (pick(33))
	{
	case 0: case 1: case 2: case 3: case 4: case 5: case 6: case 7:
		if (m) for (int i = 0; i < 6; ++i) notice(m);
		break;
	case 14: case 15:
		if (s) (chance(any_wounded(s->agent_manager()) ? 50 : 88) ? s->agent_manager().register_in_combat(s) : s->agent_manager().unregister_in_combat(s));
		break;
	case 16: case 17: case 27: case 28: case 29: case 30:
		if (s) s->agent_manager().distribute_enemies();
		break;
	case 18:
		if (s)
		{
			Agents& agents = s->agent_manager();
			if (chance(30))
				agents.set_wounded_processed(any(people));
			if (CEntityAlive* wounded = any_wounded(agents)) // somebody reaches a wounded enemy, or gives up there
			{
				if (chance(50))
					agents.set_wounded_processed(wounded);
				for (u32 i = 0; i < agents.member_count(); ++i)
				{
					CAI_Stalker& member = agents.member(i);
					if (member.ID() != agents.wounded_processor(wounded))
						continue;
					member.position.add(wounded->Position(), Fvector().set(chance(30) ? 3.4f : 0.f, 0, 0));
					if (chance(50))
						agents.unregister_in_combat(&member);
				}
			}
		}
		break;
	case 19:
	case 20:
		if (s)
		{
			const CCoverPoint* cover = any(covers);
			if (chance(80))
				s->agent_manager().make_suitable(s, chance(20) ? nullptr : cover);
			else
				s->agent_manager().cover(s, chance(20) ? nullptr : cover); // nobody else loses his
		}
		break;
	case 21:
		if (s)
			s->agent_manager().avoid(any(covers), 200 + pick(3000), real(1, 30), chance(50) ? u64(-1) : u64(1 + pick(15)));
		break;
	case 22:
		if (s)
		{
			const Fvector at = chance(50) ? somewhere() : Fvector(any(people)->Position()).add(Fvector().set(chance(50) ? 5.f : 4.f, 0, 0));
			static std::map<const Agents*, u32> last_throw;
			if (chance(20)) // it has just been long enough
				Device.dwTimeGlobal = std::max(Device.dwTimeGlobal, last_throw[&s->agent_manager()] + s->agent_manager().throw_time_interval());
			const bool can = s->agent_manager().can_throw_grenade(at);
			note("%d may throw: %d", s->ID(), can);
			if (can && chance(30))
			{
				s->agent_manager().on_throw_completed();
				last_throw[&s->agent_manager()] = Device.dwTimeGlobal;
			}
		}
		break;
	case 23: case 24:
	{
		CGameObject* o;
		if (chance(70))
		{
			CGrenade* g = new CGrenade();
			g->end = chance(30) ? 0 : Device.dwTimeGlobal + pick(4000);
			g->thrower = any(people)->ID();
			o = g;
		}
		else o = new CBarrel();
		add(o);
		grenades.push_back(o);
		for (CCustomMonster* m : npcs)
			if (chance(60))
				look_at(m, o);
		if (s) s->agent_manager().register_explosive(chance(80) ? o : any(grenades));
		if (grenades.size() > 5)
		{
			forget(grenades[0]);
			grenades.erase(grenades.begin());
		}
		break;
	}
	case 25:
		if (s)
		{
			const auto to = chance(50) ? Agents::Reaction::Grenade : Agents::Reaction::Corpse;
			s->agent_manager().clear_reaction(s, to);
		}
		break;
	case 26:
		if (s) s->agent_manager().detour(s, chance(50));
		break;
	case 31:
		if (s) s->agent_manager().avoid(any(people), 500 + pick(3000), real(1, 30));
		break;
	case 32:
		if (s && chance(20)) s->agent_manager().throw_time_interval(pick(3) * 300);
		break;
	default: break;
	}
}

static void change_world()
{
	CEntityAlive* o = any(people);
	if (CAI_Stalker* s = any(stalkers))
	{
		s->sounds.count = pick(2);
		CMemoryManager& memory = s->memory();
		if (chance(20)) (chance(40) ? memory.an_enemy : chance(50) ? memory.a_danger : memory.an_item).is_there = chance(40);
		if (chance(2)) // it is quiet again
			for (CAI_Stalker* m : stalkers) m->memory().an_enemy.is_there = m->memory().a_danger.is_there = m->memory().an_item.is_there = false;
	}
	switch (pick(16))
	{
	case 0: case 1: case 2: case 3: case 4: case 5: (chance(25) && !grenades.empty() ? any(grenades) : o)->position = somewhere(); break;
	case 6: case 7: if (CAI_Stalker* s = dynamic_cast<CAI_Stalker*>(o)) s->hurt = chance(60); break;
	case 8: // a fight comes to its end
		for (CEntityAlive* p : people)
			if (CAI_Stalker* s = dynamic_cast<CAI_Stalker*>(p))
				s->hurt = s->side == o->side ? s->hurt : true;
		break;
	case 9: if (o != actor && chance(50)) die(o); break;
	case 10: if (people.size() < 20) add_person(); break;
	case 11: o->spatial_part.spatial.type = chance(80) ? STYPE_VISIBLEFORAI : 0; break;
	case 12: o->place.vertex = chance(80) ? pick(90) : 99; break;
	case 13: mood = pick(5); break;
	case 14:
		if (o != actor && (!o->alive || chance(30)))
		{
			if (o->alive)
				die(o);
			forget(o);
			people.erase(std::find(people.begin(), people.end(), o));
		}
		break;
	case 15:
		if (o != actor) o->Props.bDestroy = chance(o->alive ? 10 : 50);
		if (chance(50)) // the squads forget something that stays
		{
			const CObject* const forgotten = chance(40) && !grenades.empty() ? any(grenades) : static_cast<CGameObject*>(o);
			for (Squad* s : squads)
				s->agents.remove_links(const_cast<CObject*>(forgotten));
		}
		break;
	}
}

// Scripts throw, and the squad has to go on with what it has got so far
template <class F> static void until_script_fails(const F& deed)
{
	try
	{
		deed();
	}
	catch (RigScriptError)
	{
		note("a script has failed");
	}
}
void step()
{
	Device.dwTimeGlobal += 20 + pick(chance(10) ? 1500 : 180);
	change_world();
	until_script_fails(act);
	Squad* const squad = any(squads);
	if (squad->agents.member_count())
		until_script_fails([&] { squad->agents.update(); });
	show(*squad);
	const RigNonAlife& now = the_ai.storage.now;
	note("estimated for %d and %d", now.the_member ? now.the_member->ID() : -1, now.the_enemy ? now.the_enemy->ID() : -1);
}
