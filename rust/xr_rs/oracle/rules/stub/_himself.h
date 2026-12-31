// What the stalker of the piece "stalker" knows, and his squad, for today's engine: Rust has them, and the rules ask it.
#pragma once
#define DECLARE_SCRIPT_REGISTER_FUNCTION
enum ESoundTypes : u32 {};
#include "xr_rs_npc_memory.h"
#include "danger_object.h"
#include "xr_rs_stalker_squad.h"
template <class T> IC MemorySpace::CMemoryObject<T>::CMemoryObject() { m_squad_mask.one(); m_object = 0; }

struct CMemoryManager
{
	const CEntityAlive* own;
	CNpcMind m_mind;
	xr_rs_npc_mind* mine;
	xr_rs_npc_squad* shared = nullptr;
	explicit CMemoryManager(CAI_Stalker* _own);
	const CNpcMind& mind() const { return m_mind; }

	struct Enemies { const xr_rs_npc_mind* m; const CEntityAlive* selected() const { return m->enemy; } };
	struct Dangers { const xr_rs_npc_mind* m; const CDangerObject* selected() const { return m->danger; } };
	struct Items { const CGameObject* now = nullptr; const CGameObject* selected() const { return now; } } items;
	struct Eyes { const CNpcMind& of; bool visible_now(const CObject* o) const { return !!of.with_game(xr_rs_npc_sees, o, 0); } };
	Enemies enemy() const { return {mine}; }
	Dangers danger() const { return {mine}; }
	Items& item() { return items; }
	Eyes visual() const { return {m_mind}; }

	// ---- for the rig ----
	void know(const xr_vector<RigKnown>& what);
	void fight(const CEntityAlive* now, const CEntityAlive* last, bool may_change) { mine->enemy = now; mine->last_enemy = last; mine->may_change_enemy = may_change; }
	void fear(const Fvector* at, const CEntityAlive* who);
	void tell() const;
};

struct CAgentManager
{
	xr_rs_stalker_squad* m_squad = xr_rs_stalker_squad_new(nullptr);
	RigSquad now;
	const xr_rs_stalker_squad* rust() const { return m_squad; }
	CAI_Stalker& member(u32 i) const { return *(CAI_Stalker*)now.members[i].who; }
	u32 member_count() const { return xr_rs_stalker_squad_count(m_squad); }
	u32 combat_member_count() const { return xr_rs_stalker_squad_fighter_count(m_squad); }
	u32 enemy_count() const { return now.enemy_count; }
	u64 mask(const CAI_Stalker* who) const { return xr_rs_stalker_squad_mask(m_squad, (const CObject*)who); }
	const CCoverPoint* cover(const CAI_Stalker* who) const { return xr_rs_stalker_squad_cover(m_squad, (const CObject*)who); }
	bool cover_detouring() const { return xr_rs_stalker_squad_detour_count(m_squad) != 0; }
	bool can_cry_noninfo_phrase() const { return now.may_cry; }
	bool group_behaviour() const { return now.group; }
	void avoid(const CCoverPoint* c, u32 lasts, float radius, u64 by = u64(-1))
	{
		note("dangerous cover %d %d %g %x", Device.dwTimeGlobal, lasts, radius, u32(by));
		note_at("cover", c->position());
	}

	// ---- for the rig ----
	void be(const RigSquad&);
	void tell();
};
