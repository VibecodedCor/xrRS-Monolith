// Hits stalkers: `rig <seed> <steps>`.
// Everything that comes of it goes to stdout, to be compared.
#include "game.h"
#include "main.h"
#ifdef XR_USE_RUST
#include "xr_rs_stalker_hits.h"
extern "C" void xr_rs_stalker_feel_hit_alone(const XrRsStalkerBlow* blow, const XrRsStalkerHitHost* host); // only for the rigs

void rig_feel_hit(const xr_rs_stalker_himself* himself, const XrRsStalkerBlow* blow, const XrRsStalkerHitHost* host)
{
	typedef XrRsStalkerHitAsk Ask;
	struct Both { CAI_Stalker& npc; const XrRsStalkerBlow& blow; const XrRsStalkerHitHost& host; } both = {*himself->npc, *blow, *host};
	const XrRsStalkerHitHost first = {&both, [](void* ctx, Ask what, u32 a, u32 b) -> u32
	{
		const auto& [npc, blow, host] = *(Both*)ctx;
		switch (what)
		{
		case Ask::BeAlert: npc.set_mental_state(eMentalStateDanger);
			return 0;
		case Ask::SeesHitter: return npc.sees;
		case Ask::NoticeHitter:
			npc.add_not_yet_visible_object({dynamic_cast<const CGameObject*>(blow.hitter), 1.f, Device.dwTimeGlobal - 1, Device.dwTimeGlobal});
			npc.add_visible_object(blow.hitter, blow.time_delta);
			return 0;
		case Ask::HasHitter: return !!blow.hitter;
		case Ask::HasCover: return !!npc.his_cover;
		case Ask::IsHitBySelf: return blow.hitter->ID() == npc.ID();
		}
		return host(what, a, b);
	}};
	xr_rs_stalker_feel_hit_alone(blow, &first);
}
#endif

CAI_Stalker* rig_hit_one;
static CAI_Stalker stalkers[4];
static CEntityAlive monster;
static CGameObject anomaly;
static CObject* const everybody[] = {&stalkers[0], &stalkers[1], &stalkers[2], &stalkers[3], &monster, &anomaly, nullptr};
static CCoverPoint covers[3];
static CInventoryItem weapon;
static SBoneProtections armor[2];

void set_up()
{
	for (u16 i = 0; i < 6; ++i)
		everybody[i]->id = i;
	for (CCoverPoint& c : covers)
		c.place.set(real(-9, 9), 0, 0);
}

bool rig_script(LPCSTR what, const CAI_Stalker* npc, float& power, Fvector& dir, u16 bone)
{
	note("%s %d: %.9g into %d", what, npc->ID(), power, bone);
	if (chance(5))
		throw RigScriptError();
	if (chance(20)) power = real(0, 3);
	if (chance(20)) dir.x = real(-1, 1);
	if (chance(5)) const_cast<CAI_Stalker*>(npc)->alive = false;
	return chance(80);
}

void step()
{
	Device.dwTimeGlobal += pick(300);
	Device.fTimeDelta = real(0, .1f);
	for (SBoneProtections& a : armor)
		a = {chance(10) ? 1e-6f : real(0, .5f), chance(20) ? 1.f : real(.1f, 2), real(0, .3f)};
	monster.alive = !chance(20);
	for (CAI_Stalker& s : stalkers)
	{
		s.alive = !chance(10), s.is_wounded = chance(20), s.is_critical = chance(20), s.will_be_critical = chance(50);
		s.is_invulnerable = chance(20), s.sees = chance(40), s.minds_cover = chance(70), s.has_script = chance(50), s.has_wound_script = chance(50);
		s.enemies = pick(32), s.his_cover = chance(20) ? nullptr : &covers[pick(3)], s.weapon = chance(20) ? nullptr : &weapon;
		s.m_boneHitProtection = chance(20) ? nullptr : &armor[pick(2)];
		s.m_fight.rank_immunity = real(.2f, 2);
		s.m_hit_callback = nullptr;
		CAI_Stalker* const npc = &s;
		if (chance(50))
			s.m_hit_callback = [npc](SHit* hit) { return rig_script("callback of", npc, hit->power, hit->dir, hit->boneID); };
	}
	CAI_Stalker& npc = *(rig_hit_one = &stalkers[pick(4)]);
	npc.has_chosen = false;
	SHit hit = {chance(10) ? 0.f : chance(10) ? 1e-8f : chance(10) ? 3e-6f : real(0, 2), Fvector().set(real(-1, 1), 0, 1), everybody[pick(7)], u16(pick(6)),
		ALife::EHitType(chance(60) ? 2 : pick(3)), chance(20) ? armor[0].armor : real(0, 1.5f)};
	note("%d with %.9g by %d", npc.ID(), hit.power, who(hit.who));
	try
	{
		npc.Hit(&hit);
	}
	catch (RigScriptError)
	{
		note("a script has failed");
	}
	note("he is %d %d, the hit still %.9g %d", npc.alive, npc.is_critical, hit.power, hit.add_wound);
}
