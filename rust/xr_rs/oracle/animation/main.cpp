// Random models with random motions, played by the old C++ and by Rust.
// Every key, matrix, blend and box must be the same.
//
//     ./anim_rig [models] [first seed]
//     ./anim_rig [models] [first seed] speed    how long a bone takes, instead of comparing
#include "model.h"
#include <xmmintrin.h>
#include <x86intrin.h>

DeviceStub Device;
Fmatrix Fidentity;
CRandom Random;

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
static Fvector vec(float a) { Fvector v; v.set(span(a), span(a), span(a)); return v; }
static Fquaternion turn(float most)
{
	Fvector axis = vec(1);
	if (axis.square_magnitude() < 1e-3f) axis.set(0, 1, 0);
	axis.normalize();
	Fquaternion q;
	q.rotation(axis, span(most));
	return q;
}

template <class T> static smem_value* keep(ModelData& m, const std::vector<T>& v)
{
	m.memory.emplace_back(sizeof(smem_value) + v.size() * sizeof(T));
	memcpy((void*)(m.memory.back().data() + sizeof(smem_value)), v.data(), v.size() * sizeof(T));
	return (smem_value*)m.memory.back().data();
}
static CMotion motion(ModelData& m, u32 count)
{
	CMotion M;
	M.set_count(count);
	const u8 flags = below(8);
	M.set_flags(flags);
	const int style = below(4); // smooth, jumping about, standing still, any numbers
	std::vector<CKeyQR> r;
	Fquaternion q = turn(PI);
	for (u32 i = 0; i < (flags & flRKeyAbsent ? 1 : count); ++i)
	{
		if (style == 0) q.mul(Fquaternion(q), turn(0.1f));
		if (style == 1) q = turn(PI);
		q.normalize();
		const float s = below(10) ? 1.f : -1.f; // the same turn with the other sign
		CKeyQR k = {s16(q.x * s * 32767), s16(q.y * s * 32767), s16(q.z * s * 32767), s16(q.w * s * 32767)};
		if (style == 3) k = {s16(rnd()), s16(rnd()), s16(rnd()), s16(rnd())};
		r.push_back(k);
	}
	M._keysR.p_ = keep(m, r);
	std::vector<CKeyQT8> t8;
	std::vector<CKeyQT16> t16;
	for (u32 i = 0; i < count; ++i) { t8.push_back({s8(rnd()), s8(rnd()), s8(rnd())}); t16.push_back({s16(rnd()), s16(rnd()), s16(rnd())}); }
	if (flags & flTKeyPresent) { if (flags & flTKey16IsBit) M._keysT16.p_ = keep(m, t16); else M._keysT8.p_ = keep(m, t8); }
	M._initT = vec(0.5f);
	M._sizeT = vec(flags & flTKey16IsBit ? 1e-5f : 3e-3f);
	return M;
}

static void make_model(ModelData& m)
{
	const u32 bones = below(20) ? 1 + below(24) : 60 + below(12); // a few with more than 64
	for (u32 i = 0; i < bones; ++i)
	{
		Fobb b;
		Fmatrix x;
		x.rotation(turn(PI));
		x.c = vec(0.2f);
		b.m_halfsize = below(5) ? vec(0.3f) : Fvector().set(0, 0, 0);
		b.xform_set(x);
		m.boxes.push_back(b);
		m.parents.push_back(i ? below(i) : 0);
	}
	m.memory.reserve(4096);
	for (u32 i = 0; i < 12; ++i)
	{
		const u32 count = below(6) ? 2 + below(40) : 1;
		std::vector<CMotion> all;
		for (u32 b = 0; b < bones; ++b) all.push_back(motion(m, count));
		m.motions.push_back(all);
	}
}

