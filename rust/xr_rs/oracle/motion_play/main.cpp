// Random models that start, fade and stop random motions, in the old C++ and in Rust behind the class of today. After
// every step all motions and all lists must be the same.
//
//     ./play_rig [models] [first seed]
#include "model.h"

DeviceStub Device;
Fmatrix Fidentity;
u64 g_locks;
CRandom Random;
bool CMotionDef::StopAtEnd() { return !!(flags & esmStopAtEnd); } // as in SkeletonMotions.cpp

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
static std::string name() { return std::string(1, "abAB_~\xe9"[below(7)]) + std::to_string(below(40)); }

static std::string lower(std::string s) { for (char& c : s) if (c >= 'A' && c <= 'Z') c += 32; return s; }

static void make_model(ModelData& m)
{
	const u32 bones = 1 + below(30);
	for (u32 i = 0; i < bones; ++i) m.parents.push_back(i ? below(i) : 0);
	m.parts.resize(1 + below(5));
	for (u32 i = 0; i < bones; ++i) m.parts[below(m.parts.size())].push_back(i);
	if (!below(5)) m.parts[0].push_back(below(bones)); // a bone in two parts, or twice in one
	m.files.resize(1 + below(4));
	for (auto& f : m.files)
	{
		const u32 motions = 1 + below(30);
		for (u32 i = 0; i < motions; ++i)
		{
			CMotionDef d;
			d.flags = below(4);
			d.bone_or_part = d.flags & esmFX ? (below(4) ? below(bones) : BI_NONE) : below(3) ? below(m.parts.size()) : BI_NONE;
			d.motion = i;
			d.speed = rnd() % 2000;
			d.power = rnd() % 2000;
			d.accrue = rnd();
			d.falloff = rnd();
			// A cycle goes no slower than it comes: the file is read like that.
			if (!(d.flags & esmFX) && d.falloff >= d.accrue) d.falloff = d.accrue - 1;
			f.defs.push_back(d);
			CMotion motion;
			motion.set_flags(0);
			motion.set_count(1 + below(30));
			f.motions.push_back(motion);
			const shared_str s = lower(name()).c_str(); // the file is read like that too
			f.names.push_back(s);
			f.all.insert({s, i});
			(d.flags & esmFX ? f.fx : f.cycles).insert({s, i});
		}
	}
}
static MotionID some_motion(const ModelData& m, bool fx)
{
	for (int i = 0; i < 20; ++i)
	{
		const u32 file = below(m.files.size()), motion = below(m.files[file].defs.size());
		if (!!(m.files[file].defs[motion].flags & esmFX) == fx) return MotionID(file, motion);
	}
	return MotionID();
}

// ---- callbacks of the game: told about the end of a motion, it may start another -----------
static MotionID g_next[4];
static void on_end(CBlend* b)
{
	Side* side = (Side*)b->CallbackParam;
	side->events.push_back(int(b - side->pool()));
	const u32 n = side->events.size() * 7 + b->motionID.val;
	if (n % 3 == 0 && side->playing(n % 5) < 60 && g_next[n % 4].valid()) side->events.push_back(side->play_part(n % 5, g_next[n % 4], true, on_end, n % 7 ? 0 : 2));
	if (n % 11 == 0) side->fade(n % 5, 3, 0xf);
	// Not of the part whose motions are being moved on: there the old C++ runs past the end of its list
	if (n % 13 == 0 && n % 5 != b->bone_or_part) side->close(n % 5, 1 << n % 4);
}
// Told that a motion is gone
void on_destroy(Side* side, CBlend* b)
{
	side->events.push_back(1000 + int(b - side->pool()));
	const u32 n = side->events.size() * 5 + b->motionID.val;
	if (n % 9 == 0 && side->playing(n % 5) < 60 && g_next[n % 4].valid()) side->events.push_back(side->play_part(n % 5, g_next[n % 4], true, on_end, n % 7 ? 0 : 2));
}

static u64 g_checks, g_differ;
bool State::operator==(const State& b) const
{
	return lists == b.lists && events == b.events && pool == b.pool;
}
static void expect(bool same, const char* what)
{
	++g_checks;
	if (!same && ++g_differ <= 20) printf("DIFFERS: %s\n", what);
}

