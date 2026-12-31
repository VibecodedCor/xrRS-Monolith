// Plays groups that people join and leave at random: `rig <seed> <steps>`.
// What comes out goes to stdout, to be compared between modes.
#include "game.h"
#include "squad_hierarchy_holder.h"
#include "group_hierarchy_holder.h"
#include "main.h"

static CSquadHierarchyHolder* squad;
static std::vector<CEntity*> people;
static std::map<CEntity*, u32> where;

// What a group has seen, heard and been hit by
static const void* shared(const CGroupHierarchyHolder& group, int what)
{
#ifdef XR_USE_RUST
	return group.m_memory;
#else
	return what == 0 ? (const void*)group.m_visible_objects : what == 1 ? (const void*)group.m_sound_objects : group.m_hit_objects;
#endif
}

static int number(const CEntity* e) { return e ? e->id : -1; }
static void show()
{
	note(" the squad: %d", number(squad->leader()));
	for (u32 g = 0; g < 4; ++g)
	{
		auto& group = squad->group(g);
		std::string s;
		for (auto* m : group.members())
		{
			s += " " + std::to_string(m->id);
			if (auto* c = dynamic_cast<CCustomMonster*>(m))
				s += c->mind.a.with[0] == shared(group, 0) && c->mind.b.with[1] == shared(group, 1) && c->mind.c.with[2] == shared(group, 2) ? "+" : "-";
		}
		auto* mind = group.get_agent_manager();
		note("  %u: led by %d, lists %d%d%d,%s", g, number(group.leader()), !!shared(group, 0), !!shared(group, 1), !!shared(group, 2), s.c_str());
		if (mind) note("   %u think together, share %d", u32(mind->member().all.size()), mind->memory().with[0] == shared(group, 0) && mind->memory().with[2] == shared(group, 2));
	}
}

void set_up()
{
	Device.dwTimeGlobal = pick(1500);
	squad = new CSquadHierarchyHolder(nullptr);
	for (u16 i = 0; i < 14; ++i)
	{
		CEntity* e = i % 3 == 0 ? new CEntity() : i % 3 == 1 ? new CCustomMonster() : new CAI_Stalker();
		e->id = i;
		people.push_back(e);
	}
}

void step()
{
	Device.dwTimeGlobal += chance(20) ? 0 : pick(700);
	if (chance(3)) Device.dwTimeGlobal -= std::min(Device.dwTimeGlobal, pick(3000));
	CEntity* e = people[pick(u32(people.size()))];
	if (chance(30)) e->is_alive = !e->is_alive;
	if (const auto i = where.find(e); i != where.end())
	{
		note(" %d leaves %u", e->id, i->second);
		squad->group(i->second).unregister_member(e);
		where.erase(i);
		if (auto* c = dynamic_cast<CCustomMonster*>(e)) note("  shares %d", c->mind.a.with[0] || c->mind.b.with[1] || c->mind.c.with[2]);
	}
	else
	{
		const u32 g = pick(4);
		note(" %d joins %u", e->id, g);
		where[e] = g;
		squad->group(g).register_member(e);
	}
	if (chance(10)) squad->update_leader();
	if (chance(10)) squad->group(pick(4)).update_leader();
	show();
}
