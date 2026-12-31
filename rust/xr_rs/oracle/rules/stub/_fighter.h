// What Rust keeps of a stalker (src/stalkers/fighter.rs), as CAI_Stalker has it: for the stalkers of several rigs, who
// may write to it.
#pragma once
#include "xr_rs_stalker_fighter.h"

struct RigFighter
{
	xr_rs_stalker_fighter* m_fighter = xr_rs_stalker_fighter_new(Device.dwTimeGlobal);
	XrRsStalkerFighterView& m_fight = const_cast<XrRsStalkerFighterView&>(*xr_rs_stalker_fighter_view(m_fighter));
	const XrRsStalkerFighterView& fight() const { return m_fight; }
	u32 setting(XrRsStalkerSetting which) const { return m_fight.settings[u32(which)]; }
	void set(XrRsStalkerSetting which, u32 value) { xr_rs_stalker_fighter_set(m_fighter, which, value); }
	u32 anomaly_since() const { return setting(XrRsStalkerSetting::AnomalySince); }
	u32 anomalies_ignored_until() const { return setting(XrRsStalkerSetting::AnomaliesIgnoredUntil); }
	bool minds_anomalies() const { return !!setting(XrRsStalkerSetting::MindsAnomalies); }
	bool hurt_by_anomalies() const { return !!setting(XrRsStalkerSetting::IsHurtByAnomalies); }
	bool take_items_enabled() const { return !!setting(XrRsStalkerSetting::TakesItems); }
	bool death_sound_enabled() const { return !!setting(XrRsStalkerSetting::HasDeathSound); }
	bool take_ignored(const CObject* object) { return !!xr_rs_stalker_fighter_take_left(m_fighter, object); }
};
