// Plays people and monsters: `rig <seed> <steps>`. Everything that they do goes to stdout, to be
// compared with that of the old C++.
#include "game.h"
#include "main.h"

RigBigDevice big_device;
RigSwitches g_mt_config;
static CLevel level;
CLevel& Level() { return level; }
static CAI_Space space;
CAI_Space& ai() { return space; }
static RigPersistent persistent;
RigPersistent& GamePersistent() { return persistent; }
static std::vector<CCustomMonster*> all;
static RigHolder car;
static CAI_Stalker driver, walker;

void note(LPCSTR what, const Fvector& v) { note("%s %.9g %.9g %.9g", what, v.x, v.y, v.z); }
static void note(LPCSTR what, const Fmatrix& m) { for (const Fvector* v : {&m.i, &m.j, &m.k, &m.c}) note(what, *v); note("   %.9g %.9g %.9g %.9g", m._14_, m._24_, m._34_, m._44_); }
u32 any_answer(LPCSTR what, u32 n) { const u32 r = pick(n); note("  %s: %u", what, r); return r; }
static Fvector somewhere(float far) { return Fvector().set(real(-far, far), real(-far, far), real(-far, far)); }
static Fmatrix any_form(float far) { Fmatrix m; m.setHPB(real(-4, 4), real(-1.5f, 1.5f), real(-2, 2)); m.c = somewhere(far); return m; }

void set_up()
{
	config.lines["bone_head"] = "head";
	for (LPCSTR part : {"head", "torso", "legs"}) config.lines[std::string("critical_wound_bones_") + part] = std::string("mutant_") + part;
	config.lines["body_parts_section_id"] = "person_parts";
	for (LPCSTR part : {"head", "torso", "hand_left", "hand_right", "leg_left", "leg_right"}) config.lines[part] = std::string("person_") + part;
	driver.holder = &car;
	for (int i = 0; i < 4; ++i)
	{
		CCustomMonster* m = new CCustomMonster();
		m->id = u16(i);
		m->form = any_form(50);
		m->eye_matrix.identity();
		m->as_stalker = i == 0 ? nullptr : i == 1 ? &driver : &walker;
		m->is_mutant = i == 0;
		if (i != 2)
		{
			IKinematics* k = m->renderable.visual = new IKinematics();
			for (int b = 0; b < 6; ++b) k->bones.push_back({any_form(1)});
		}
		all.push_back(m);
	}
}

// Another life, with what a config may say
static void begins(CCustomMonster& m)
{
	auto maybe = [](LPCSTR line, u32 percent, float from, float to) { config.lines.erase(line); if (chance(percent)) config.set(line, real(from, to)); };
	maybe("far_plane_factor", 70, .5f, 1.5f);
	maybe("fog_density_factor", 70, 0, .3f);
	maybe("panic_threshold", 100, 0, 1);
	static LPCSTR const killers[] = {"", "Z_MINCER", "Z_MINCER,Z_CFIRE ", " AI_RAT, ,O_ACTOR", "a,", "\xe0\xe1,TOOLONGNAME"};
	config.lines["killer_clsids"] = killers[pick(6)];
	m.reload("monster");
#ifndef XR_USE_RUST
	m.m_default_panic_threshold = m.m_panic_threshold; // mutants did it themselves
#endif
	m.wound_ends();
	note(" panics %.9g", m.panic());

	config.set("critical_wound_threshold", m.id == 3 && chance(70) ? -1.f : chance(10) ? 0.f : 1.f);
	config.set("critical_wound_decrease_quant", real(0, .5f));
	for (LPCSTR part : {"head", "torso", "legs"})
	{
		const std::string line = std::string("critical_wound_anim_") + part;
		config.lines.erase(line);
		if (chance(70)) config.lines[line] = line + char('a' + pick(3));
	}
	for (auto& list : config.lists) list.second.Data.clear();
	for (LPCSTR list : {"mutant_head", "mutant_torso", "mutant_legs", "person_head", "person_torso", "person_hand_left", "person_hand_right", "person_leg_left", "person_leg_right"})
		for (LPCSTR bone : {"0", "1", "2", "3", "4", "?"})
			if (chance(25) && m.Visual()) config.r_section(list).Data.push_back({bone, ""});
	m.reinit();
#ifndef XR_USE_RUST
	for (LPCSTR* motion : {&m.m_critical_wound_anim_head, &m.m_critical_wound_anim_torso, &m.m_critical_wound_anim_legs})
		*motion = strdup(*motion); // the engine's configs stay, this one doesn't
#endif
}

