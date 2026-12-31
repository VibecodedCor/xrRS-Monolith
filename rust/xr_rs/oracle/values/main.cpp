// Random shaders, settings, weather and lanes of the shader bus, for the C++ and for the engine's build with Rust in it.
// Both must give each constant to the same giver, ask the shader bus the same, and write the same into the buffers.
//
//     ./values_rig [rounds] [first seed] [seeds]
//     ./values_rig speed
#include "scene.h"
#include <cstdarg>
#include <cstring>

#define SETTING(type, name) type name;
#include "settings.h"
#undef SETTING
DeviceNumbers Device;
Renderer RImplementation;
Fluid FluidManager;
Log* g_log;

std::string text(const char* format, ...)
{
	char to[1024];
	va_list args;
	va_start(args, format);
	vsnprintf(to, sizeof(to), format, args);
	va_end(args);
	return to;
}
shared_str::shared_str(const char* t)
{
	static std::map<std::string, str_value*> all;
	str_value*& v = all[t];
	if (!v) v = new str_value{0, strdup(t)};
	p = v;
}

static u64 g_state;
static u32 rnd()
{
	g_state += 0x9E3779B97F4A7C15ull;
	u64 z = g_state;
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return u32((z ^ (z >> 31)) >> 32);
}
static u32 below(u32 n) { return rnd() % n; }
static float unit() { return float(rnd() >> 8) / 16777216.f; }
static float span(float a) { return (unit() * 2 - 1) * a; }
static float number()
{
	switch (below(12))
	{
	case 0: return 0;
	case 1: return 1;
	case 2: return -0.f;
	case 3: return span(1e30f);
	case 4: return span(1e-39f);
	default: return span(100);
	}
}
template <class T> static void numbers(T& to) { for (u32 i = 0; i < sizeof(T) / 4; ++i) ((float*)&to)[i] = number(); }
static void any(float& v) { v = number(); }
static void any(int& v) { v = below(3) ? int(below(5)) : int(rnd()); }
template <class T> static void any(T& v) { numbers(v); }

// ---- The shader bus -------------------------------------------------------------------------------------
static std::map<std::string, std::unique_ptr<ShaderBus::lane>> g_lanes;
static bool g_no_lanes;
namespace ShaderBus
{
	lane* declare(LPCSTR name, u32 rows, u8 kind)
	{
		g_log->push_back(text("declare: %s %u %u", name, rows, kind));
		if (g_no_lanes && name[strlen(name) - 1] == '3') return nullptr;
		auto& l = g_lanes[name];
		if (!l)
		{
			l.reset(new lane);
			l->id = shared_str(name);
			l->index = u16(g_lanes.size());
		}
		return l.get();
	}
	void refuse(LPCSTR name, LPCSTR why) { g_log->push_back(text("refuse: %s %s", name, why)); }
}

static Fmatrix matrix()
{
	Fmatrix m;
	m.setHPB(span(3), span(3), span(3));
	m.c.set(span(500), span(500), span(500));
	switch (below(8))
	{
	case 0: m.build_projection(0.5f + unit(), 0.5f + unit(), 0.2f, 100 + unit() * 1000); break;
	case 1: numbers(m); break;
	case 2: m.i.mul(0.f); break; // no inverse
	}
	return m;
}
static Fvector direction() { Fvector v; v.set(span(1), span(1), span(1)); if (below(8)) v.normalize_safe(); return v; }

