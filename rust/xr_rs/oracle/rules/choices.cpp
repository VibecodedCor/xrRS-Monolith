// Plays stalkers who hold covers: `rig <seed> <steps>`.
// What they ask of the world and what comes of it goes to stdout, to be compared between modes.
#include "game.h"
#include "main.h"

static CAI_Space the_ai;
CAI_Space& ai() { return the_ai; }
extern float g_ai_cover_search_near_radius, g_ai_cover_search_far_radius, g_ai_cover_pistol_max_dist, g_ai_cover_shotgun_max_dist,
	g_ai_cover_sniper_min_dist, g_ai_cover_default_max_dist;
#ifdef XR_USE_RUST
float g_smart_cover_factor = 1.f;
#else
extern float g_smart_cover_factor;
#endif

#include "_settings.h"

static std::vector<CCoverPoint*> covers;
static std::vector<CAI_Stalker*> stalkers;
static std::set<std::string> scripts;
static CAI_Stalker* asking;
static bool scripts_fail;

static Fvector somewhere(float size) { return Fvector().set(float(int(real(-size, size))), 0, float(int(real(-size, size)))); }

// ---- scripts ----
bool script_is_there(LPCSTR name) { note("  is there a %s?", name); return scripts.count(name); }
float script_says(LPCSTR name, float value)
{
	note("  %s(%.9g)", name, value);
	if (scripts_fail && chance(20))
		throw RigScriptError();
	if (strstr(name, "Repick"))
		return float(chance(60));
	switch (pick(8))
	{
	case 0: return -1.f;
	case 1: return std::numeric_limits<float>::infinity();
	case 2: return 0.f;
	case 3: return -0.f;
	case 4: return std::numeric_limits<float>::quiet_NaN();
	case 5: return value;
	}
	return real(0, 60);
}

// ---- covers ----
smart_cover::loophole* smart_cover::cover::best_loophole(Fvector const& position, float& value, bool const&, bool is_entered) const
{
	loophole* best = nullptr;
	value = flt_max;
	const float distance = at.distance_to(position);
	for (loophole& l : loopholes)
		if (distance < l.sees && l.rating < value && distance > (is_entered ? 2.f : 5.f))
		{
			best = &l;
			value = l.rating;
		}
	note("  best loophole of %u: %d", id, best ? int(best->id) : -1);
	return best;
}
bool smart_cover::cover::is_position_in_danger_fov(loophole const& l, Fvector const& position) const
{
	note("  is the enemy in view of %u?", l.id);
	return at.distance_to(position) < l.sees;
}
#ifdef XR_USE_RUST // where the search itself is all in Rust, with a rig of its own in ../navigation
bool CCoverEvaluatorBase::inertia(Fvector const& position, float radius)
{
	const bool is_wide_enough = m_last_radius + EPS_L >= radius;
	m_last_radius = radius;
	if (Device.dwTimeGlobal < m_last_update + m_inertia_time && is_wide_enough)
		return true;
	return m_stalker && m_stalker->get_current_smart_cover() && m_stalker->get_current_loophole() &&
		m_stalker->get_current_smart_cover()->is_position_in_danger_fov(*m_stalker->get_current_loophole(), position) &&
		m_stalker->can_fire_right_now();
}
void CCoverEvaluatorBest::evaluate_smart_cover(smart_cover::cover const* cover, float const& weight)
{
	float value;
	if (!m_can_use_smart_covers)
		return;
	const auto best = cover->best_loophole(m_enemy_position, value, false, m_stalker->movement().current_params().cover() == cover);
	if (!best || value * g_smart_cover_factor >= m_best_value)
		return;
	m_best_value = value * g_smart_cover_factor / weight;
	m_selected = cover;
	m_loophole = best;
}
#endif
void CCoverEvaluatorBest::setup(const Fvector& enemy, float least, float most, float deviation)
{
	note("  search from %g %g, %.9g to %.9g, %.9g", enemy.x, enemy.z, least, most, deviation);
	m_enemy_position = enemy;
	m_min_distance = least;
	m_max_distance = most;
	m_deviation = deviation;
}
void CCoverEvaluatorBest::initialize(const Fvector& from, bool fake_call)
{
	m_start_position = from;
	m_best_value = flt_max;
	if (fake_call)
		return;
	m_selected = nullptr;
	m_loophole = nullptr;
	m_last_update = Device.dwTimeGlobal;
	m_actuality = true;
}
void CCoverEvaluatorBest::evaluate(const CCoverPoint* cover, float weight)
{
	if (cover->m_is_smart_cover)
	{
		if (m_stalker) // monsters do not use them
			evaluate_smart_cover(static_cast<smart_cover::cover const*>(cover), weight);
		return;
	}
	const float distance = cover->at.distance_to(m_enemy_position), value = cover->rating + float(int(distance / 8.f));
	if (distance < m_min_distance || distance > m_max_distance || value >= m_best_value)
		return;
	m_best_value = value;
	m_selected = cover;
}
const CCoverPoint* CCoverManager::best_cover(const Fvector& from, float radius, CCoverEvaluatorBest& e, const CStalkerMovementRestrictor& r)
{
	note("  covers around %g %g, %.9g", from.x, from.z, radius);
	if (e.inertia(e.m_enemy_position, radius) && e.m_actuality)
		return e.m_selected;
	e.initialize(from);
	for (const CCoverPoint* c : covers)
		if (c->at.distance_to(from) < radius)
			e.evaluate(c, r.weight(c));
	return e.m_selected;
}
void CAI_Stalker::on_best_cover_changed(const CCoverPoint* now, const CCoverPoint* before)
{
	note("  from cover %d to %d", before ? int(before->id) : -1, now ? int(now->id) : -1);
	if (chance(10)) // as a script can
		doubt();
}

