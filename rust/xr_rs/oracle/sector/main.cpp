// Makes levels of rooms with openings between them, asks for sectors, and
// compares the two sides after every step.
//   sector_rig <levels> <seed>
//   sector_rig <levels> <seed> speed    how long it takes, instead
#include "side_common.h"
#include "_reader.inc"
// Never compressed here
IReader* IReader::open_chunk(u32 id)
{
	const u32 size = find_chunk(id, nullptr);
	return size ? new IReader(pointer(), int(size)) : nullptr;
}
void IReader::close() { delete this; }
#include <chrono>
#include <xmmintrin.h>

DeviceStub Device_;
#undef Device
DeviceStub Device; // of the maths headers
#define Device Camera
CameraStub Camera;
CRandom Random;
XrRsHom* g_hom = xr_rs_hom_new(&Random);

#include "levels.h"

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

static u64 g_checks, g_differ;
static void compare(Side& a, Side& b, const char* what)
{
	g_checks += a.out.n.size();
	if (a.out.n != b.out.n && ++g_differ <= 10)
	{
		size_t i = 0;
		while (i < a.out.n.size() && i < b.out.n.size() && a.out.n[i] == b.out.n[i]) ++i;
		printf("%s DIFFERS: %zu and %zu numbers, the first other one is number %zu\n", what, a.out.n.size(), b.out.n.size(), i);
	}
	a.out = b.out = Answer();
}

// Each question many times, the best of some rounds, original and engine in turns
static void speed(Side* const sides[2], int levels)
{
	static const char* const names[] = {"sector", "sector in a direction", "sector of the camera", "sectors around", "sectors in a frustum"};
	double sum[5][2] = {};
	for (int l = 0; l < levels; ++l)
	{
		const Level level = make_level(true);
		load_occluders(level);
		for (int s = 0; s < 2; ++s) sides[s]->load(level);
		std::vector<Fvector> places(200), dirs(200);
		for (auto& p : places) p = level.rooms.inside(below(level.rooms.count()));
		for (auto& d : dirs) d.random_dir();
		for (int what = 0; what < 5; ++what)
		{
			if (what == 2 && level.nowhere) continue;
			double best[2] = {1e9, 1e9};
			for (int round = 0; round < 10; ++round)
				for (int s = 0; s < 2; ++s)
				{
					const auto start = std::chrono::steady_clock::now();
					for (u32 i = 0; i < places.size(); ++i)
						sides[s]->detect(what, places[i], dirs[i], 1, 0);
					best[s] = std::min(best[s], std::chrono::duration<double, std::nano>(std::chrono::steady_clock::now() - start).count() / places.size());
					sides[s]->out = Answer();
				}
			for (int s = 0; s < 2; ++s) sum[what][s] += best[s];
		}
		for (int s = 0; s < 2; ++s) sides[s]->unload();
	}
	for (int what = 0; what < 5; ++what) printf("%-28s original %6.0f, engine %6.0f\n", names[what], sum[what][0] / levels, sum[what][1] / levels);
}

int main(int argc, char** argv)
{
	if (argc < 3) return 2;
	const int levels = atoi(argv[1]);
	g_random.seed(atoi(argv[2]));
	_mm_setcsr(_mm_getcsr() | 0x8040); // as the engine's threads
	Side* const sides[2] = {new_side_plain(), new_side_engine()};
	Side &a = *sides[0], &b = *sides[1];
	if (argc > 3) return speed(sides, levels), 0;
	u64 bad = 0, cut = 0, entered = 0, found[5] = {};
	for (int l = 0; l < levels; ++l)
	{
		const Level level = make_level(false);
		load_occluders(level);
		const int sectors = a.load(level);
		const int in_rust = b.load(level);
		if (level.cut && in_rust != sectors) // it read on in the portals of the level, which come next, or behind the file
		{
			++cut;
			a.unload(), b.unload();
			a.out = b.out = Answer();
			continue;
		}
		if (in_rust != sectors && ++g_differ <= 10) printf("loading DIFFERS: the original finds %d sectors\n", sectors);
		compare(a, b, "loading");
		bad += sectors < 0;
		if (sectors != level.rooms.count()) // the file of sectors ends at an empty one
		{
			a.unload(), b.unload();
			continue;
		}
		for (int i = 0; i < 60; ++i)
		{
			int what = below(5);
			if (what == 2 && level.nowhere) what = 0; // the C++ crashes there
			const int room = below(level.rooms.count());
			Fvector P = level.rooms.inside(room), dir;
			dir.random_dir();
			if (!level.portals.empty() && !below(3)) P = level.portals[below(u32(level.portals.size()))].middle();
			const float range = unit() * 10;
			const int sector = below(10) ? room : -1;
			found[what] += a.detect(what, P, dir, range, sector);
			b.detect(what, P, dir, range, sector);
			static const char* const names[] = {"sector", "sector in a direction", "sector of the camera", "sectors around", "sectors in a frustum"};
			compare(a, b, names[what]);
		}
		// A walk, with pictures from the same place and steps too small to count
		Fvector P = level.rooms.inside(below(level.rooms.count()));
		for (int i = 0; i < 40 && !level.nowhere; ++i)
		{
			if (!below(3)) P = level.rooms.inside(below(level.rooms.count()));
			else if (!below(3)) P.x += 5e-8f;
			else if (!below(2)) P.x += unit() - 0.5f, P.z += unit() - 0.5f;
			else if (!below(6)) P.y += 1e4f; // nothing is there
			a.look(P), b.look(P);
			entered += a.out.n[0];
			compare(a, b, "walk of the camera");
		}
		a.unload(), b.unload();
	}
	bool ok = !g_differ && bad && entered;
	for (u64 n : found) ok &= n != 0;
	printf("%llu comparisons, %llu differ; %llu levels that cannot be used, %llu read behind the list of sectors, sectors found %llu %llu %llu %llu %llu, %llu entered\n",
	       g_checks, g_differ, bad, cut, found[0], found[1], found[2], found[3], found[4], entered);
	return !ok;
}
