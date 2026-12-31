// Plays the limits of NPCs with zones at random: `rig <seed> <steps>`.
// What comes out goes to stdout, to be compared between modes.
#include "game.h"
#include "restricted_object_obstacle.h"
#include "main.h"

static CAI_Space space;
CAI_Space& ai() { return space; }
static CLevel level;
CLevel& Level() { return level; }

void CCustomMonster::on_restrictions_change() { note("  his zones have changed"); ::level.show(); }

CLevelGraph::CLevelGraph()
{
#pragma pack(push, 1)
	static struct File
	{
		u32 version = 10, count = 256;
		float cell = 1, height = 1, from[3] = {0, 0, 0}, to[3] = {15, 1, 15};
		u32 guid[4] = {};
		struct Cell { u8 links[12] = {}; u16 high = 0, low = 0, plane = 0; u8 xz[3] = {}; u16 y = 0; } cells[256];
	} file;
#pragma pack(pop)
	for (u32 i = 0; i < 256; ++i)
		file.cells[i].xz[0] = u8(i % 16 * 16 + i / 16); // numbered along the other side
	u32 problem;
	m_level = xr_rs_level_open(&file, sizeof(file), [](u32, const Fvector*) {}, &problem);
	if (!m_level)
		rig_fail("no level");
	m_mask = xr_rs_level_mask(m_level);
}

static CCustomMonster someone;
static obstacles_query standing, moving;
static CRestrictedObjectObstacle* limits;

static Fvector somewhere() { Fvector p; p.set(real(0, 6), 0, real(0, 3)); return p; }
static u32 cell() { return pick(3) * 16 + pick(6); }
static xr_vector<ALife::_OBJECT_ID> any_zones()
{
	xr_vector<ALife::_OBJECT_ID> zones;
	for (u32 i = pick(6); i; --i) zones.push_back(u16(10 + pick(14)));
	return zones;
}
static std::string any_names()
{
	std::string names;
	for (u32 i = pick(4); i; --i) names += (names.empty() ? "zone" : ",zone") + std::to_string(10 + pick(14));
	return names;
}

void set_up()
{
	someone.id = 5;
	for (u16 i = 10; i < 22; ++i)
	{
		const std::string name = i == 21 ? "zone1" : "zone" + std::to_string(i); // a part of all others
		if (chance(80))
		{
			auto* o = new CObject();
			o->id = i;
			o->name = name.c_str();
			level.Objects.all[i] = o;
		}
		if (chance(80))
		{
			auto* o = new CSE_ALifeDynamicObject();
			o->ID = i;
			o->name = name;
			o->m_tGraphID = u16(pick(4));
			space.life.all[i] = o;
		}
	}
#ifdef XR_USE_RUST
	limits = new CRestrictedObjectObstacle(&someone, *new stalker_movement_manager_obstacles(standing, moving));
#else
	limits = new CRestrictedObjectObstacle(&someone, standing, moving);
#endif
	CSE_ALifeMonsterAbstract him;
	him.ID = 5;
	him.m_out_space_restrictors = him.m_in_space_restrictors = "";
	limits->net_Spawn(&him);
}

static void show_closed()
{
	std::string cells;
	for (u32 i = 0; i < 256; ++i)
		if (~space.level.m_mask[i / 32] >> i % 32 & 1)
			cells += " " + std::to_string(i);
	note(" border %d, closed%s", level.manager.is_closed, cells.c_str());
}

void step()
{
	Device.dwTimeGlobal += pick(4) * 1000;
	level.manager.is_allowed = chance(70);
	standing.cells.clear();
	moving.cells.clear();
	for (u32 i = pick(8); i; --i) standing.cells.push_back(cell());
	for (u32 i = pick(4); i; --i) moving.cells.push_back(cell());
	const u32 what = pick(9);
	note(" %u", what);
	switch (what)
	{
	case 0:
		{
			CSE_ALifeMonsterAbstract him;
			him.ID = 5;
			him.m_out_space_restrictors = any_names().c_str();
			him.m_in_space_restrictors = any_names().c_str();
			him.m_dynamic_out_restrictions = any_zones();
			him.m_dynamic_in_restrictions = any_zones();
			space.has_life = chance(80);
			limits->net_Spawn(&him);
			level.show();
			break;
		}
	case 1: limits->add_restrictions(any_zones(), any_zones()); break;
	case 2: limits->remove_restrictions(any_zones(), any_zones()); break;
	case 3: limits->remove_all_restrictions(); break;
	case 4: limits->add_restrictions(shared_str(any_names().c_str()), shared_str(any_names().c_str())); break;
	default:
		switch (pick(3))
		{
		case 0: limits->add_border(cell(), real(0, 5)); break;
		case 1: limits->add_border(cell(), cell()); break;
		case 2: limits->add_border(somewhere(), somewhere()); break;
		}
		show_closed();
		if (chance(15)) limits->CRestrictedObject::remove_border(), show_closed();
		limits->remove_border();
		show_closed();
	}
}