// ---- callbacks of the game ---------------------------------------------------------------
struct CallbackUser
{
	Side* other; // another model, updated from inside the callback
	int calls = 0;
};
static void on_end(CBlend* B)
{
	CallbackUser& u = *(CallbackUser*)B->CallbackParam;
	++u.calls;
	switch (u.calls % 5)
	{
	case 1: B->fall_at_end = !B->fall_at_end; break;
	case 2: B->speed *= 0.5f; B->timeCurrent = 0; B->stop_at_end_callback = TRUE; break;
	case 3: B->set_falloff_state(); B->blendAmount *= 0.7f; break;
	case 4: if (u.other) u.other->update(0.02f, true, false); break;
	}
}

static void start(Side* s, CallbackUser& user, const CBlend& b, int i, bool fx, const std::vector<int>& bones)
{
	CBlend& B = s->pool()[i];
	B = b;
	B.CallbackParam = &user;
	if (fx) s->play_fx(i); else s->play_cycle(b.bone_or_part, i);
	for (int bone : bones) s->give(bone, i);
}
static CBlend new_blend(const ModelData& m, bool fx, bool one_channel, bool faint)
{
	CBlend b;
	memset((void*)&b, 0, sizeof b);
	const u32 motion = below(m.motions.size());
	b.motionID.set(0, motion);
	b.timeTotal = const_cast<CMotion&>(m.motions[motion][0]).GetLength();
	b.timeCurrent = below(3) ? 0.f : unit() * b.timeTotal;
	if (!below(20)) b.timeCurrent = span(4); // before the start or after the end
	b.blendAmount = below(3) ? unit() : below(2) ? 1.f : EPS_S;
	if (!below(40)) b.blendAmount = (float[]){0.f, -0.5f, 1e-40f, NAN}[below(4)];
	b.blendPower = below(4) ? 1.f : unit() * 2;
	if (faint) { b.blendPower = unit() * EPS_S; b.blendAmount = unit() * b.blendPower; }
	b.blendAccrue = 0.5f + unit() * 8;
	b.blendFalloff = 0.5f + unit() * 8;
	b.speed = below(5) ? 0.5f + unit() : span(2);
	b.playing = below(12) != 0;
	b.stop_at_end = !fx && below(2);
	b.stop_at_end_callback = below(6) != 0;
	b.fall_at_end = b.stop_at_end && below(2);
	b.Callback = below(4) ? on_end : nullptr;
	b.channel = fx || one_channel ? 0 : (below(3) ? below(4) : 0);
	b.bone_or_part = fx ? below(m.boxes.size()) : below(4);
	if (below(3)) b.set_accrue_state(); else b.set_falloff_state();
	return b;
}

// ---- comparing ---------------------------------------------------------------------------
static u64 g_checks, g_differ;
static bool same(const void* a, const void* b, size_t floats)
{
	const float *p = (const float*)a, *q = (const float*)b;
	for (size_t i = 0; i < floats; ++i) if (memcmp(p + i, q + i, 4) && !(p[i] != p[i] && q[i] != q[i])) return false;
	return true;
}
static void expect(bool same, const char* what)
{
	++g_checks;
	if (!same && ++g_differ <= 20) printf("DIFFERS: %s\n", what);
}
static void compare(Side* a, Side* b)
{
	const State s = a->state(), t = b->state();
	for (size_t i = 0; i < s.pool.size(); ++i)
	{
		const CBlend &x = s.pool[i], &y = t.pool[i];
		expect(same(&x.blendAmount, &y.blendAmount, 3) && same(&x.blendAccrue, &y.blendAccrue, 4), "numbers of a blend");
		expect(x.blend_state() == y.blend_state() && x.motionID == y.motionID && x.channel == y.channel && x.bone_or_part == y.bone_or_part &&
			!memcmp(&x.playing, &y.playing, 16) && x.Callback == y.Callback && x.dwFrame == y.dwFrame, "state of a blend");
	}
	for (u32 p = 0; p < MAX_PARTS; ++p) expect(s.cycles[p] == t.cycles[p], "cycles");
	expect(s.fx == t.fx, "effects");
	expect(s.stopped == t.stopped, "blends taken away");
	for (size_t i = 0; i < s.transforms.size(); ++i)
	{
		expect(same(&s.transforms[i], &t.transforms[i], 16), "matrix");
		expect(same(&s.hidden[i], &t.hidden[i], 16), "hidden matrix");
	}
	expect(same(&s.box, &t.box, 6) && same(&s.sphere, &t.sphere, 4), "box");
}