static void new_lanes(bool few);
// Everything that shaders can be told
static void new_world()
{
#define SETTING(type, name) any(name);
#include "settings.h"
#undef SETTING
	if (below(2)) ps_ssfx_upscaler = 0;
	Device.dwFrame = 1 + (below(4) ? rnd() >> 1 : below(3)); // the C++ left some values at 0 in frame 0, before anything is drawn
	for (u32* v : {&Device.dwWidth, &Device.dwHeight, &Device.Real_Width, &Device.Real_Height}) *v = 1 + below(4000);
	for (float* v : {&Device.fTimeGlobal, &Device.fTimeDelta, &Device.fFOV, &Device.fASPECT, &Device.ViewportNear, &Device.Current_RenderScale}) *v = below(4) ? unit() * 100 : number();
	Device.vCameraPosition.set(span(500), span(500), span(500));
	Device.vCameraDirection = direction(), Device.vCameraTop = direction();
	Device.mFullTransform = matrix(), Device.mView = matrix(), Device.mInvView = matrix();
	numbers(Device.HaltonJittering), numbers(Device.wind_anim_prev);
	Device.m_SecondViewport.now = below(2);
	RImplementation.o = {below(2), below(65536), below(2), 1}; // the C++ was for Screen Space Shaders 24
	FluidManager = {70, 70, 70}; // a fixed size since the volumes of fog are Rust
	// The game can be another one.
	static IGame_Persistent games[2];
	static CEnvDescriptorMixer weathers[3];
	static ShadersExternalData scripts[2];
	for (auto& g : games)
	{
		g.environment.CurrentEnv = &weathers[below(3)];
		g.m_pGShaderConstants = &scripts[below(2)];
		any(g.environment.wetness_factor), any(g.environment.wind_anim);
		g.environment.time = unit() * 86400;
		numbers(g.actor_data), numbers(g.pda_shader_data);
		g.actor_data.helmet = below(3);
	}
	for (auto& w : weathers)
	{
		numbers(w);
		if (below(2)) w.sun_dir = direction(), w.fog_near = unit() * 100, w.fog_far = w.fog_near + unit() * 100;
	}
	for (auto& s : scripts) numbers(s);
	g_pGamePersistent = &games[below(2)];
	new_lanes(false);
}
// few: only one of them has other numbers, so that nothing else changes its buffer
static void new_lanes(bool few)
{
	const u32 one = few ? below(u32(g_lanes.size()) + 1) : 0, mask = few || below(2) ? 0xBFFFFFFF : ~0u; // also what is not a number
	u32 n = 0;
	for (auto& l : g_lanes)
	{
		if (few && n++ != one) continue;
		for (u32 i = 0; i < 4; ++i) ((u32*)&l.second->bound)[i] = rnd() & mask;
		if (below(2)) l.second->rows_bound.clear();
		else
		{
			l.second->rows_bound.resize(1 + below(6));
			for (auto& r : l.second->rows_bound) for (u32 i = 0; i < 4; ++i) ((u32*)&r)[i] = below(3) ? rnd() & mask : 0;
		}
	}
}

static const char* const names[] = {
#include "names.h"
};
static const char* const fog_names[] = {
#include "fog_names.h"
};

static std::vector<ConstantSpec> shader()
{
	static const std::set<std::string> matrices = {"m_W", "m_invW", "m_V", "m_P", "m_WV", "m_VP", "m_WVP", "m_v_prev", "m_p_prev", "m_wv_prev", "m_vp_prev", "m_wvp_prev", "m_inv_V", "m_texgen", "mVPTexgen", "m_script_params"};
	std::map<std::string, ConstantSpec> all;
	const u32 bits[] = {0, 1, 3, 4, 5, 6}, shifts[] = {16, 12, 8, 20, 24, 28};
	u32 place = 0;
	const u32 much = below(3), objects = below(8) ? 2 : 30;
	const auto add = [&](const std::string& name)
	{
		ConstantSpec s = {};
		s.name = name;
		const bool bus = !name.compare(0, 4, "bus_");
		s.cls = matrices.count(name) ? 4 + below(3) : below(10) ? below(4) : below(8);
		s.size = 16;
		s.used = below(8), s.dimension = below(3) ? 1 : below(6), s.return_type = 2 + below(5), s.components = below(5);
		s.type = below(30) ? 0 : 1 + below(3);
		if (bus)
		{
			if (below(3)) s.cls = below(8);
			s.size = below(3) ? 4 * (1 + below(4)) : below(20) ? 16 * below(7) + 4 * below(4) : 65520 + 4 * below(8);
			s.type = std::vector<u16>{0, 0, 0, 0, 3, 3, 1, 2, 99, 100, 100, 100, 101}[below(13)];
			if (!below(20)) s.type = 77;
			if (name.compare(0, 8, "bus_obj_") == 0 && below(4)) s.type = 0, s.cls = below(4), s.size = 16, s.used = true;
		}
		s.place = std::vector<u32>{below(20), 120 + below(20), 250 + below(30), 505 + below(30), 760 + below(30), 1020 + below(30), 1275 + below(30), 1400 + below(20), 0xFFFF}[below(9)];
		for (u32 k = 0; k < 6; ++k)
		{
			if (!below(3)) s.destination |= 1u << bits[k];
			s.destination |= below(14) << shifts[k];
			s.index[k] = u16(place);
		}
		if (!below(9)) s.destination |= 4;
		place += s.size > 1000 ? 0 : 16 * 12;
		all.emplace(name, s);
	};
	for (const char* n : names) if (much == 2 || below(much ? 3 : 20) == 0) add(n);
	for (const char* n : fog_names) if (below(2)) add(n);
	if (below(2)) add("dt_params");
	for (const char* n : {"m_W2", "M_w", "eye", "bus", "bu_x", "s_base", "L_sun_color ", "fog_plane_"}) if (!below(6)) add(n);
	for (u32 i = 0; i < 8; ++i) if (!below(3)) add(text("bus_%u", i));
	for (u32 i = 0; i < objects; ++i) if (below(6)) add(text("bus_obj_%u", i));
	std::vector<ConstantSpec> list;
	for (auto& c : all) if (place < 60000) list.push_back(c.second);
	for (u32 i = u32(list.size()); i-- > 1;) std::swap(list[i], list[below(i + 1)]);
	if (!below(10)) list.push_back(ConstantSpec{"", 1}); // without a name
	return list;
}

