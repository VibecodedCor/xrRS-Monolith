// Makes levels, puts marks on them, lets time pass and looks at them, and compares the two sides after
// every step.
//   wallmark_rig <levels> <seed>
//   wallmark_rig speed <marks>     how long a frame takes with so many, instead of comparing
#include "side_common.h"
#include <random>
#include <chrono>
#include <algorithm>
#include <xmmintrin.h>

DeviceStub Device; // of the maths headers
CRandom Random;
Fmatrix Fidentity = Fmatrix().identity();

static std::mt19937 g_random;
static u32 below(u32 n) { return g_random() % n; }
static float unit() { return float(g_random() >> 8) / float(1 << 24); }
static float between(float a, float b) { return a + (b - a) * unit(); }

u32 hash_of(const void* p, size_t bytes, u32 seed)
{
	u32 h = seed ^ 0x811C9DC5;
	for (size_t i = 0; i < bytes; i += 4)
	{
		h = (h ^ ((const u32*)p)[i / 4]) * 0x01000193;
		h ^= h >> 15;
	}
	h *= 0x2C1B3C6D;
	return h ^ h >> 13;
}
void Answer::add(const float* f, size_t count)
{
	for (size_t i = 0; i < count; ++i)
	{
		u32 x = ((const u32*)f)[i];
		if ((x & 0x7FFFFFFF) > 0x7F800000) x = 0x7FC00000;
		if (!(x & 0x7F800000)) x &= 0x80000000;
		n.push_back(x);
	}
}

#include "collision.inc"
#include "collector.inc"

