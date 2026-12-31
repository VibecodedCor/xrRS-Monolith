// Spawns stalkers with settings at random: `rig <seed> <steps>`.
// What they begin with goes to stdout, to be compared between modes.
#include "game.h"
#undef pSettings
#include "main.h"
#ifdef XR_USE_RUST
extern "C" const float* xr_rs_stalker_fighter_wound_weights(const xr_rs_stalker_fighter* fighter, u32* count); // only for the rigs
#endif

RigSettings rig_settings;

static LPCSTR const weapons[] = {"pstl", "shtg", "snp", "mchg", "auto"};
static LPCSTR const ranges[] = {"close", "medium", "far"};
static LPCSTR const limits[] = {"min_queue_size", "max_queue_size", "min_queue_interval", "max_queue_interval"};

void set_up()
{
	// The original reads this once
	for (LPCSTR what : {"immunities", "visibility", "dispersion"})
		for (LPCSTR who : {"novice", "experienced"})
			rig_settings.all["ranks_properties"][std::string(what) + "_" + who + "_k"] = std::to_string(real(0, 2));
}

static void fill(std::map<std::string, std::string>& section)
{
	section.clear();
	const u32 there = pick(4) * 33;
	for (LPCSTR weapon : weapons)
	{
		for (LPCSTR range : ranges)
			for (LPCSTR limit : limits)
				if (chance(there)) section[std::string(weapon) + "_" + limit + "_" + range] = std::to_string(pick(5000));
		for (LPCSTR range : {"close", "med", "far"})
			if (chance(there)) section[std::string(weapon) + "_queue_fire_dist_" + range] = std::to_string(real(0, 60));
	}
	section["power_fx_factor"] = "1"; // the C++ read it, and nothing used it
	for (LPCSTR how : {"walk_stand", "walk_crouch", "run_stand", "run_crouch", "stand_stand", "stand_crouch", "stand_stand_zoom", "stand_crouch_zoom"})
		section[std::string("disp_") + how] = std::to_string(real(0, 9));
}

static void show(const CAI_Stalker& npc)
{
#ifdef XR_USE_RUST
	const XrRsStalkerFighterView& v = npc.fight();
	const auto is = [&](XrRsStalkerSetting which) { return npc.setting(which); };
	u32 weight_count;
	const float* const weights = xr_rs_stalker_fighter_wound_weights(npc.m_fighter, &weight_count);
	const std::vector<float> spread(v.spread, v.spread + 8);
	const std::vector<u32> bursts(&v.bursts[0][0], &v.bursts[0][0] + 60);
	const std::vector<float> distances(&v.burst_distances[0][0], &v.burst_distances[0][0] + 10);
	note("rank %.9g %.9g", v.rank_immunity, v.rank_spread);
	note("kills with %p %p %p %p, holds %p %d", v.weapon, v.ammo, v.seen_weapon, v.seen_ammo, v.cover, v.is_cover_good);
	note("throws %p %d %d, %.9g %.9g %.9g", v.throw_ignores, v.is_throw_good, v.is_throw_free, v.throw_target.x, v.throw_from.y, v.throw_velocity.z);
	note("may throw %u every %u, last %u; may choose %u; kills %d %d", is(XrRsStalkerSetting::CanThrow), is(XrRsStalkerSetting::ThrowPause),
	     is(XrRsStalkerSetting::LastThrow), is(XrRsStalkerSetting::CanSelectWeapon), v.can_kill_enemy, v.can_kill_member);
#else
	const std::vector<float> spread = {npc.m_disp_walk_stand, npc.m_disp_walk_crouch, npc.m_disp_run_stand, npc.m_disp_run_crouch,
		npc.m_disp_stand_stand, npc.m_disp_stand_crouch, npc.m_disp_stand_stand_zoom, npc.m_disp_stand_crouch_zoom};
#define RANGE(weapon, range) npc.m_##weapon##_min_queue_size_##range, npc.m_##weapon##_max_queue_size_##range, \
	npc.m_##weapon##_min_queue_interval_##range, npc.m_##weapon##_max_queue_interval_##range
#define BURSTS(weapon) RANGE(weapon, close), RANGE(weapon, medium), RANGE(weapon, far)
#define DISTANCES(weapon) npc.m_##weapon##_queue_fire_dist_med, npc.m_##weapon##_queue_fire_dist_far
	const std::vector<u32> bursts = {BURSTS(pstl), BURSTS(shtg), BURSTS(snp), BURSTS(mchg), BURSTS(auto)};
	const std::vector<float> distances = {DISTANCES(pstl), DISTANCES(shtg), DISTANCES(snp), DISTANCES(mchg), DISTANCES(auto)};
	const float* const weights = npc.m_critical_wound_weights.data();
	const u32 weight_count = u32(npc.m_critical_wound_weights.size());
	note("rank %.9g %.9g", npc.m_fRankImmunity, npc.m_fRankDisperison);
	note("kills with %p %p %p %p, holds %p %d", npc.m_best_item_to_kill, npc.m_best_ammo, npc.m_best_found_item_to_kill, npc.m_best_found_ammo,
	     npc.m_best_cover, npc.m_best_cover_actual);
	note("throws %p %d %d, %.9g %.9g %.9g", npc.m_throw_ignore_object, npc.m_throw_actual, npc.m_throw_enabled, npc.m_throw_target_position.x,
	     npc.m_throw_position.y, npc.m_throw_velocity.z);
	note("may throw %u every %u, last %u; may choose %u; kills %d %d", npc.m_can_throw_grenades, npc.m_throw_time_interval, npc.m_last_throw_time,
	     npc.m_can_select_weapon, npc.m_can_kill_enemy, npc.m_can_kill_member);
#endif
	for (float f : spread) note("spread %.9g", f);
	for (u32 i = 0; i < 60; ++i) note("%s %s %s %u", weapons[i / 12], ranges[i / 4 % 3], limits[i % 4], bursts[i]);
	for (float f : distances) note("distance %.9g", f);
	for (u32 i = 0; i < weight_count; ++i) note("wound %.9g", weights[i]);
}

void step()
{
	fill(rig_settings.all["stalker"]);
	fill(rig_settings.all["bursts"]);
	const u32 which = pick(4);
	rig_settings.all["stalker"]["fire_queue_section"] = which < 2 ? "bursts" : which == 2 ? "" : "nowhere";

	CAI_Stalker npc;
	for (u32 i = pick(7); i; --i)
		npc.profile.weights += (npc.profile.weights.empty() ? "" : ",") + std::to_string(real(0, 1));
	npc.rank = int(pick(140)) - 20;
	npc.reload("stalker");
	npc.reinit();
	npc.net_Spawn();
	show(npc);
}