// Shaders of a usual size coming into use
static int speed()
{
	std::unique_ptr<Side> sides[2] = {std::unique_ptr<Side>(new_side_plain()), std::unique_ptr<Side>(new_side_engine())};
	Log log;
	g_log = &log;
	g_state = 7;
	new_world();
	std::vector<std::vector<ConstantSpec>> shaders;
	for (const auto& of : std::vector<std::vector<const char*>>{{"m_W", "m_V", "m_P", "m_WV", "m_WVP", "eye_position", "fog_params", "screen_res", "timers", "L_material", "L_hemi_color", "ssfx_wsetup_trees"},
	                                                            {"m_WVP"}, {"L_sun_dir_e", "fog_plane", "ogse_c_screen", "ssfx_jitter", "m_texgen", "shader_param_1", "shader_param_2", "shader_param_3"}})
	{
		shaders.emplace_back();
		for (const char* n : of)
			shaders.back().push_back({n, 2, {}, u16(n[0] == 'm' ? 6 : 1), 0, 64, 0, 0, 0, 0, true}), shaders.back().back().index[1] = u16(shaders.back().size() * 64);
	}
	for (auto& of : shaders)
	{
		std::vector<u64> times[2];
		for (auto& s : sides) s->table(of, {}), s->map(-1);
		for (u32 round = 0; round < 4000; ++round)
			for (u32 s : {round & 1, ~round & 1})
			{
				const u64 a = __rdtsc();
				for (u32 i = 0; i < 20; ++i) sides[s]->tell();
				times[s].push_back(__rdtsc() - a);
			}
		for (auto& t : times) std::sort(t.begin(), t.end());
		printf("%u constants: %.0f ticks in C++, %.0f in Rust\n", u32(of.size()), times[0][1000] / 20., times[1][1000] / 20.);
	}
	return 0;
}

