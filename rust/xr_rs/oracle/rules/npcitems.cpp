// Plays an NPC who carries, sees, takes and sells things: `rig <seed> <steps>`.
// All choices go to stdout, to be compared between modes.
#include "game.h"
#include "item_manager.h"
#include "main.h"

static CAI_Space the_ai;
CAI_Space& ai() { return the_ai; }
u32 get_rank(const shared_str& s) { return get_rank_of(s); }
bool CCustomMonster::useful(const CItemManager* manager, const CGameObject* object) const { return manager->useful(object); }
float CCustomMonster::evaluate(const CItemManager* manager, const CGameObject* object) const { return manager->evaluate(object); }

float RigEstimate::ffGetValue()
{
	const RigNonAlife& now = storage->now;
	return dynamic_cast<const CInventoryItem*>(now.the_item)->worth[which] + (which == 4 && now.the_enemy != now.the_member ? .5f : 0.f);
}
u32 RigEstimate::dwfGetWeaponType() { return dynamic_cast<const CInventoryItem*>(storage->now.the_item)->kind; }

static std::vector<CThing*> things;
#ifdef XR_USE_RUST
CAI_Stalker* CNpcMind::stalker() const { return dynamic_cast<CAI_Stalker*>(who); }
#endif
static CAI_Stalker npc;
static CCustomMonster dog;
static CEntityAlive enemy;
static int script_mood;
CScriptGameObject* script_choice(LPCSTR name, CScriptGameObject* who, CScriptGameObject* now)
{
	note("script %s(%d, %d)", name, who->object().ID(), now ? now->object().ID() : -1);
	if (script_mood == 0)
		throw RigScriptError();
	return script_mood == 1 ? things[npc.id % things.size()]->lua_game_object() : nullptr;
}

static float estimate() { return chance(30) ? float(pick(4)) : chance(10) ? -real(0, 3) : chance(3) ? NAN : chance(20) ? 2 + pick(3) * .000004f : real(0, 4); }

static CThing* make_thing(int i)
{
	CThing* t;
	std::string name;
	const u32 what = pick(20);
	if (what < 9)
	{
		static const int kinds[] = {1, 4, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12};
		CWeapon* w = new CWeapon();
		w->kind = kinds[pick(12)];
		name = "gun_" + std::to_string(pick(6));
		if (chance(85))
			for (int n = 1 + pick(3); n > 0; --n)
				w->m_ammoTypes.push_back(("ammo_" + std::to_string(pick(6))).c_str());
		t = w;
	}
	else if (what < 14) t = new CWeaponAmmo(), name = "ammo_" + std::to_string(pick(6));
	else if (what < 16) t = new CCustomDetector(), name = "detector";
	else if (what < 18)
	{
		CPda* p = new CPda();
		p->CLS_ID = CLSID_DEVICE_PDA;
		p->owner = pick(2);
		name = "pda";
		t = p;
	}
	else t = new CThing(), t->kind = pick(13), name = "thing";
	t->id = 100 + i;
	t->section = name.c_str();
	return t;
}
static void change(CThing* t)
{
	for (float& w : t->worth)
		w = estimate();
	t->cost = chance(5) ? 34000000 + pick(100) : chance(50) ? pick(8) * 10 : pick(300);
	t->condition = chance(40) ? .5f + pick(4) * .04f : real(0, 1);
	t->for_npc = chance(90);
	t->m_ItemCurrPlace.type = chance(25) ? eItemPlaceSlot : eItemPlaceRuck;
	t->is_destroyed = chance(4);
	t->is_enabled = chance(96);
	t->uses_places = chance(96);
	t->spatial_part.spatial.type = chance(95) ? 6 : 2;
	t->SpatialComponent = chance(97) ? &t->spatial_part : nullptr;
	t->position.set(real(0, 85), 0, real(0, 90));
	t->place.vertex = pick(100);
	if (CWeapon* w = dynamic_cast<CWeapon*>(t))
		w->loaded = chance(15);
}

