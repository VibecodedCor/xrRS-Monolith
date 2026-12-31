// Test-rig stand-in for what the settings of a stalker include: sections that have lines of the same names.
#pragma once
#include "common.h"

struct RigSettings
{
	std::map<std::string, std::map<std::string, std::string>> all;
	bool section_exist(LPCSTR s) const { return all.count(s) != 0; }
	bool line_exist(LPCSTR s, LPCSTR l) const { return section_exist(s) && all.at(s).count(l) != 0; }
	LPCSTR r_string(LPCSTR s, LPCSTR l) const { if (!line_exist(s, l)) rig_fail(l); return all.at(s).at(l).c_str(); }
	float r_float(LPCSTR s, LPCSTR l) const { return (float)atof(r_string(s, l)); }
	u32 r_u32(LPCSTR s, LPCSTR l) const { return (u32)atoi(r_string(s, l)); }
};
extern RigSettings rig_settings;
#define pSettings (&rig_settings)
typedef int CHARACTER_RANK_VALUE;
class CObject;
class CInventoryItem;
class CCoverPoint;

struct RigProfile { std::string weights; LPCSTR critical_wound_weights() const { return weights.c_str(); } };

#ifdef XR_USE_RUST
struct Fmatrix;
#include "_fighter.h"
#include "xr_rs_config.h"
#endif

struct CAI_Stalker
#ifdef XR_USE_RUST
	: RigFighter
#endif
{
	shared_str section = "stalker";
	RigProfile profile;
	int rank = 0;
	const shared_str& cNameSect() const { return section; }
	const RigProfile& SpecificCharacter() const { return profile; }
	int Rank() const { return rank; }
	void reinit();
	void reload(LPCSTR section);
	void net_Spawn();

#ifdef XR_USE_RUST
	~CAI_Stalker() { xr_rs_stalker_fighter_free(m_fighter); }
#else
	float m_disp_walk_stand, m_disp_walk_crouch, m_disp_run_stand, m_disp_run_crouch, m_disp_stand_stand, m_disp_stand_crouch,
		m_disp_stand_stand_zoom, m_disp_stand_crouch_zoom;
#define RIG_RANGE(weapon, range) u32 m_##weapon##_min_queue_size_##range, m_##weapon##_max_queue_size_##range, \
	m_##weapon##_min_queue_interval_##range, m_##weapon##_max_queue_interval_##range;
#define RIG_BURSTS(weapon) RIG_RANGE(weapon, far) RIG_RANGE(weapon, medium) RIG_RANGE(weapon, close) \
	float m_##weapon##_queue_fire_dist_med, m_##weapon##_queue_fire_dist_far;
	RIG_BURSTS(pstl) RIG_BURSTS(shtg) RIG_BURSTS(snp) RIG_BURSTS(mchg) RIG_BURSTS(auto)
	float m_power_fx_factor, m_fRankImmunity, m_fRankVisibility, m_fRankDisperison;
	xr_vector<float> m_critical_wound_weights;
	bool m_can_select_weapon, m_item_actuality, m_sell_info_actuality, m_can_kill_enemy, m_can_kill_member, m_best_cover_actual,
		m_throw_actual, m_throw_enabled, m_can_throw_grenades;
	const void *m_best_item_to_kill, *m_best_ammo, *m_best_found_item_to_kill, *m_best_found_ammo, *m_best_cover, *m_throw_ignore_object;
	float m_best_item_value, m_pick_distance, m_best_cover_value;
	u32 m_pick_frame_id, m_last_throw_time, m_throw_time_interval;
	Fvector m_computed_object_position, m_computed_object_direction, m_throw_target_position, m_throw_position, m_throw_velocity,
		m_throw_collide_position;
#endif
};