// Ticks per bone, the original and the engine in turns, for bones with 1, 2, 3 and 4 motions. The
// last kind is a character with a motion that is added on top (channel 2).
static void speed(u32 models, u32 seed)
{
	_mm_setcsr(0x9fc0);
	for (u32 kind = 1; kind <= 5; ++kind)
	{
		u64 sum[3][2] = {}, bones = 0;
		for (u32 n = 0; n < models; ++n)
		{
			g_state = (u64(seed) << 32) + n;
			ModelData data;
			while (data.boxes.size() < 60) { data.~ModelData(); new (&data) ModelData; make_model(data); }
			Side* const sides[2] = {new_side_plain(data), new_side_engine(data)};
			CallbackUser user = {nullptr};
			std::vector<int> all;
			const u32 count = data.boxes.size();
			for (u32 i = 0; i < count; ++i) all.push_back(i);
			for (u32 i = 0; i < std::min(kind, 4u); ++i)
			{
				CBlend b = new_blend(data, false, true, false);
				b.timeCurrent = unit() * b.timeTotal;
				b.blendAmount = 0.1f + unit();
				b.channel = kind == 5 && i == 3 ? 2 : 0;
				for (Side* s : sides) start(s, user, b, i, false, all);
			}
			std::vector<SKeyTable> tables(count);
			Fmatrix parent;
			parent.rotation(turn(PI));
			parent.c = vec(3);
			u64 low[3][2];
			memset(low, 0xff, sizeof low);
			for (int round = 0; round < 40; ++round)
				for (int side = 0; side < 2; ++side)
				{
					Side* const s = sides[side];
					for (SKeyTable& t : tables) std::fill_n(t.chanel_blend_conts, MAX_CHANNELS, 0);
					const u64 t0 = __rdtsc();
					for (u32 i = 0; i < count; ++i) s->keys(i, 0xff, tables[i]);
					const u64 t1 = __rdtsc();
					for (u32 i = 0; i < count; ++i) s->matrix(i, tables[i], parent);
					const u64 t2 = __rdtsc();
					s->bones(0xff);
					const u64 t3 = __rdtsc();
					low[0][side] = std::min(low[0][side], t1 - t0);
					low[1][side] = std::min(low[1][side], t2 - t1);
					low[2][side] = std::min(low[2][side], t3 - t2);
				}
			for (int k = 0; k < 3; ++k) for (int side = 0; side < 2; ++side) sum[k][side] += low[k][side];
			bones += count;
			for (Side* s : sides) delete s;
		}
		printf("%u motions%s:", std::min(kind, 4u), kind == 5 ? ", one added" : "");
		static const char* const names[] = {"keys", "matrix", "both"};
		for (int k = 0; k < 3; ++k) printf("  %s %llu -> %llu", names[k], (unsigned long long)(sum[k][0] / bones), (unsigned long long)(sum[k][1] / bones));
		printf("  ticks a bone\n");
	}
}