// ---- levels ----
struct Builder
{
	LevelData& l;
	void tri(u32 a, u32 b, u32 c)
	{
		for (u32 n : {a, b, c, below(4)}) l.tris.push_back(n);
	}
	u32 vert(const Fvector& v)
	{
		l.verts.push_back(v);
		return u32(l.verts.size() - 1);
	}
	// A square piece with n * n fields. Some corners are there twice, exactly or nearly at the same place.
	void sheet(const Fvector& from, const Fvector& x, const Fvector& y, int n, float bumps)
	{
		const u32 first = u32(l.verts.size());
		Fvector up;
		up.crossproduct(y, x).normalize();
		for (int j = 0; j <= n; ++j)
			for (int i = 0; i <= n; ++i)
			{
				Fvector v = from;
				v.mad(x, float(i) / n).mad(y, float(j) / n).mad(up, unit() * bumps);
				vert(v);
			}
		const auto at = [&](int i, int j)
		{
			const u32 v = first + i + j * (n + 1);
			if (below(3)) return v;
			Fvector copy = l.verts[v];
			if (!below(3)) copy.x += between(-2e-5f, 2e-5f), copy.y += between(-2e-5f, 2e-5f);
			return vert(copy);
		};
		for (int j = 0; j < n; ++j)
			for (int i = 0; i < n; ++i)
			{
				if (!below(50)) continue; // a hole
				tri(at(i, j), at(i, j + 1), at(i + 1, j));
				tri(at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
				if (!below(20)) tri(at(i, j), at(i, j + 1), vert(Fvector().set(from.x + unit(), from.y + unit(), from.z + unit()))); // a third one on an edge
				if (!below(60)) tri(at(i, j), at(i, j), at(i + 1, j)); // without area
			}
	}
};
static LevelData make_level()
{
	LevelData l;
	l.seed = g_random();
	l.lasts = between(0, 2);
	Builder b{l};
	const Fvector X = Fvector().set(1, 0, 0), Y = Fvector().set(0, 1, 0), Z = Fvector().set(0, 0, 1);
	const Fvector away = below(3) ? Fvector().set(0, 0, 0) : Fvector().set(between(-900, 900), between(-50, 50), between(-900, 900));
	for (int k = 2 + below(6); k; --k)
	{
		Fvector p = Fvector().set(between(-4, 4), between(-2, 2), between(-4, 4)).add(away);
		const bool even = !below(3); // corners exactly on the borders of the grid in Rust
		if (even) p.set(floorf(p.x), floorf(p.y), floorf(p.z));
		const float size = even ? 1 << below(3) : between(0.5f, 5), bumps = below(3) ? unit() * size / 10 : 0;
		const int n = even ? 16 : below(6) ? 1 + below(8) : 10 + below(25);
		if (below(2)) // the three sides of a corner
		{
			Fvector x = Fvector(X).mul(size), y = Fvector(Y).mul(size), z = Fvector(Z).mul(size);
			b.sheet(p, x, z, n, bumps);
			b.sheet(p, y, x, n, bumps);
			b.sheet(p, z, y, n, bumps);
		}
		else // in any direction
		{
			Fvector x, y;
			x.random_dir().mul(size);
			y.random_dir().mul(size);
			b.sheet(p, x, y, n, bumps);
		}
	}
	return l;
}

static u64 g_checks, g_differ;
static void compare(Side& a, Side& b, const char* what)
{
	g_checks += a.out.n.size();
	if (a.out.n != b.out.n && ++g_differ <= 10)
	{
		size_t i = 0;
		while (i < a.out.n.size() && i < b.out.n.size() && a.out.n[i] == b.out.n[i]) ++i;
		const char* part = "";
		size_t at = 0;
		for (auto& p : a.out.parts) if (p.first <= i) at = p.first, part = p.second;
		printf("%s DIFFERS: %zu and %zu numbers, the first other one is %08x and %08x, number %zu of %s\n", what, a.out.n.size(), b.out.n.size(), i < a.out.n.size() ? a.out.n[i] : 0, i < b.out.n.size() ? b.out.n[i] : 0, i - at, part);
	}
	a.out = b.out = Answer();
}

// Microseconds for looking at all marks from the middle, with no output kept, and for the check of their times.
static void speed(u32 marks)
{
	LevelData level = make_level();
	while (level.tris.size() < 4000) level = make_level();
	level.lasts = 1000;
	for (const char* name : {"original", "engine"})
	{
		std::unique_ptr<Side> s(name[0] == 'o' ? new_side_plain(level) : new_side_engine(level));
		std::mt19937 random(1);
		for (u32 i = 0; i < marks; ++i)
		{
			Shot shot = {u32(random() % (level.tris.size() / 4)), u32(random() % 3), {}, 0.05f, 0, 0};
			shot.at = level.verts[level.tris[shot.tri * 4]];
			s->now += 0.01f;
			s->shoot(shot);
			s->out = Answer();
		}
		LookData k = {};
		k.eye.add(level.verts[0], Fvector().set(0, 1, -12));
		Fmatrix view, project;
		view.build_camera_dir(k.eye, Fvector().set(0, 0, 1), Fvector().set(0, 1, 0));
		project.build_projection(deg2rad(60.f), 0.6f, 0.2f, 300);
		k.xform.mul(project, view);
		k.sectors = 15;
		k.quiet = true;
		double best[2] = {1e9, 1e9};
		for (int i = 0; i < 300; ++i)
			for (int what = 0; what < 2; ++what)
			{
				const auto start = std::chrono::steady_clock::now();
				what ? s->update(true) : s->look(k);
				best[what] = std::min(best[what], std::chrono::duration<double, std::micro>(std::chrono::steady_clock::now() - start).count());
			}
		printf("%s: drawing %.1f us, time passing %.2f us\n", name, best[0], best[1]);
	}
}

int main(int argc, char** argv)
{
	if (argc < 3) return 2;
	if (!strcmp(argv[1], "speed")) return speed(atoi(argv[2])), 0;
	const int levels = atoi(argv[1]);
	g_random.seed(atoi(argv[2]));
	_mm_setcsr(_mm_getcsr() | 0x8040); // as the engine's threads
	Counts all = {};
	for (int l = 0; l < levels; ++l)
	{
		const LevelData level = make_level();
		std::unique_ptr<Side> a(new_side_plain(level)), b(new_side_engine(level));
		const auto both = [&](const char* what, auto step)
		{
			step(*a);
			step(*b);
			compare(*a, *b, what);
		};
		Shot s = {};
		const u32 tris = u32(level.tris.size() / 4);
		for (int i = 0; i < 80; ++i)
		{
			const auto corner = [&](u32 k) { return level.verts[level.tris[s.tri * 4 + k]]; };
			a->now = b->now = a->now + (below(10) ? unit() * 0.2f : unit() * 10) + 0.001f;
			const u32 what = below(20);
			if (what < 11)
			{
				if (!i || !below(6)) // otherwise the same place again
				{
					s.tri = below(tris);
					float u = unit(), v = unit();
					if (u + v > 1) u = 1 - u, v = 1 - v;
					s.at.from_bary(corner(0), corner(1), corner(2), 1 - u - v, u, v);
					s.size = below(8) ? between(0.02f, 0.6f) : between(1, 4);
				}
				else s.at.mad(Fvector().random_dir(), between(0, 0.04f));
				if (!below(6)) s.at.mad(Fvector().random_dir(), s.size * unit() * (below(3) ? 1 : 3)); // not on the triangle
				if (!below(30)) s.at.x += 100;
				if (!below(4)) s.texture = below(3);
				const u32 kind = below(4);
				s.lasts = kind == 0 ? 0 : kind == 1 ? -1 : unit() * 5;
				s.turned = below(3) ? between(-180, 180) : 0;
				both("a mark", [&](Side& x) { x.shoot(s); });
			}
			else if (what < 16) both("time passing", [&](Side& x) { x.update(); });
			else if (what < 19 || below(3))
			{
				LookData k = {};
				const Fvector target = level.verts[below(u32(level.verts.size()))];
				k.eye.random_dir().mul(between(0.1f, 20)).add(target);
				Fvector dir = Fvector().sub(target, k.eye).normalize();
				if (!below(10)) k.eye = s.at; // right in a mark
				Fmatrix view, project;
				view.build_camera_dir(k.eye, dir, Fvector().set(0, 1, 0));
				project.build_projection(deg2rad(between(10, 90)), 0.6f, 0.2f, between(5, 300));
				k.xform.mul(project, view);
				k.discard = below(3) ? powf(10, between(-6, -1)) : 0;
				k.sectors = below(3) ? 15 : below(16);
				both("drawing", [&](Side& x) { x.look(k); });
			}
			else both("clearing", [&](Side& x) { x.clear(); });
		}
		all.made += a->counts.made;
		all.missed += a->counts.missed;
		all.replaced += a->counts.replaced;
		all.over += a->counts.over;
		all.drawn += a->counts.drawn;
		all.corners += a->counts.corners;
		all.most = _max(all.most, a->counts.most);
	}
	const bool ok = !g_differ && all.made && all.missed && all.replaced && all.over && all.drawn;
	printf("%llu comparisons, %llu differ; %llu marks made, %llu in the place of another, %llu not on the level, %llu over, %llu seen, %llu corners, up to %llu in one\n",
	       g_checks, g_differ, all.made, all.replaced, all.missed, all.over, all.drawn, all.corners, all.most);
	return !ok;
}
