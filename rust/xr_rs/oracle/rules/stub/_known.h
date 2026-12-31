// What one NPC knows and who is in his squad, put into Rust by the pieces "stalker" and "evaluators". To be included by
// their .cpp, once.
#pragma once
const CEntityAlive* rig_find(u16 id); // or null
const Fvector& rig_place(const CObject* object);
float rig_middle(const CObject* object); // how high it is

#ifndef RIG_PLACES // where an object keeps its places, for whoever has them
#define RIG_PLACES(object) 0, 0
#endif

const xr_rs_npc_fields* CNpcMind::fields()
{
	static const CObject one;
	const auto place = [](const void* field) { return u32((const u8*)field - (const u8*)&one); };
	static const xr_rs_npc_fields measured = {place(&one.props), place(&one.parent), 1u << 31, RIG_PLACES(one)};
	return &measured;
}
CNpcMind::CNpcMind(CCustomMonster* object, CAI_Stalker* stalker) : m_own_squad(nullptr), m_object(object), m_stalker(stalker), m_client(nullptr)
{
	m_rust = xr_rs_npc_mind_new((const CObject*)object, 1, nullptr, fields());
	m_rust->max_hits = 10;
}
CNpcMind::~CNpcMind() {}
CNpcMind::Call::Call(const CNpcMind& _mind) : mind(_mind), host{this, &CNpcMind::ask, Device.dwTimeGlobal, 0} {}
u64 CNpcMind::ask(void*, u32 what, u64 a, u64 b)
{
	switch (XrRsNpcAsk(what))
	{
	case XrRsNpcAsk::IsAlive: return dynamic_cast<const CEntityAlive*>((const CObject*)a)->g_Alive();
	case XrRsNpcAsk::Find:
		if (const CObject* const found = rig_find(u16(a)))
			return (u64)found;
		rig_fail("nobody has this id");
	case XrRsNpcAsk::Position: *(Fvector*)b = rig_place((const CObject*)a);
		return 1;
	case XrRsNpcAsk::Fill: // Rust only looks at where the middle is
		{
			MemorySpace::CMemoryObject<CGameObject> now;
			now.m_object_params.m_position = rig_place((const CObject*)a);
			now.m_object_params.m_position.y = rig_middle((const CObject*)a);
			memcpy((void*)b, &now, sizeof(now));
			return 0;
		}
	case XrRsNpcAsk::DangerFactors: std::fill_n((float*)b, 8, 1.f);
		return 0;
	case XrRsNpcAsk::IsSelfAlive: return 1;
	}
	return 0;
}

// As from a saved game
extern "C" u32 xr_rs_npc_load(const xr_rs_npc_mind* mind, const void* data, u32 size, const void* = nullptr); // only rigs call it now

static void rig_know(const CNpcMind& mind, xr_rs_npc_squad*& shared, const xr_vector<RigKnown>& what)
{
	std::string saved;
	const auto put = [&](const auto& value) { saved.append((const char*)&value, sizeof(value)); };
	const auto put_moment = [&](const RigKnown& k, const RigKnown::Moment& m)
	{
		put(k.who->ID());
		put(m.vertex), put(m.place), put(m.own_vertex), put(m.own);
		put(Device.dwTimeGlobal - m.time), put(Device.dwTimeGlobal - m.previous);
	};
	put(u8(std::count_if(what.begin(), what.end(), [](auto& k) { return k.seen; })));
	for (auto& k : what)
		if (k.seen)
			put_moment(k, k.as_seen), put(u64(k.visible));
	put(u8(0)); // sounds
	put(u8(std::count_if(what.begin(), what.end(), [](auto& k) { return k.hit; })));
	for (auto& k : what)
		if (k.hit)
			put_moment(k, k.as_hit), put(Fvector{}), put(u16(0)), put(1.f);
	put(0u); // dangers that he ignores
	if (shared)
		xr_rs_npc_squad_free(shared);
	shared = xr_rs_npc_squad_new(CNpcMind::fields());
	xr_rs_npc_join(mind.get(), shared);
	const u32 read = mind.with_game(xr_rs_npc_load, (const void*)saved.data(), u32(saved.size()));
	R_ASSERT(read == saved.size());
}

extern "C" void xr_rs_npc_forget_dangers(const xr_rs_npc_mind* mind); // only rigs call it now

// He is in no squad afterwards, and fights nobody
static void rig_fear(const CNpcMind& mind, const CDangerObject* what)
{
	mind->enemy = mind->last_enemy = nullptr;
	mind->may_change_enemy = true;
	mind->time_line = 0;
	xr_rs_npc_forget_dangers(mind.get());
	xr_rs_npc_join(mind.get(), nullptr); // else he fears whoever has hit him
	if (what)
		mind.with_game(xr_rs_npc_add_danger, what);
	mind.with_game(xr_rs_npc_update, 0.f);
	R_ASSERT((what != nullptr) == (mind->danger != nullptr));
}

// Whoever is asked about is wounded, and there is only `wounded`
static u64 about_squad(void* wounded, const CObject* object, XrRsStalkerSquadAsk what, u64 a)
{
	switch (what)
	{
	case XrRsStalkerSquadAsk::Id: return object->ID();
	case XrRsStalkerSquadAsk::Place: return (u64)&rig_place(object);
	case XrRsStalkerSquadAsk::NextEnemy: return (*(u32*)a)++ ? 0 : (u64)wounded;
	case XrRsStalkerSquadAsk::IsWounded: return 1;
	}
	return 0;
}