int main(int argc, char** argv)
{
	if (argc > 1 && !strcmp(argv[1], "speed")) return speed();
	if (argc > 1 && !strcmp(argv[1], "rust")) --argc, ++argv; // as mistakes.sh calls it
	const u32 rounds = argc > 1 ? atoi(argv[1]) : 1000, seed = argc > 2 ? atoi(argv[2]) : 1, seeds = argc > 3 ? atoi(argv[3]) : 1;
	std::unique_ptr<Side> sides[2] = {std::unique_ptr<Side>(new_side_plain()), std::unique_ptr<Side>(new_side_engine())};
	u64 checks = 0, differ = 0, told = 0, refused = 0;
	std::map<const void*, const void*> givers[2]; // of each side, the other's
	std::map<std::string, u64> seen;
	for (u32 n = 0; n < rounds * seeds && differ < 20; ++n)
	{
		g_state = (u64(seed) << 32) + n;
		_mm_setcsr(n & 1 ? 0x9fc0 : 0x1f80);
		const auto both = [&](const char* what, auto work)
		{
			Log logs[2];
			std::vector<u32> frames[2];
			for (u32 s = 0; s < 2; ++s)
			{
				for (auto& l : g_lanes) l.second->bound_frame = 12345;
				g_log = &logs[s];
				work(*sides[s]);
				for (auto& l : g_lanes) frames[s].push_back(l.second->bound_frame);
			}
			// The first can make new lanes.
			frames[0].resize(frames[1].size());
			checks += logs[0].size() + frames[0].size();
			for (auto& l : logs[0]) refused += l[0] == 'r';
			if (logs[0] != logs[1] || (strcmp(what, "map") && frames[0] != frames[1]))
			{
				if (differ++ < 5)
				{
					printf("%s DIFFERS, round %u\n", what, n);
					for (u32 i = 0; i < std::max(logs[0].size(), logs[1].size()); ++i)
					{
						const std::string a = i < logs[0].size() ? logs[0][i] : "", b = i < logs[1].size() ? logs[1][i] : "";
						if (a != b) { printf("  C++  %s\n  Rust %s\n", a.c_str(), b.c_str()); break; }
					}
				}
			}
		};
		g_no_lanes = below(2);
		std::vector<Fmatrix> six;
		for (u32 i = 0; i < 6; ++i) six.push_back(matrix());
		for (auto& s : sides) s->matrices(six);
		if (n < 4 || !below(4)) { const u32 which = n < 4 ? n : below(4); const float by = number(); for (auto& s : sides) s->scale(which, by); }
		const auto specs = shader();
		std::vector<u32> pictures;
		for (auto& c : specs) if (!below(4)) pictures.push_back(c.place);
		for (auto& s : sides) s->table(specs, pictures);
		if (below(2)) both("fog", [](Side& s) { s.fog(); });
		const int detail = int(below(5)) - 1;
		both("map", [&](Side& s) { s.map(detail); s.pictures(*g_log); });
		// The same givers: which one it is can differ, but it must be the same one in the same cases
		for (u32 i = 0; i < specs.size(); ++i)
		{
			const void* g[2] = {sides[0]->giver(i), sides[1]->giver(i)};
			++checks;
			bool same = !g[0] == !g[1];
			if (g[0] && g[1])
			{
				++seen[specs[i].name];
				for (u32 s = 0; s < 2; ++s) same &= givers[s].emplace(g[s], g[1 - s]).first->second == g[1 - s];
			}
			if (!same && differ++ < 5) printf("giver DIFFERS, round %u: %s\n", n, specs[i].name.c_str());
		}
		for (u32 step = 0; step < 5; ++step)
		{
			if (step < 2) new_world();
			else if (step > 2) new_lanes(true); // else the same again
			both("tell", [](Side& s) { s.tell(); });
			told += specs.size();
			std::vector<u32> state[2];
			for (u32 s = 0; s < 2; ++s) sides[s]->state(state[s]);
			checks += state[0].size();
			if (state[0] != state[1])
			{
				if (differ++ < 5)
				{
					const u32 i = u32(std::mismatch(state[0].begin(), state[0].end(), state[1].begin()).first - state[0].begin());
					printf("state DIFFERS, round %u step %u: at %u %08x %08x", n, step, i, state[0][i], state[1][i]);
					const u32 head = 13 + 8 + 5 + 1 + 13 * 16;
					if (i >= head)
					{
						const u32 at = (i - head) % (BufferSize / 4 + 1) * 4;
						for (auto& c : specs) if (c.index[0] <= at && at < c.index[0] + std::max(c.size, 64u)) printf(" %s (class %u, at %u)", c.name.c_str(), c.cls, at - c.index[0]);
					}
					puts("");
				}
				break;
			}
		}
	}
	for (u32 place = 0; place < 2000; ++place) if (++checks, sides[0]->fits(place) != sides[1]->fits(place)) ++differ, printf("place %u DIFFERS\n", place);
	for (const char* n : names) if (rounds >= 200 && !seen[n]) ++differ, printf("%s was never told\n", n);
	printf("seed %u: %u rounds, %llu values told, %llu refused, %llu comparisons, %llu DIFFERENT\n", seed, rounds * seeds, (unsigned long long)told, (unsigned long long)refused,
	       (unsigned long long)checks, (unsigned long long)differ);
	return differ != 0;
}