static void killers(CCustomMonster& m)
{
	static LPCSTR const names[] = {"Z_MINCER", "Z_CFIRE", "AI_RAT", "O_ACTOR", "", "a", "\xe0\xe1", "TOOLONGN"};
	CObject killer;
	killer.CLS_ID = TEXT2CLSID(names[pick(8)]);
	note(" special: %d %d", m.is_special_killer(&killer), m.is_special_killer(nullptr));
	if (chance(20)) m.set_panic(real(0, 1));
	if (chance(20)) m.panics_as_usual();
	note(" panics %.9g", m.panic());
}

static void wounds(CCustomMonster& m)
{
	m.wound_ends();
	if (chance(3)) begins(m);
	killers(m);
	const u16 bone = chance(8) ? BI_NONE : u16(pick(6));
	const bool is_critical = m.update_critical_wounded(bone, chance(10) ? 1.f : real(0, .8f));
	u32 at;
	const float sum = m.critical_sum(at);
	note(" critical: %d, %u, %.9g, %u, %s", is_critical, m.critical_wound_type(), sum, at, m.motion());
}

static void moments(CCustomMonster& m)
{
	if (chance(70))
	{
		CCustomMonster::net_update n;
		n.dwTimeStamp = m.NET.empty() ? level.now : m.NET.back().dwTimeStamp + pick(3) * 40;
		n.o_model = real(0, 6.28f);
		n.o_torso.yaw = real(0, 6.28f);
		n.o_torso.pitch = real(-1, 1);
		n.o_torso.roll = 1;
		n.p_pos = somewhere(50);
		n.fHealth = real(0, 1);
		m.NET.push_back(n);
	}
	while (m.NET.size() > 6 || (chance(20) && !m.NET.empty())) m.NET.pop_front();
	m.is_local = chance(80);
	m.is_animated = chance(15);
	m.m_update_rotation_on_frame = chance(80);
	m.legs.m_body.current.yaw = real(-7, 7);
	m.legs.m_body.current.pitch = real(-1.5f, 1.5f);
	if (chance(20)) m.m_tEyeShift = somewhere(.2f), m.m_fEyeShiftYaw = real(-1, 1);
#ifdef XR_USE_RUST
	m.NET.forget(level.now - 40);
#else
	while (m.NET.size() > 2 && m.NET[1].dwTimeStamp < level.now - 40) m.NET.pop_front(); // as in shedule_Update
#endif
	note(" knows %u moments, drew %u ago, begun at stage %u", u32(m.NET.size()), m.m_client_update_delta, m.eye_pp_stage++);
	if (m.Visual())
	{
		m.UpdateCL();
		m.eye_pp_s1();
	}
	const auto& l = m.NET_Last;
	note(" then %u %.9g %.9g %.9g %.9g %.9g", l.dwTimeStamp, l.o_model, l.o_torso.yaw, l.o_torso.pitch, l.o_torso.roll, l.fHealth);
	note(" there", l.p_pos);
	note(" stands", m.form);
	note(" eyes", m.eye_matrix);
	if (chance(10))
	{
		m.destroy_anim_mov_ctrl();
		note(" faces %.9g %.9g %.9g %.9g", m.legs.m_body.current.yaw, m.legs.m_body.current.pitch, m.NET_Last.o_model, m.NET_Last.o_torso.pitch);
	}
}

// as in clsid.cpp, from before Rust had it
CLASS_ID TEXT2CLSID(LPCSTR text)
{
	char temp[9];
	for (int i = 0; i < 8; i++) temp[i] = i < int(strlen(text)) ? text[i] : ' ';
	#define PART(i, by) (CLASS_ID(temp[i]) << CLASS_ID(by))
	return PART(0, 56) | PART(1, 48) | PART(2, 40) | PART(3, 32) | PART(4, 24) | PART(5, 16) | PART(6, 8) | PART(7, 0);
}

void step()
{
	static bool are_there = false;
	if (!are_there) for (CCustomMonster* m : all) begins(*m);
	are_there = true;
	++Device.dwFrame;
	Device.dwTimeGlobal += 1 + pick(200);
	Device.fTimeGlobal = Device.dwTimeGlobal / 1000.f;
	level.now += 20 + pick(40);
	space.has_life = chance(50);
	persistent.env.now = {chance(20) ? 0 : real(0, 1.5f), real(40, 300)};
	for (CCustomMonster* m : all)
	{
		note(" %d", m->id);
		m->health = chance(80) ? 1.f : 0.f;
		m->mind.seen.state.m_max_view_distance = real(.1f, 1);
		m->eye_fov = real(40, 120);
		wounds(*m);
		moments(*m);
	}
}