int main(int argc, char** argv)
{
	const u32 models = argc > 1 ? atoi(argv[1]) : 200, seed = argc > 2 ? atoi(argv[2]) : 1;
	u64 started = 0, found = 0, missing = 0, no_room = 0, told = 0, full = 0;
	size_t most = 0;
	Device.dwTimeGlobal = 1000;
	for (u32 n = 0; n < models; ++n)
	{
		g_state = (u64(seed) << 32) + n;
		ModelData data;
		make_model(data);
		std::unique_ptr<Side> a(new_side_plain(data)), b(new_side_engine(data));
		for (MotionID& id : g_next) id = some_motion(data, false);
		const bool crowded = !below(3); // hardly anything ends, until the pool is full
		if (data.parts.size() == 5 && g_next[0].valid() && !below(4)) // until all 320 places are taken
		{
			for (u32 i = 0; i < 5 * 62 + 14; ++i)
			{
				const MotionID id = g_next[0];
				const float power = unit();
				const int x = i < 5 * 62 ? a->play_part(i % 5, id, false, nullptr, 1) : a->play_fx_at(0, id, power);
				const int y = i < 5 * 62 ? b->play_part(i % 5, id, false, nullptr, 1) : b->play_fx_at(0, id, power);
				expect(x == y, "filling up");
				if (i == 5 * 62 + 13 && x == -1) ++full;
			}
			expect(a->state() == b->state(), "filling up");
			a->restart();
			b->restart();
		}
		for (u32 step = 0; step < 150; ++step)
		{
			++Device.dwFrame;
			if (below(2)) Device.dwTimeGlobal += below(crowded ? 3 : 90);
			const char* what = "";
			int x = 0, y = 0;
			const u8 channel = below(crowded ? 2 : 3) ? below(4) : 0, mask = below(2) ? 1 << channel : rnd();
			const bool mix = below(4), once = below(2);
			const PlayCallback c = below(3) ? on_end : nullptr;
			const int part = below(8) ? below(5) : below(3) ? BI_NONE : below(9);
			const MotionID id = below(60) ? some_motion(data, false) : MotionID();
			// The engine does not look whether a part has room for one more.
			u32 fullest = 0;
			{
				const State s = a->state();
				for (int i = 0; i < 5; ++i) fullest = std::max<u32>(fullest, s.lists[i].size());
			}
			if (fullest > 50) { a->restart(); b->restart(); }
			switch (below(10))
			{
			case 0:
			{
				const std::string s = name();
				if (a->find(1, s.c_str()) == MotionID().val) break;
				what = "motion by name";
				x = a->play_name(s.c_str(), mix, c, channel);
				y = b->play_name(s.c_str(), mix, c, channel);
				break;
			}
			case 1: case 2:
				if (!id.valid()) break;
				what = "motion of a part";
				x = a->play_part(part == BI_NONE ? -1 : part, id, mix, c, channel);
				y = b->play_part(part == BI_NONE ? -1 : part, id, mix, c, channel);
				break;
			case 3: case 4:
			{
				const float accrue = unit() * 10, falloff = unit() * 10, speed = below(9) ? unit() * 2 : -unit();
				what = "motion with own numbers";
				x = a->play_own(part, id, mix, accrue, falloff, speed, once, c, channel);
				y = b->play_own(part, id, mix, accrue, falloff, speed, once, c, channel);
				break;
			}
			case 5:
			{
				const MotionID fx = some_motion(data, true);
				if (!fx.valid()) break;
				const float power = unit();
				what = "effect";
				x = a->play_fx(fx, power);
				y = b->play_fx(fx, power);
				break;
			}
			case 6:
			{
				const int bone = below(6) ? below(data.parents.size()) : BI_NONE;
				const float power = unit();
				what = "effect of a bone";
				x = a->play_fx_at(bone, id, power);
				y = b->play_fx_at(bone, id, power);
				break;
			}
			case 7:
			{
				const float falloff = unit() * 9;
				what = "fading";
				const int p = below(5);
				a->fade(p, falloff, mask);
				b->fade(p, falloff, mask);
				break;
			}
			case 8:
				if (crowded && below(4)) break;
				what = "closing";
				a->close(part, mask);
				b->close(part, mask);
				break;
			default:
			{
				const float dt = crowded ? 0.001f : unit() * 0.2f;
				const bool force = below(2), leave = !below(6), done = below(4);
				what = "time";
				Device.dwTimeGlobal += 1 + below(80);
				a->update(dt, force, leave, done);
				b->update(dt, force, leave, done);
				break;
			}
			}
			expect(x == y, what);
			const State s = a->state(), t = b->state();
			expect(s == t, what);
			started += x >= 0 && what[0];
			no_room += x == -1;
			for (u32 i = 6; i < s.lists.size(); ++i) most = std::max(most, s.lists[i].size());
			for (int k = 0; k < 4; ++k)
			{
				const std::string f = name();
				const u32 p = a->find(k, f.c_str()), q = b->find(k, f.c_str());
				expect(p == q, "name");
				(p == MotionID().val ? missing : found)++;
			}
			if (!below(200)) { a->restart(); b->restart(); }
		}
		told += a->events.size();
	}
	printf("%llu comparisons, %llu differ; %llu motions started, %llu without room or part, %llu calls to the game, %llu times full, up to %zu motions on a bone, names: %llu found, %llu not\n",
	       g_checks, g_differ, started, no_room, told, full, most, found, missing);
	return g_differ || !started || !found || !missing || !no_room || !told || !full || most != MAX_BLENDED;
}
