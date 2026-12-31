// What the stalker of the piece "stalker" knows, and his squad, for the C++ from before Rust had them.
#pragma once
namespace MemorySpace
{
	struct CObjectParams { Fvector m_position; u32 m_level_vertex_id; };
	struct CMemoryInfo
	{
		const CGameObject* m_object = nullptr;
		u32 m_level_time = 0, m_last_level_time = 0;
		CObjectParams m_object_params = {}, m_self_params = {};
	};
	struct CHitObject { u32 m_level_time; };
}
using MemorySpace::CMemoryInfo;
struct CDangerObject
{
	Fvector at;
	const CEntityAlive* who = nullptr;
	Fvector position() const { return at; }
	const CEntityAlive* object() const { return who; }
};
struct CMemoryManager
{
	const CEntityAlive* own;
	explicit CMemoryManager(const CEntityAlive* _own) : own(_own) {}

	struct Enemies
	{
		const CEntityAlive *now = nullptr, *last = nullptr;
		bool may_change = true;
		const CEntityAlive* selected() const { return now; }
		const CEntityAlive* last_enemy() const { return last; }
		bool enable_enemy_change() const { return may_change; }
		void enable_enemy_change(bool v) { may_change = v; }
	} enemies;
	struct Dangers
	{
		CDangerObject one;
		bool any = false;
		u32 since = 0;
		const CDangerObject* selected() const { return any ? &one : nullptr; }
		void time_line(u32 t) { since = t; }
	} dangers;
	struct Items { const CGameObject* now = nullptr; const CGameObject* selected() const { return now; } } items;
	xr_vector<RigKnown> all;
	std::set<const CObject*> disabled;
	const RigKnown* known(const CObject* o) const { for (auto& k : all) if (k.who == o) return &k; return nullptr; }

	struct Hits
	{
		const CMemoryManager* of;
		mutable MemorySpace::CHitObject last;
		const MemorySpace::CHitObject* hit(const CEntityAlive* e) const
		{
			const RigKnown* const k = of->known(e);
			if (!k || !k->hit)
				return nullptr;
			last.m_level_time = k->as_hit.time;
			return &last;
		}
	} hits{this};
	struct Eyes
	{
		const CMemoryManager* of;
		bool visible_now(const CObject* o) const { const RigKnown* const k = of->known(o); return k && k->seen && k->visible; }
		u32 visible_object_time_last_seen(const CObject* o) const { const RigKnown* const k = of->known(o); return k && k->seen ? k->as_seen.time : u32(-1); }
	} eyes{this};
	Enemies& enemy() { return enemies; }
	Dangers& danger() { return dangers; }
	Items& item() { return items; }
	Hits& hit() { return hits; }
	Eyes& visual() { return eyes; }
	// The newest that he knows, and nothing if he is dead
	CMemoryInfo memory(const CObject* o) const
	{
		CMemoryInfo result;
		const RigKnown* const k = known(o);
		if (!k || !own->g_Alive() || (!k->seen && !k->hit))
			return result;
		const RigKnown::Moment& m = k->hit && (!k->seen || k->as_hit.time > k->as_seen.time) ? k->as_hit : k->as_seen;
		result.m_object = k->who;
		result.m_level_time = m.time;
		result.m_last_level_time = m.previous;
		result.m_object_params = {m.place, m.vertex};
		result.m_self_params = {m.own, m.own_vertex};
		return result;
	}
	void enable(const CObject* o, bool v) { if (v) disabled.erase(o); else disabled.insert(o); }

	// ---- for the rig ----
	void know(const xr_vector<RigKnown>& what) { all = what; disabled.clear(); }
	void fight(const CEntityAlive* now, const CEntityAlive* last, bool may_change) { enemies.now = now; enemies.last = last; enemies.may_change = may_change; }
	void fear(const Fvector* at, const CEntityAlive* who) { dangers.any = at; dangers.since = 0; if (at) dangers.one.at = *at; dangers.one.who = who; }
	void tell() const
	{
		note("may change enemy %d, no danger until %d", enemies.may_change, dangers.since);
		for (auto& k : all)
			if (k.seen || k.hit)
				note("minds %x: %d", k.who->ID(), !disabled.count(k.who));
	}
};

struct CMemberOrder
{
	CAI_Stalker* who = nullptr;
	const CCoverPoint* place = nullptr;
	bool goes_round = false, fights = false;
	CAI_Stalker& object() const { return *who; }
	const CCoverPoint* cover() const { return place; }
	void cover(const CCoverPoint* c) { place = c; }
	void detour(bool v) { goes_round = v; }
};
struct CDangerCoverLocation
{
	CDangerCoverLocation(const CCoverPoint* c, u32 time, u32 interval, float radius, u32 mask = u32(-1))
	{
		note("dangerous cover %d %d %g %x", time, interval, radius, mask);
		note_at("cover", c->position());
	}
};
struct CAgentMemberManager
{
	xr_vector<CMemberOrder*> all;
	mutable xr_vector<CMemberOrder*> fighters;
	bool may_cry = false, group = false;
	xr_vector<CMemberOrder*>& members() { return all; }
	xr_vector<CMemberOrder*>& combat_members() const
	{
		fighters.clear();
		for (auto* m : all)
			if (m->fights)
				fighters.push_back(m);
		return fighters;
	}
	CMemberOrder& member(const CAI_Stalker* who) const { for (auto* m : all) if (m->who == who) return *m; rig_fail("no member"); }
	u32 mask(const CAI_Stalker* who) const { for (u32 i = 0; i < all.size(); ++i) if (all[i]->who == who) return 1 << i; rig_fail("no member"); }
	bool registered_in_combat(const CAI_Stalker* who) const { return member(who).fights; }
	void register_in_combat(const CAI_Stalker* who) { member(who).fights = true; }
	void unregister_in_combat(const CAI_Stalker* who) { member(who).fights = false; }
	u32 going_round() const { u32 n = 0; for (auto* m : all) n += m->goes_round; return n; }
	bool can_detour() const { return !going_round() || going_round() < all.size() / 2; }
	bool cover_detouring() const { return going_round() != 0; }
	bool can_cry_noninfo_phrase() const { return may_cry; }
	bool group_behaviour() const { return group; }
};
struct CAgentManager
{
	CAgentMemberManager people;
	struct Enemies
	{
		xr_vector<int> all;
		const CEntityAlive* wounded = nullptr;
		bool done = false;
		u16 by = 0xffff;
		const xr_vector<int>& enemies() const { return all; }
		bool wounded_processed(const CEntityAlive* e) const { return e == wounded && done; }
		void wounded_processed(const CEntityAlive* e, bool v) { if (e == wounded && by != 0xffff) done = v; }
		u16 wounded_processor(const CEntityAlive* e) const { return e == wounded ? by : u16(-1); }
	} enemies;
	struct Locations { void add(CDangerCoverLocation* l) { xr_delete(l); } } places;
	CAgentMemberManager& member() { return people; }
	Enemies& enemy() { return enemies; }
	Locations& location() { return places; }

	// ---- for the rig ----
	void be(const RigSquad&);
	void tell();
};
