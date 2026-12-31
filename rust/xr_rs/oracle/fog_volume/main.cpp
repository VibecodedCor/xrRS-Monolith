// Random levels with volumes of fog, and things, people and lamps in them, once with the C++ from before and once with
// the engine's C++ and Rust. All that Direct3D and the shaders get must be the same.
//
//     ./fog_volume_rig [levels] [first seed]
#include "../common/config_engine.h"
#include "scene.h"
SideState* g_side;
Backend RCache;
const D3DVERTEXELEMENT9 Backend::position[2] = {{0, 0, 2, 0, 0, 0}, D3DDECL_END()};
const D3DVERTEXELEMENT9 Backend::position_and_cell[3] = {{0, 0, 2, 0, 0, 0}, {0, 12, 2, 0, 5, 0}, D3DDECL_END()};
HWStub HW;
Implementation RImplementation;
Space* g_SpatialSpace = new Space;
static CEnvDescriptor g_env;
static PersistentStub g_persistent = {{&g_env}};
static const bool persistent_is_known = (g_pGamePersistent = &g_persistent, true); // Rust has the variable
TheDevice g_device;
std::vector<Settings> g_profiles;
FilesStub FS;
int g_makes_until_full = -1;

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
static float real(float a, float b) { return below(20) ? a + (b - a) * (rnd() / 4294967296.f) : below(3) ? 0.f : below(2) ? a : b; }
static Fvector vec(float r) { Fvector v; v.x = real(-r, r), v.y = real(-r, r), v.z = real(-r, r); return v; }
static Fmatrix place(const Fvector& near, float spread, float size)
{
	Fmatrix m, s;
	const Fvector a = vec(3.2f);
	m.setHPB(a.x, a.y, a.z);
	s.scale(size * (0.2f + real(0.f, 0.8f)), size * (0.2f + real(0.f, 0.8f)), size * (0.2f + real(0.f, 0.8f)));
	m.mulB_43(s);
	const Fvector o = vec(spread);
	m.c.set(near.x + o.x, near.y + o.y, near.z + o.z);
	return m;
}
static IPhysicsElement element(const Fvector& at)
{
	IPhysicsElement e;
	e.center = vec(5.f), e.center.add(at);
	e.turn = vec(20.f), e.move = vec(30.f);
	for (u32 i = below(4); i; --i) e.shapes.push_back({below(4) != 0, place(at, 5.f, 1.f), Fvector().set(real(0, 2), real(0, 2), real(0, 2))});
	return e;
}
static std::string text(float v) { char s[64]; sprintf(s, below(2) ? "%.4f" : "%g", v); return s; }
static std::string text(const Fvector& v) { return text(v.x) + (below(2) ? ", " : ",") + text(v.y) + "," + text(v.z); }
static std::string any_case(std::string s) { if (!below(4)) for (char& c : s) c = below(2) ? toupper(c) : tolower(c); return s; }
static std::string yes(bool y) { static const char* const t[] = {"on", "yes", "true", "1", "off", "no", "false", "0"}; return t[(y ? 0 : 4) + below(4)]; }

