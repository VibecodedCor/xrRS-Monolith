// Where the stalker of the piece "stalker" looks: Rust decides. For today's engine only.
#pragma once
#include "sight_action.h"

extern "C" bool xr_rs_looks_get(const xr_rs_looks* looks, u32 id, CSightAction* out, float* weight, u32* lasts); // only for the rigs

struct CSightManager
{
	xr_rs_looks* m_rust = xr_rs_looks_new();
	const xr_rs_looks* rust() const { return m_rust; }
	static void tell(LPCSTR what, const CSightAction& a)
	{
		const CGameObject* const who = a.m_object_to_look;
		const bool shoots = a.m_sight_type == SightManager::eSightTypeFireObject;
		note("%s %d %x %d", what, shoots ? SightManager::eSightTypeObject : a.m_sight_type, who ? who->ID() : 0,
			a.m_torso_look | (shoots || a.m_path) << 1 | a.m_no_pitch << 2);
		note_at("at", a.m_vector3d);
	}
	// ---- as the C++ from before, `tell` writes what became of it ----
	template <class... A> void setup(const A&... a) { const CSightAction look(a...); xr_rs_looks_set(m_rust, &look); }
	void setup(const CSightAction& a) { xr_rs_looks_set(m_rust, &a); }
	void clear() { xr_rs_looks_clear(m_rust); }
	void tell() const
	{
		CSightAction now(SightManager::ESightType(-1));
		xr_rs_looks_current(m_rust, &now);
		if (now.m_sight_type == SightManager::ESightType(-1))
			note("looks nowhere");
		else
			tell("looks", now);
		for (u32 id = 0; id < 2; ++id)
		{
			float weight;
			u32 lasts;
			if (!xr_rs_looks_get(m_rust, id, &now, &weight, &lasts))
				continue;
			note("looks for %d with %g", lasts, weight);
			tell("in turn", now);
		}
	}
};