static void show(const CAI_Stalker& s)
{
	const CCoverEvaluatorBest& e = *s.m_ce_best;
	note("holds %d; found %d, %.9g, loophole %d, %.9g, %u", s.held() ? int(s.held()->id) : -1,
		e.m_selected ? int(e.m_selected->id) : -1, e.m_best_value, e.m_loophole ? int(e.m_loophole->id) : -1, e.m_last_radius, e.m_last_update);
}

void set_up()
{
	static LPCSTR const names[] = {"_G.CAI_Stalker__GetMinCombatDist", "_G.CAI_Stalker__GetMaxCombatDist", "_G.CAI_Stalker__AllowCoverRepick"};
	for (LPCSTR name : names)
		if (chance(50))
			scripts.insert(name);
	scripts_fail = chance(20);
	if (chance(50)) SET(g_ai_cover_sniper_min_dist, chance(50) ? 0.f : -1.f);
	if (chance(50)) SET(g_ai_cover_pistol_max_dist, real(1, 30));
	if (chance(50)) SET(g_ai_cover_shotgun_max_dist, real(1, 30));
	if (chance(50)) SET(g_ai_cover_default_max_dist, real(1, 60));
	if (chance(50)) g_smart_cover_factor = real(.3f, 2);
	for (u32 i = 0, n = 5 + pick(40); i < n; ++i)
	{
		CCoverPoint* c;
		if (chance(30))
		{
			auto smart = new smart_cover::cover;
			smart->m_is_smart_cover = true;
			for (u32 l = 0, count = pick(4); l < count; ++l)
				smart->loopholes.push_back({l, real(5, 40), float(pick(5)) * .5f});
			c = smart;
		}
		else
			c = new CCoverPoint;
		c->id = i;
		c->at = somewhere(30);
		c->rating = float(pick(6)) * .5f;
		covers.push_back(c);
	}
	for (u32 i = 0; i < 3; ++i)
	{
		auto s = new CAI_Stalker;
		s->lua.id = i;
		s->place = somewhere(20);
		s->m_ce_best = new CCoverEvaluatorBest;
		s->m_ce_best->m_stalker = i == 2 ? nullptr : s; // it can belong to a monster too
		s->m_ce_best->m_inertia_time = pick(3) * 1000;
		stalkers.push_back(s);
	}
}

void step()
{
	Device.dwTimeGlobal += pick(400);
	static Fvector enemy = somewhere(30);
	if (chance(15))
		enemy = somewhere(30);
	else if (chance(10))
		enemy = Fvector(covers[pick(covers.size())]->at).add(Fvector().set(float(pick(5)), 0, 0)); // 3 m are just enough
	for (CAI_Stalker* s : stalkers)
	{
		if (chance(20)) s->place = somewhere(20);
		if (chance(20))
		{
			static const u32 kinds[] = {5, 6, 9, 10, 11, 12, 13};
			s->item.kind = kinds[pick(7)];
			s->item.is_weapon = chance(90);
			s->item.slot = 2 + pick(2);
			s->weapon = chance(85) ? &s->item : nullptr;
		}
		if (chance(20))
		{
			const CCoverPoint* c = chance(50) && s->held() ? s->held() : covers[pick(covers.size())];
			s->move.now.in = c->m_is_smart_cover && chance(80) ? c : nullptr;
			const auto smart = static_cast<const smart_cover::cover*>(s->move.now.in);
			s->at = smart && !smart->loopholes.empty() && chance(80) ? &smart->loopholes[pick(smart->loopholes.size())] : nullptr;
		}
		if (chance(20)) s->can_fire = chance(60);
		if (chance(5)) s->doubt();
		if (chance(3)) covers[pick(covers.size())]->rating = float(pick(8)) * .5f;
		if (chance(60))
		{
			try { const CCoverPoint* c = s->best_cover(enemy); note("cover %d", c ? int(c->id) : -1); }
			catch (const RigScriptError&) { note("a script failed"); }
			show(*s);
		}
	}
}