static void profile(const Fvector& at)
{
	Settings s;
	if (below(3)) s["volume.Type"] = below(8) ? any_case(below(2) ? "Fire" : "Fog") : "Water";
	if (below(2)) s["volume.Hemi"] = text(real(0, 1));
	if (below(2)) s["volume.ConfinementScale"] = text(real(0, 0.2f));
	if (below(2)) s["volume.Decay"] = text(real(0.9f, 1.f));
	if (below(2)) s["volume.GravityBuoyancy"] = below(4) ? text(real(-0.1f, 0.1f)) : below(2) ? "0.000001" : "0.0000009";
	const u32 count = below(12) ? below(5) : 11;
	s["volume.EmittersNum"] = std::to_string(count);
	for (u32 i = 0; i < count; ++i)
	{
		char name[32];
		sprintf(name, "emitter%02d.", i);
		const std::string e = name;
		const bool draught = below(2);
		s[e + "Type"] = below(8) ? any_case(draught ? "SimpleDraught" : "SimpleGaussian") : draught ? "SimpleDraught" : "Other";
		if (below(2)) s[e + "Position"] = text(vec(60.f));
		else { Fvector p = vec(20.f); p.add(at); s[e + "WorldPosition"] = text(p); }
		s[e + "Radius"] = text(real(0, 10)), s[e + "Sigma"] = text(0.1f + real(0, 5));
		s[e + "FlowDirection"] = text(vec(1.f)), s[e + "FlowSpeed"] = text(real(0, 50)), s[e + "Density"] = text(real(0, 2));
		s[e + "ApplyDensity"] = yes(below(4) != 0), s[e + "ApplyImpulse"] = yes(below(4) != 0);
		if (draught) s[e + "DraughtPeriod"] = below(10) ? text(real(0, 30)) : "0.00005", s[e + "DraughtPhase"] = text(real(0, 30)), s[e + "DraughtAmp"] = text(real(0, 2));
	}
	g_profiles.push_back(s);
}

static std::vector<std::shared_ptr<void>> g_kept;
template <class T> T* keep(const T& t) { auto p = std::make_shared<T>(t); g_kept.push_back(p); return p.get(); }
static u64 g_things, g_lit;
// Something else goes on around the volumes
static void next_frame(const Fvector& at)
{
	g_kept.clear(), g_SpatialSpace->lamps.clear(), g_SpatialSpace->things.clear();
	for (u32 i = below(6); i; --i)
	{
		IObjectPhysicsCollision c;
		if (below(2))
		{
			IPhysicsShell shell; // never without a part: the C++ then set numbers for no drawing
			for (u32 k = 1 + below(5); k; --k) shell.elements.push_back(element(at));
			c.shell = keep(shell);
		}
		if (below(2)) c.element = keep(element(at));
		CObject* object = keep(CObject{below(8) ? keep(c) : nullptr});
		g_SpatialSpace->things.push_back(std::make_shared<ISpatial>(ISpatial{below(8) ? object : nullptr, nullptr}));
		++g_things;
	}
	for (u32 i = below(7); i; --i)
	{
		Fvector o = vec(60.f);
		o.add(at);
		light* l = keep(light{{!below(4)}, below(20) ? o : at, real(0, 60), {real(0, 2), real(0, 2), real(0, 2)}});
		l->own = keep(XrRsLamp{l->position, l->range, l->color, l->flags.bStatic});
		g_lit += !l->flags.bStatic;
		g_SpatialSpace->lamps.push_back(std::make_shared<ISpatial>(ISpatial{nullptr, l}));
	}
	g_env.hemi_color.set(real(0, 1), real(0, 1), real(0, 1), real(0, 1));
	g_env.ambient = vec(0.3f);
	g_env.far_plane = 100.f + real(0, 900);
	g_device.fTimeGlobal = real(0, 1) * (below(4) ? 1000.f : 200000.f);
	g_device.ViewportNear = below(2) ? 0.2f : real(0.01f, 0.3f);
	RCache.xforms.m_v.invert(place(at, 40.f, 1.f));
	RCache.xforms.m_p.build_projection(0.5f + real(0, 1), 0.4f + real(0, 0.6f), 0.2f, g_env.far_plane);
}
static void new_screen()
{
	g_device.dwWidth = below(2) ? 1920 : 1 + below(4000), g_device.dwHeight = below(2) ? 1080 : 1 + below(4000);
	if (!below(8)) g_device.dwWidth = 1 + below(300), g_device.dwHeight = 1 + below(300);
}

