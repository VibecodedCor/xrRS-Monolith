// The squads of the original with the names that they have today.
#pragma once
#include "agent_corpse_manager.h"
#include "agent_enemy_manager.h"
#include "agent_explosive_manager.h"
#include "agent_location_manager.h"
#include "agent_member_manager.h"
#include "agent_manager_planner.h"
#include "danger_cover_location.h"
#include "danger_object_location.h"

struct Agents
{
	enum Reaction { Corpse, Grenade };
	mutable CAgentManager all;
	explicit Agents(const xr_rs_npc_squad* lists) { all.memory().lists = lists; }
	void update() { all.update(); }
	void remove_links(CObject* o) { all.remove_links(o); }

	void add(CEntity* o) { all.member().add(o); }
	void remove(CEntity* o) { all.member().remove(o); }
	u32 member_count() const { return all.member().members().size(); }
	CAI_Stalker& member(u32 i) const { return all.member().members()[i]->object(); }
	u64 mask(const CAI_Stalker* m) const { return all.member().mask(m); }
	void register_in_combat(const CAI_Stalker* m) { all.member().register_in_combat(m); }
	void unregister_in_combat(const CAI_Stalker* m) { all.member().unregister_in_combat(m); }
	bool registered_in_combat(const CAI_Stalker* m) const { return all.member().registered_in_combat(m); }
	u32 combat_member_count() const { return all.member().combat_members().size(); }
	bool can_detour() const { return all.member().can_detour(); }
	bool cover_detouring() const { return all.member().cover_detouring(); }
	void detour(const CAI_Stalker* m, bool value) { all.member().member(m).detour(value); }
	bool can_cry_noninfo_phrase() const { return all.member().can_cry_noninfo_phrase(); }
	bool can_throw_grenade(const Fvector& at) const { return all.member().can_throw_grenade(at); }
	void on_throw_completed() { all.member().on_throw_completed(); }
	u32 throw_time_interval() const { return all.member().throw_time_interval(); }
	void throw_time_interval(u32 value) { all.member().throw_time_interval(value); }

	void distribute_enemies() { all.enemy().distribute_enemies(); }
	u32 enemy_count() const { return all.enemy().enemies().size(); }
	bool useful_enemy(const CEntityAlive* o, const CAI_Stalker* m) const { return all.enemy().useful_enemy(o, m); }
	u16 wounded_processor(const CEntityAlive* o) const { return all.enemy().wounded_processor(o); }
	void set_wounded_processed(const CEntityAlive* o) { all.enemy().wounded_processed(o, true); }
	bool wounded_processed(const CEntityAlive* o) const { return all.enemy().wounded_processed(o); }
	bool assigned_wounded(const CEntityAlive* o, const CAI_Stalker* m) const { return all.enemy().assigned_wounded(o, m); }

	void register_corpse(CAI_Stalker* o)
	{
		const auto& corpses = all.corpse().corpses();
		if (std::find(corpses.begin(), corpses.end(), o) == corpses.end())
			all.corpse().register_corpse(o);
	}
	void register_explosive(const CGameObject* o) { all.explosive().register_explosive(dynamic_cast<const CExplosive*>(o), o); }
	const CGameObject* reaction(const CAI_Stalker* m, int to, u32& since) const
	{
		CMemberOrder& order = all.member().member(m);
		if (to ? !order.grenade_reaction().m_processing : !order.member_death_reaction().m_processing)
			return nullptr;
		since = to ? order.grenade_reaction().m_time : order.member_death_reaction().m_time;
		return to ? order.grenade_reaction().m_game_object : order.member_death_reaction().m_member;
	}
	void clear_reaction(const CAI_Stalker* m, int to)
	{
		CMemberOrder& order = all.member().member(m);
		to ? order.grenade_reaction().clear() : order.member_death_reaction().clear();
	}

	const CCoverPoint* cover(const CAI_Stalker* m) const { return all.member().member(m).cover(); }
	void cover(const CAI_Stalker* m, const CCoverPoint* c) { all.member().member(m).cover(c); }
	void make_suitable(CAI_Stalker* m, const CCoverPoint* c) const { all.location().make_suitable(m, c); }
	bool suitable(const CAI_Stalker* m, const CCoverPoint* c, bool minds_enemies) const { return all.location().suitable(const_cast<CAI_Stalker*>(m), c, minds_enemies); }
	float danger(const CCoverPoint* c, const CAI_Stalker* m) const { return all.location().danger(c, const_cast<CAI_Stalker*>(m)); }
	u32 teammates_near(const CAI_Stalker* m, const Fvector& at) const // from cover_evaluators.cpp
	{
		u32 count = 0;
		if (member_count() > 1)
			for (auto& it : all.member().members())
				if (it->object().ID() != m->ID() && it->object().Position().distance_to_sqr(at) < 2.25f)
					++count;
		return count;
	}
	void avoid(const CGameObject* o, u32 lasts, float radius) { all.location().add(new CDangerObjectLocation(o, Device.dwTimeGlobal, lasts, radius)); }
	void avoid(const CCoverPoint* c, u32 lasts, float radius, u64 members) { all.location().add(new CDangerCoverLocation(c, Device.dwTimeGlobal, lasts, radius, members)); }
};