static CItemManager* seen_by[2];
#ifdef XR_USE_RUST
static CNpcMind* minds[2];
#endif
// What of it he sees is kept elsewhere
static void sees_nothing(int who)
{
#ifdef XR_USE_RUST
	minds[who]->items().clear();
#else
	seen_by[who]->reset();
#endif
}
static bool sees(int who, const CThing* t)
{
#ifdef XR_USE_RUST
	auto& all = minds[who]->items();
	const bool is_wanted = seen_by[who]->useful(t);
	if (is_wanted && std::find(all.begin(), all.end(), t) == all.end())
		all.push_back(t);
	return is_wanted;
#else
	return seen_by[who]->add(t);
#endif
}
void set_up()
{
	npc.id = 1;
	dog.id = 2;
	enemy.id = 3;
#ifdef XR_USE_RUST
	seen_by[0] = new CItemManager(*(minds[0] = new CNpcMind(&npc)));
	seen_by[1] = new CItemManager(*(minds[1] = new CNpcMind(&dog)));
#else
	seen_by[0] = new CItemManager(&npc);
	seen_by[1] = new CItemManager(&dog);
#endif
	npc.the_memory.items = seen_by[0];
	dog.the_memory.items = seen_by[1];
	if (chance(10))
		config.lines["is_trader"] = chance(50) ? "true" : "false";
	if (chance(20))
		config.lines["use_single_item_rule"] = chance(80) ? "true" : "false";
	for (int i = 0; i < 40; ++i)
		things.push_back(make_thing(i));
	for (CThing* t : things)
		change(t);
}

static int id_of(const CInventoryItem* i) { return i ? i->object().ID() : -1; }

void step()
{
	for (int i = 0; i < 5; ++i)
		change(things[pick(things.size())]);
	auto& mine = npc.all.m_all;
	mine.clear();
	std::set<int> taken;
	for (int n = pick(chance(20) ? 4 : 14); n > 0; --n)
	{
		const int i = pick(things.size());
		if (taken.insert(i).second)
			mine.push_back(things[i]);
	}
	npc.money = chance(20) ? 0 : chance(5) ? u32(-5) : pick(200);
#ifdef XR_USE_RUST
	npc.set(XrRsStalkerSetting::CanSelectItems, chance(93));
#else
	npc.m_can_select_items = chance(93);
#endif
	npc.is_alive = chance(95);
	npc.is_destroyed = chance(2);
	npc.parent = chance(2) ? &dog : nullptr;
	npc.the_memory.the_enemy.enemy = chance(50) ? &enemy : nullptr;
	the_ai.has_level = chance(98);
	the_ai.scripts.is_there = chance(30);
	script_mood = pick(4);
	if (chance(20))
	{
		npc.parameters.refused.clear();
		for (LPCSTR s : {"thing", "gun_1", "gun_3", "ammo_2", "detector"})
			if (chance(20))
				npc.parameters.refused.insert(s);
	}
	for (int m = 0; m < 2; ++m)
	{
		auto& r = m ? dog.the_movement.all : npc.the_movement.all;
		if (chance(20))
		{
			r.forbidden.clear();
			for (int i = 0; i < 8; ++i)
				r.forbidden.insert(pick(100));
		}
		CItemManager& items = *seen_by[m];
		if (chance(30))
			sees_nothing(m);
		for (int i = 0; i < 9; ++i)
		{
			const CThing* t = things[pick(things.size())];
			const bool is_wanted = sees(m, t);
			note("%d notices %d: %d", m, t->id, is_wanted);
			if (is_wanted) note("  rated %.9g", items.evaluate(t));
		}
	}

	for (CInventoryItem* i : mine)
		note("may sell %d: %d", id_of(i), npc.AllowItemToTrade(i, i->m_ItemCurrPlace));
	for (int i = 0; i < 4; ++i)
	{
		CThing* t = things[pick(things.size())];
		note("would take %d: %d", t->id, npc.can_take(t));
	}
	CThing* t = things[pick(things.size())];
	if (std::find(mine.begin(), mine.end(), (CInventoryItem*)t) == mine.end())
		mine.push_back(t);
	npc.on_after_take(t);

	for (int i = pick(3); i > 0 && chance(70); --i) // nothing to kill with, more often
		mine.clear();
	if (chance(50))
		for (CInventoryItem* i : mine)
			if (CWeapon* w = dynamic_cast<CWeapon*>(i))
				if (!w->m_ammoTypes.empty())
					w->loaded = 0;
	try
	{
		npc.update_best_item_info_impl();
	}
	catch (const RigScriptError&)
	{
		note("the script failed");
	}
#ifdef XR_USE_RUST
	const auto& chosen = npc.fight();
	const CInventoryItem* const all[] = {chosen.weapon, chosen.ammo, chosen.seen_weapon, chosen.seen_ammo};
#else
	const CInventoryItem* const all[] = {npc.m_best_item_to_kill, npc.m_best_ammo, npc.m_best_found_item_to_kill, npc.m_best_found_ammo};
#endif
	note("fights with %d and %d, wants %d and %d", id_of(all[0]), id_of(all[1]), id_of(all[2]), id_of(all[3]));
}