struct Player
{
	std::unique_ptr<Side> side;
	CRenderTarget target;
	ID3D11DepthStencilView *base, *msaa;
	ID3D11Device* device;
	ID3D11DeviceContext* context;
	u64 ticks = 0;
	int own;
	explicit Player(Side* s) : side(s)
	{
		g_side = &side->state;
		g_side->names.clear();
		target.rt_Generic_0.create("scene"), target.rt_Generic_0_r.create("scene with msaa");
		device = new ID3D11Device, context = new ID3D11DeviceContext;
		base = new ID3D11DepthStencilView, base->name = "depth", msaa = new ID3D11DepthStencilView, msaa->name = "depth with msaa";
		target.depth.pZRT = msaa;
		g_side->made.clear(), g_side->log.clear();
		own = g_side->alive;
	}
	~Player() { g_side = &side->state; }
	template <class F> void turn(bool making, const F& f)
	{
		g_side = &side->state;
		g_side->making = making;
		HW.pDevice = device, HW.pContext = context, HW.pBaseZB = base;
		RImplementation.Target = &target;
		for (u32 i = 0; i < 2; ++i) (i ? target.rt_Generic_0 : target.rt_Generic_0_r)->dwWidth = g_device.dwWidth, (i ? target.rt_Generic_0 : target.rt_Generic_0_r)->dwHeight = g_device.dwHeight;
		if (!making) // as the frame left it
		{
			for (auto& t : g_side->target) t = "something";
			g_side->depth = "some depth", g_side->bound.clear(), g_side->world.identity();
		}
		const u64 t = __rdtsc();
		f(*side);
		ticks += making ? 0 : __rdtsc() - t;
		g_side->settle();
		// What the rest of the frame finds
		for (auto& t : g_side->target) g_side->text(t);
		g_side->text(g_side->depth), g_side->words(g_side->viewport, sizeof g_side->viewport);
		for (auto& t : g_side->shown) g_side->text(t.first), g_side->text(t.second);
	}
};