int main(int argc, char** argv)
{
	const u32 models = argc > 1 ? atoi(argv[1]) : 200, seed = argc > 2 ? atoi(argv[2]) : 1;
	Fidentity.identity();
	if (argc > 3 && !strcmp(argv[3], "speed")) { speed(models, seed); return 0; }
	u64 callbacks = 0, gone = 0, most = 0;
	for (u32 n = 0; n < models; ++n)
	{
		g_state = (u64(seed) << 32) + n;
		_mm_setcsr(n & 1 ? 0x9fc0 : 0x1f80); // half of them with denormals as zero, as in the engine
		ModelData data, data2;
		make_model(data);
		make_model(data2);
		Side* a[2] = {new_side_plain(data), new_side_plain(data2)};
		Side* b[2] = {new_side_engine(data), new_side_engine(data2)};
		CallbackUser ua[2] = {{a[1]}, {nullptr}}, ub[2] = {{b[1]}, {nullptr}};
		int next[2] = {0, 0};
		for (u32 frame = 1; frame <= 40; ++frame)
		{
			++Device.dwFrame;
			for (int w = 0; w < 2; ++w)
				for (u32 i = frame == 1 ? 6 + below(12) : below(3); i && next[w] < int(POOL); --i)
				{
					const ModelData& d = w ? data2 : data;
					const bool fx = !below(4);
					const CBlend blend = new_blend(d, fx, n % 4 == 0, n % 16 >= 14);
					std::vector<int> bones;
					const u32 part = 1 + below(frame % 4 ? 3 : 1);
					for (size_t x = 0; x < d.boxes.size(); ++x) if (below(part) == 0) bones.push_back(x);
					State s = a[w]->state();
					if ((fx ? s.fx.size() : s.cycles[blend.bone_or_part].size()) >= 60) continue;
					start(a[w], ua[w], blend, next[w], fx, bones);
					start(b[w], ub[w], blend, next[w], fx, bones);
					++next[w];
				}
			if (!below(6))
			{
				const int c = below(4);
				const float f = below(8) ? unit() * 1.5f : 0.f;
				for (Side* s : {a[0], b[0]}) s->factor(c, f);
			}
			if (!below(6))
			{
				const u64 mask = below(2) ? ~u64(0) : u64(rnd()) << 32 | rnd();
				for (Side* s : {a[0], b[0]}) s->show(mask);
			}
			const float dt = below(10) ? unit() * 0.066f : below(2) ? span(0.3f) : 0.f;
			const bool force = below(2), leave = !below(5);
			const u8 mask = below(3) ? 0xff : u8(rnd());
			for (Side* s : {a[0], b[0]}) { s->update(dt, force, leave); s->bones(mask); if (frame % 2) s->box(); }
			compare(a[0], b[0]);
			compare(a[1], b[1]);

			// The two halves on their own, without the walk over the skeleton.
			const int bone = below(data.boxes.size());
			SKeyTable ka, kb;
			a[0]->keys(bone, mask, ka);
			b[0]->keys(bone, mask, kb);
			for (u32 c = 0; c < MAX_CHANNELS; ++c)
			{
				expect(ka.chanel_blend_conts[c] == kb.chanel_blend_conts[c], "number of keys");
				most = std::max<u64>(most, ka.chanel_blend_conts[c]);
				for (int i = 0; i < ka.chanel_blend_conts[c] && i < kb.chanel_blend_conts[c]; ++i)
					expect(same(&ka.keys[c][i], &kb.keys[c][i], 7) && ka.blends[c][i] - a[0]->pool() == kb.blends[c][i] - b[0]->pool(), "key");
			}
			if (ka.chanel_blend_conts[0] && kb.chanel_blend_conts[0]) ka.keys[0][0].Q = kb.keys[0][0].Q = turn(PI);
			Fmatrix parent;
			parent.rotation(turn(PI));
			parent.c = vec(3);
			a[0]->matrix(bone, ka, parent);
			b[0]->matrix(bone, kb, parent);
			compare(a[0], b[0]);
		}
		expect(ua[0].calls == ub[0].calls && ua[1].calls == ub[1].calls, "number of callbacks");
		callbacks += ua[0].calls + ua[1].calls;
		gone += a[0]->state().stopped.size();
		for (int w = 0; w < 2; ++w) { delete a[w]; delete b[w]; }
	}
	printf("%llu comparisons, %llu differ; %llu callbacks, %llu motions faded out, up to %llu keys in a channel\n",
	       (unsigned long long)g_checks, (unsigned long long)g_differ, (unsigned long long)callbacks, (unsigned long long)gone, (unsigned long long)most);
	return g_differ || !callbacks || !gone || most != MAX_BLENDED;
}