int main(int argc, char** argv)
{
	give_rust_configs();
	const u32 levels = argc > 1 ? atoi(argv[1]) : 100, seed = argc > 2 ? atoi(argv[2]) : 1;
	u64 compared = 0, differ = 0, ticks[2] = {}, frames = 0, volumes = 0, without = 0;
	for (u32 n = 0; n < levels; ++n)
	{
		g_state = u64(seed) << 32 | n;
		RImplementation.o.volumetricfog = true, RImplementation.o.dx10_msaa = below(2);
		Player both[] = {Player(new_side_plain()), Player(new_side_engine())};
		bool same = true;
		const auto turn = [&](bool making, const char* what, u32 number, auto f)
		{
			for (Player& p : both) p.turn(making, f);
			auto &a = both[0].side->state.log, &b = both[1].side->state.log;
			for (u32 i = 0; i < _max(a.size(), b.size()) && same; ++i)
			{
				const auto at = [&](const std::vector<u32>& v, u32 i) { return i < v.size() ? v[i] : 0xBADBADu; };
				const u32 x = at(a, i), y = at(b, i);
				const bool nan = (x & 0x7FFFFFFF) > 0x7F800000 && (y & 0x7FFFFFFF) > 0x7F800000 && i < a.size() && i < b.size();
				if ((x == y && i < a.size() && i < b.size()) || nan) continue;
				same = false;
				if (differ++ < 3)
				{
					printf("seed %u, level %u, %s %u: number %u DIFFERS, %u and %u numbers\n", seed, n, what, number, i, u32(a.size()), u32(b.size()));
					for (auto* v : {&a, &b}) { for (u32 k = i > 12 ? i - 12 : 0; k < i + 8; ++k) printf(k == i ? " >%x" : " %x", at(*v, k)); puts(""); }
				}
			}
			compared += a.size();
			a.clear(), b.clear();
		};

		new_screen();
		turn(true, "start", 0, [](Side& s) { s.create(); });
		const Fvector at = vec(800.f);
		std::vector<u8> file;
		const u32 count = 1 + below(3);
		g_profiles.clear();
		for (u32 i = 0; i < count; ++i)
		{
			const std::string name = std::to_string(i);
			const auto put = [&](const void* p, size_t bytes) { file.insert(file.end(), (const u8*)p, (const u8*)p + bytes); };
			put(name.c_str(), name.size() + 1);
			const Fmatrix m = place(at, 5.f, 60.f);
			put(&m, sizeof m);
			const u32 obstacles = below(5);
			put(&obstacles, 4);
			for (u32 k = 0; k < obstacles; ++k) { const Fmatrix o = place(at, 30.f, 10.f); put(&o, sizeof o); }
			profile(at);
		}
		xr_rs_configs_forget(nullptr);
		for (u32 i = 0; i < count; ++i) // the same for Rust, which reads the file
		{
			std::string text, section;
			for (const auto& [line, value] : g_profiles[i])
			{
				const size_t dot = line.find('.');
				if (line.substr(0, dot) != section) section = line.substr(0, dot), text += "[" + section + "]\n";
				text += line.substr(dot + 1) + " = " + value + "\n";
			}
			rust_files()["$game_config$" + std::to_string(i)] = text;
		}
		volumes += count;
		turn(true, "load", 0, [&](Side& s)
		{
			IReader r{file};
			for (u32 i = 0; i < count; ++i) if (!s.load(r)) abort();
			if (r.at != file.size()) abort();
		});
		for (u32 f = 0, all = 1 + below(5); f < all && same; ++f, ++frames)
		{
			if (!below(6)) new_screen(), turn(true, "screen", f, [](Side& s) { s.screen(); });
			next_frame(at);
			for (u32 v = 0; v < count; ++v) turn(false, "frame", f, [&](Side& s) { s.draw(v); });
		}
		const bool clear_first = below(2);
		turn(true, "end", 0, [&](Side& s) { if (clear_first) s.clear(); s.destroy(); if (!clear_first) s.clear(); });
		for (u32 i = 0; i < 2; ++i) ticks[i] += both[i].ticks;
		if (both[1].side->state.alive != both[1].own && differ++ < 5) printf("level %u: DIFFERS, %d things are left, %d with C++\n", n, both[1].side->state.alive - both[1].own, both[0].side->state.alive - both[0].own);

		// The card is full, or the option is off. The C++ from before stopped the game.
		{
			Player p(new_side_engine());
			bool ok = true;
			const auto run = [&](Side& s)
			{
				IReader r{file};
				for (u32 i = 0; i < count; ++i) ok &= !s.load(r);
				ok &= r.at == file.size();
			};
			if (!below(4))
			{
				RImplementation.o.volumetricfog = false;
				p.turn(true, [&](Side& s) { s.create(), s.screen(), run(s), s.destroy(); });
				ok &= p.side->state.alive == p.own && p.side->state.cells == 0;
			}
			else
			{
				g_makes_until_full = below(22); // for all volumes there are 6 times 3 and 4
				p.turn(true, [&](Side& s) { s.create(), s.screen(); if (g_makes_until_full < 0) run(s); else ok = false; s.destroy(); });
				ok &= p.side->state.alive == p.own;
				g_makes_until_full = -1;
				p.turn(true, [&](Side& s) { s.create(); });
				g_makes_until_full = below(9);
				p.turn(true, [&](Side& s) { IReader r{file}; ok &= !s.load(r); });
				g_makes_until_full = -1;
				p.turn(true, [&](Side& s) { s.clear(), s.destroy(); });
				ok &= p.side->state.alive == p.own;
			}
			++without;
			if (!ok && differ++ < 5) printf("level %u: DIFFERS, not right without memory or the option\n", n);
		}
	}
	printf("seed %u: %u levels, %llu volumes, %llu frames, %llu things, %llu lamps, %llu without memory or the option, %llu comparisons of numbers, %llu levels differ. Ticks per frame: C++ %llu, engine %llu\n", seed, levels,
		(unsigned long long)volumes, (unsigned long long)frames, (unsigned long long)g_things, (unsigned long long)g_lit, (unsigned long long)without, (unsigned long long)compared, (unsigned long long)differ,
		(unsigned long long)(ticks[0] / _max(frames, u64(1))), (unsigned long long)(ticks[1] / _max(frames, u64(1))));
	return differ != 0;
}
