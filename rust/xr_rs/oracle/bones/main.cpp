// Random models with random motions and callbacks of the game, all bones of them moved by the C++ and
// by Rust. Every matrix and every call of the game must be the same.
//
//     ./bones_rig [models] [first seed]
//     ./bones_rig [frames] [first seed] speed    how long a level full of people takes, instead of comparing
#include "model.h"
#include <thread>
#include <chrono>
#include <xmmintrin.h>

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
static Fmatrix place(float a) { Fmatrix m; m.rotation(turn(PI)); m.c = vec(a); return m; }

// ---- models ------------------------------------------------------------------------------
static void add(std::vector<u8>& to, u32 x) { to.insert(to.end(), (u8*)&x, (u8*)&x + 4); }
static void add(std::vector<u8>& to, float x) { add(to, *(u32*)&x); }
static void add(std::vector<u8>& to, const std::string& s) { to.insert(to.end(), s.c_str(), s.c_str() + s.size() + 1); }
static void make_bones(ModelData& m, u32 count, bool mixed_up)
{
	std::vector<u32> order(count);
	for (u32 i = 0; i < count; ++i) order[i] = i;
	if (mixed_up) for (u32 i = count; i > 1; --i) std::swap(order[i - 1], order[below(i)]);
	std::vector<int> parent(count, -1);
	for (u32 i = 1; i < count; ++i) parent[order[i]] = order[below(3) ? i - 1 : below(i)];
	std::vector<u8> names, joints, file;
	add(names, count);
	for (u32 i = 0; i < count; ++i)
	{
		add(names, "bone" + std::to_string(i));
		add(names, parent[i] < 0 ? "" : "bone" + std::to_string(parent[i]));
		for (u32 j = 0; j < 15; ++j) add(names, 0.f);
		add(joints, 0u);
		add(joints, "stone");
		for (u32 j = 0; j < 28 + 18; ++j) add(joints, 0u);
		for (u32 j = 0; j < 3; ++j) add(joints, span(PI));
		for (u32 j = 0; j < 3; ++j) add(joints, span(0.4f));
		for (u32 j = 0; j < 4; ++j) add(joints, 1.f);
	}
	for (u32 id : {13u, 16u})
	{
		const auto& part = id == 13 ? names : joints;
		add(file, id), add(file, u32(part.size()));
		file.insert(file.end(), part.begin(), part.end());
	}
	m.file.add(file.data(), file.size());
	const std::vector<BoneRead> list = read_bones(m.file, m.root);
	for (u32 i = 0; i < count; ++i)
	{
		CBoneData* B = new CBoneData;
		B->SelfID = u16(i), B->ParentID = list[i].parent;
		B->bind_transform = list[i].bind, B->m2b_transform = list[i].to_bone;
		m.bones.push_back(B);
	}
	for (u32 i = 0; i < count; ++i) if (i != m.root) m.bones[list[i].parent]->children.push_back(m.bones[i]);
}

template <class T> static void keep(ref_smem<T>& to, const std::vector<T>& v)
{
	to.p_ = (smem_value*)malloc(sizeof(smem_value) + v.size() * sizeof(T));
	memcpy((void*)to.p_->value, v.data(), v.size() * sizeof(T));
}
static CMotion motion(u32 count, u8 flags, int style)
{
	CMotion M;
	memset((void*)&M, 0, sizeof M);
	M.set_count(count);
	M.set_flags(flags);
	std::vector<CKeyQR> r;
	Fquaternion q = turn(PI);
	for (u32 i = 0; i < (flags & flRKeyAbsent ? 1 : count); ++i)
	{
		if (style == 0) q.mul(Fquaternion(q), turn(0.1f));
		if (style == 1) q = turn(PI);
		q.normalize();
		CKeyQR k = {s16(q.x * 32767), s16(q.y * 32767), s16(q.z * 32767), s16(q.w * 32767)};
		if (style == 3) k = {s16(rnd()), s16(rnd()), s16(rnd()), s16(rnd())};
		r.push_back(k);
	}
	keep(M._keysR, r);
	std::vector<CKeyQT8> t8;
	std::vector<CKeyQT16> t16;
	for (u32 i = 0; i < count; ++i) { t8.push_back({s8(rnd()), s8(rnd()), s8(rnd())}); t16.push_back({s16(rnd()), s16(rnd()), s16(rnd())}); }
	if (flags & flTKeyPresent) { if (flags & flTKey16IsBit) keep(M._keysT16, t16); else keep(M._keysT8, t8); }
	M._initT = vec(0.5f);
	M._sizeT = vec(flags & flTKey16IsBit ? 1e-5f : 3e-3f);
	return M;
}
static void forget(MotionSet* s)
{
	for (MotionVec* v : s->bones)
	{
		if (v) for (CMotion& M : *v) free(M._keysR.p_), free(M._keysT8.p_), free(M._keysT16.p_);
		delete v;
	}
	delete s;
}
static void forget(ModelData& m)
{
	for (CBoneData* b : m.bones) delete b;
}

static CBlend new_blend(const ModelData& m, bool tame)
{
	CBlend b;
	memset((void*)&b, 0, sizeof b);
	const u32 slot = below(m.sets.size());
	b.motionID.set(slot, below(m.sets[slot]->count));
	b.timeTotal = 1;
	b.timeCurrent = unit() * 2;
	b.blendAmount = below(3) ? unit() : 1.f;
	b.speed = 1;
	b.channel = !tame && !below(3) ? below(4) : 0;
	if (tame) return b;
	if (!below(20)) b.timeCurrent = span(4);
	if (!below(20)) b.blendAmount = (float[]){0.f, -0.5f, 1e-40f, NAN}[below(4)];
	return b;
}

// ---- the game ------------------------------------------------------------------------------
// What a callback does. The same list for both sides.
struct Deed { int what; u16 bone; Fmatrix m; float f; u64 mask; std::vector<int> list; u8 channels; };
struct Game
{
	Side* side;
	std::vector<Deed> deeds;
	std::vector<u32> log;
	u32 next = 0, depth = 0;
	bool rigid;
	void put(const Fmatrix& m) { for (int i = 0; i < 16; ++i) { const float f = ((const float*)&m)[i]; log.push_back(f != f ? 0x7FC00000 : *(const u32*)&f); } }
};
static void on_bone(CBoneInstance* P)
{
	Game& g = *(Game*)P->callback_param();
	CBoneInstance* const all = g.side->instances();
	const bool own = P >= all && P < all + g.side->count(); // Bone_GetAnimPos works on a copy
	g.log.push_back(own ? u32(P - all) : 1000);
	g.put(P->mTransform);
	const Deed& d = g.deeds[g.next++ % g.deeds.size()];
	CBoneInstance& other = all[d.bone];
	++g.depth;
	switch (d.what)
	{
	case 0: P->mTransform.mulB_43(d.m); break;
	case 1: P->mTransform = d.m; break;
	case 2: other.set_callback_overwrite(!other.callback_overwrite()); break;
	case 3: other.set_callback(0, other.callback() ? nullptr : on_bone, &g, other.callback_overwrite()); break;
	case 4: g.side->show(d.mask); break;
	case 5: other.mTransform = d.m; break;
	case 6: P->mTransform.c.add(d.m.c); P->mRenderTransform = d.m; break;
	case 7: if (!g.rigid) g.side->factor(d.bone % 4, d.f); break;
	case 8:
		if (!g.rigid)
		{
			std::vector<CBlend*> list;
			for (int i : d.list) list.push_back(g.side->pool() + i);
			g.side->play(d.bone, list);
		}
		break;
	case 9: if (g.depth < 3) { Fmatrix m = d.m; g.side->branch(d.bone, &m); } break;
	case 10: if (g.depth < 3) { Fmatrix m; g.side->one(d.bone, d.channels, d.mask & 1, m); g.put(m); } break;
	case 11: if (!g.rigid) g.side->pool()[d.bone % 32].timeCurrent = d.f; break;
	}
	--g.depth;
}

// ---- comparing ---------------------------------------------------------------------------
static u64 g_checks, g_differ, g_calls;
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
static void compare(Game* g)
{
	const CBoneInstance *a = g[0].side->instances(), *b = g[1].side->instances();
	for (u32 i = 0; i < g[0].side->count(); ++i)
	{
		expect(same(&a[i].mTransform, &b[i].mTransform, 16), "matrix");
		expect(same(&a[i].mTransformHidden, &b[i].mTransformHidden, 16), "hidden matrix");
		expect(same(&a[i].mRenderTransform, &b[i].mRenderTransform, 16), "matrix for drawing");
		expect(!memcmp(&a[i].mRenderTransform_prev, &b[i].mRenderTransform_prev, 2 * sizeof(Fmatrix)), "matrices of the last frame");
	}
	expect(g[0].log == g[1].log, "calls of the game");
	g_calls += g[0].log.size() / 17;
	for (int s = 0; s < 2; ++s) g[s].log.clear();
}

static void one_model(u32 n)
{
	ModelData data;
	data.rigid = n % 5 == 4;
	const u32 count = below(6) ? 1 + below(24) : 57 + below(8);
	make_bones(data, count, below(2));
	std::vector<MotionSet*> sets;
	for (u32 s = 1 + below(3); s; --s)
	{
		MotionSet* set = new MotionSet{{}, 1 + below(4)};
		u32 keys[4]; // the same for all bones
		for (u32& k : keys) k = below(6) ? 2 + below(20) : 1;
		for (u32 b = 0; b < count; ++b)
		{
			set->bones.push_back(new MotionVec);
			for (u32 i = 0; i < set->count; ++i) set->bones[b]->push_back(motion(keys[i], u8(below(8)), below(4)));
		}
		sets.push_back(set), data.sets.push_back(set);
	}
	Game g[2];
	g[0].side = new_side_plain(data), g[1].side = new_side_engine(data);
	std::vector<Deed> deeds;
	const u32 wild = below(3) ? 12 : 2;
	for (u32 i = 0; i < 40; ++i)
	{
		Deed d = {int(below(wild)), u16(below(count)), place(1), unit() * 1.5f, below(2) ? ~u64(0) : u64(rnd()) << 32 | rnd(), {}, u8(below(2) ? 0xff : rnd())};
		for (u32 j = below(5); j; --j) d.list.push_back(below(32));
		deeds.push_back(d);
	}
	for (Game& x : g) x.deeds = deeds, x.rigid = data.rigid;
	const u32 calls = below(4) ? 1 + below(8) : below(2) ? 0 : 1; // one bone in so many has a callback
	const u32 most = below(4) ? 3 : 17;
	if (!data.rigid)
		for (u32 i = 0; i < 32; ++i) { const CBlend b = new_blend(data, n % 4 == 0); for (Game& x : g) x.side->pool()[i] = b; }
	for (u32 b = 0; b < count; ++b)
	{
		if (calls && !below(calls))
		{
			const bool overwrite = !below(3), only_overwrite = !below(8);
			for (Game& x : g) x.side->instances()[b].set_callback(0, only_overwrite ? nullptr : on_bone, &x, overwrite || only_overwrite);
		}
		if (data.rigid) continue;
		std::vector<int> list;
		for (u32 i = below(most); i; --i) list.push_back(below(32));
		for (Game& x : g)
		{
			std::vector<CBlend*> l;
			for (int i : list) l.push_back(x.side->pool() + i);
			x.side->play(b, l);
		}
	}
	for (u32 frame = 0; frame < 12; ++frame)
	{
		const u32 what = below(6);
		const u16 bone = u16(below(count));
		const Fmatrix parent = place(2);
		const float dt = unit() * 0.1f;
		const u64 mask = u64(rnd()) << 32 | rnd();
		const u8 channels = below(2) ? 0xff : u8(rnd());
		const bool ignore = below(2), show = !below(4), all = below(2);
		for (Game& x : g)
		{
			if (!data.rigid) for (u32 i = 0; i < 32; ++i) x.side->pool()[i].timeCurrent += dt;
			if (show) x.side->show(all ? ~u64(0) : mask);
			if (what == 0) { Fmatrix m = parent; x.side->branch(bone, &m); }
			else if (what == 1 && bone) { Fmatrix m; x.side->one(bone, channels, ignore, m); x.put(m); }
			else x.side->all();
		}
		compare(g);
		if (!below(6)) { for (Game& x : g) x.side->root(bone); }
	}
	for (Game& x : g) delete x.side;
	forget(data);
	for (MotionSet* s : sets) forget(s);
}

// ---- time ----------------------------------------------------------------------------------
static void look(CBoneInstance* P) { P->mTransform.mulB_43(*(const Fmatrix*)P->callback_param()); }
static void from_physics(CBoneInstance* P) { P->mTransform = *(const Fmatrix*)P->callback_param(); }

// A level with people: 40 skeletons of 6 kinds, 3 files with 400 motions each. Between two frames the
// caches are filled with other things: not at all, those of the core, or all.
static void speed(u32 frames, u32 seed)
{
	_mm_setcsr(0x9fc0);
	g_state = u64(seed) << 32;
	const u32 bones = 60;
	std::vector<MotionSet*> sets;
	for (u32 s = 0; s < 3; ++s)
	{
		MotionSet* set = new MotionSet{{}, 400};
		std::vector<u32> length;
		for (u32 i = 0; i < set->count; ++i) length.push_back(20 + below(80));
		for (u32 b = 0; b < bones; ++b) set->bones.push_back(new MotionVec);
		// In the order of the file
		for (u32 i = 0; i < set->count; ++i) for (u32 b = 0; b < bones; ++b) set->bones[b]->push_back(motion(length[i], below(8) ? flTKeyPresent * !below(8) : flRKeyAbsent, 0));
		sets.push_back(set);
	}
	std::vector<ModelData> kinds(6);
	for (ModelData& m : kinds) { make_bones(m, bones, false); m.rigid = false; for (auto* s : sets) m.sets.push_back(s); }
	ModelData things;
	make_bones(things, 12, false), things.rigid = true;
	const Fmatrix nod = place(0.01f);
	static const char* const names[] = {"people", "people who change what they do", "dead (physics moves the bones)", "things without motions"};
	std::vector<u8> other(96 << 20, 1);
	for (int what = 0; what < 4; ++what)
		for (size_t emptied : {size_t(0), size_t(4) << 20, other.size()})
		{
			std::vector<Side*> all[2];
			for (u32 i = 0; i < 40; ++i)
			{
				const ModelData& m = what == 3 ? things : kinds[below(6)];
				Side* const s[2] = {new_side_plain(m), new_side_engine(m)};
				for (int side = 0; side < 2; ++side) all[side].push_back(s[side]);
				if (what != 3) for (u32 j = 0; j < 8; ++j)
				{
					CBlend b = new_blend(m, true);
					b.blendAmount = 0.1f + unit();
					for (Side* x : s) x->pool()[j] = b;
				}
				for (u32 b = 0; b < m.bones.size(); ++b)
				{
					const u32 part = b < 25 ? 0 : b < 55 ? 1 : 2; // legs, body, head
					for (Side* x : s)
					{
						if (what == 2) x->instances()[b].set_callback(0, from_physics, (void*)&nod, TRUE);
						else if (what != 3 && b % 10 == 5) x->instances()[b].set_callback(0, look, (void*)&nod);
						if (what == 0 || what == 2) x->play(b, {x->pool() + part});
						if (what == 1) x->play(b, {x->pool() + part, x->pool() + part + 3});
					}
				}
			}
			double best[2] = {1e9, 1e9}, sum[2] = {};
			u32 used = 0;
			for (u32 f = 0; f < frames; ++f)
				for (int k = 0; k < 2; ++k)
				{
					const int side = (f + k) & 1;
					for (size_t i = 0; i < emptied; i += 64) used += other[i]++;
					// Moving the motions on is not part of it, but brings them into the caches.
					if (what != 3) for (Side* s : all[side]) for (u32 j = 0; j < 8; ++j) s->pool()[j].timeCurrent += 0.011f;
					const auto t = std::chrono::steady_clock::now();
					for (Side* s : all[side]) s->all();
					const double us = std::chrono::duration<double, std::micro>(std::chrono::steady_clock::now() - t).count() / 40;
					best[side] = std::min(best[side], us);
					sum[side] += us;
				}
			static u32 kept; kept += used;
			printf("%-32s %-24s C++ %6.2f us, Rust %6.2f us a model (best %.2f, %.2f)\n", names[what], !emptied ? "caches full" : emptied < other.size() ? "caches of the core empty" : "caches empty",
			       sum[0] / frames, sum[1] / frames, best[0], best[1]);
			for (auto& l : all) for (Side* s : l) delete s;
		}
}

// ---- two threads ---------------------------------------------------------------------------
// One calculates the bones while the other starts and stops motions, as in the game. The matrices are
// then those of some moment and cannot be compared, but nothing may be read that is not there, and all
// have to be sensible numbers.
static bool two_threads(u32 frames, u32 seed)
{
	_mm_setcsr(0x9fc0);
	g_state = u64(seed) << 32;
	ModelData data;
	data.rigid = false;
	make_bones(data, 60, false);
	MotionSet* set = new MotionSet{{}, 1};
	for (u32 b = 0; b < 60; ++b) set->bones.push_back(new MotionVec{motion(20, 0, 0)});
	data.sets.push_back(set);
	std::unique_ptr<Side> s(new_side_engine(data));
	for (u32 j = 0; j < 32; ++j)
	{
		CBlend b = new_blend(data, true);
		b.motionID.slot = 0, b.motionID.idx = 0, b.channel = 0, b.blendAmount = 1;
		s->pool()[j] = b;
		s->pool()[j].timeCurrent = 0.3f;
	}
	const auto look_at = [&](std::vector<Fmatrix>& to) { to.clear(); for (u32 b = 0; b < 60; ++b) to.push_back(s->instances()[b].mTransform); };
	std::atomic<bool> stop{false};
	std::atomic<u64> changes{0};
	std::thread other([&]
	{
		u32 x = seed * 2 + 1;
		while (!stop)
		{
			x = x * 1664525 + 1013904223;
			const u16 bone = u16((x >> 8) % 60);
			CBlend* const b = s->pool() + (x >> 20) % 32;
			s->change(bone, b, x >> 31);
			++changes;
		}
	});
	bool ok = true;
	std::vector<Fmatrix> now;
	for (u32 f = 0; f < frames && ok; ++f)
	{
		s->all();
		look_at(now);
		for (const Fmatrix& m : now)
			for (int i = 0; i < 16; ++i) ok &= std::isfinite((&m._11)[i]) && fabsf((&m._11)[i]) < 1e6f;
	}
	stop = true;
	other.join();
	printf("two threads: %u frames, %llu motions started or stopped meanwhile: %s\n", frames, (unsigned long long)changes, ok ? "fine" : "BROKEN");
	forget(data);
	forget(set);
	return ok && changes > frames;
}

// The other thread hides and shows bones, once in every calculation. A bone that is hidden right between the
// look at the mask and the writing of its matrix stays as large as it was until it is hidden again: the C++ can do
// that too, in about 1 of 30,000 frames, the Rust never. Counts how often it happens.
static bool hiding(u32 frames, u32 seed)
{
	_mm_setcsr(0x9fc0);
	g_state = u64(seed) << 32;
	ModelData data;
	data.rigid = false;
	make_bones(data, 60, false);
	MotionSet* set = new MotionSet{{}, 1};
	for (u32 b = 0; b < 60; ++b) set->bones.push_back(new MotionVec{motion(20, 0, 0)});
	data.sets.push_back(set);
	std::unique_ptr<Side> s(new_side_engine(data));
	CBlend b = new_blend(data, true);
	b.motionID.slot = 0, b.motionID.idx = 0, b.channel = 0, b.blendAmount = 1, b.timeCurrent = 0.3f;
	s->pool()[0] = b;
	for (u16 i = 0; i < 60; ++i) s->change(i, s->pool(), true);
	std::atomic<u32> round{0}, done{0};
	std::thread other([&]
	{
		u32 x = seed * 2 + 1;
		for (u32 f = 1; f <= frames; ++f)
		{
			while (round.load(std::memory_order_acquire) != f) _mm_pause();
			x = x * 1664525 + 1013904223;
			for (u32 wait = (x >> 12) % 600; wait--;) _mm_pause();
			s->hide((x >> 30 ? ~(u64(1) << (x >> 8) % 60) : u64(x) * 0x9E3779B97F4A7C15) | 1); // one bone, or half of them
			done.store(f, std::memory_order_release);
		}
	});
	u64 stay = 0;
	for (u32 f = 1; f <= frames; ++f)
	{
		round.store(f, std::memory_order_release);
		s->all();
		while (done.load(std::memory_order_acquire) != f) _mm_pause();
		for (u32 i = 0; i < 60; ++i)
		{
			const Fmatrix& m = s->instances()[i].mTransform;
			stay += !(s->visible() >> i & 1) && (m._11 || m._12 || m._13);
		}
		s->hide(~u64(0));
	}
	other.join();
	printf("hiding: %u frames, in %llu a bone stayed although it was hidden meanwhile\n", frames, (unsigned long long)stay);
	forget(data);
	forget(set);
	return !stay;
}

// The other thread gives bones a callback and takes it away again, also one that makes the matrix itself. This one
// leaves the matrix as it is and the motions stand still, so every bone has to stay where it was at first.
static bool callbacks(u32 frames, u32 seed)
{
	_mm_setcsr(0x9fc0);
	g_state = u64(seed) << 32;
	ModelData data;
	data.rigid = false;
	make_bones(data, 60, false);
	MotionSet* set = new MotionSet{{}, 1};
	for (u32 b = 0; b < 60; ++b) set->bones.push_back(new MotionVec{motion(20, 0, 0)});
	data.sets.push_back(set);
	std::unique_ptr<Side> s(new_side_engine(data));
	CBlend b = new_blend(data, true);
	b.motionID.slot = 0, b.motionID.idx = 0, b.channel = 0, b.blendAmount = 1, b.timeCurrent = 0.3f;
	s->pool()[0] = b;
	for (u16 i = 0; i < 60; ++i) s->change(i, s->pool(), true);
	s->all();
	std::vector<Fmatrix> first;
	for (u32 i = 0; i < 60; ++i) first.push_back(s->instances()[i].mTransform);
	std::atomic<bool> stop{false};
	static std::atomic<u64> calls;
	calls = 0;
	std::thread other([&]
	{
		u32 x = seed * 2 + 1;
		while (!stop)
		{
			x = x * 1664525 + 1013904223;
			s->instances()[(x >> 8) % 60].set_callback(0, x >> 31 ? +[](CBoneInstance*) { ++calls; } : nullptr, nullptr, x >> 30 & 1);
			for (u32 wait = (x >> 16) % 50; wait--;) _mm_pause();
		}
	});
	u64 wrong = 0;
	for (u32 f = 0; f < frames; ++f)
	{
		s->all();
		for (u32 i = 0; i < 60; ++i) wrong += !!memcmp(&first[i], &s->instances()[i].mTransform, sizeof(Fmatrix));
	}
	stop = true;
	other.join();
	printf("callbacks: %u frames, %llu calls, %llu bones in a wrong place\n", frames, (unsigned long long)calls, (unsigned long long)wrong);
	forget(data);
	forget(set);
	return !wrong && calls > frames;
}

int main(int argc, char** argv)
{
	const u32 models = argc > 1 ? atoi(argv[1]) : 2000, seed = argc > 2 ? atoi(argv[2]) : 1;
	const std::string what = argc > 3 ? argv[3] : "";
	Fidentity.identity();
	if (what == "speed") { speed(models, seed); return 0; }
	if (what == "threads") return !two_threads(models, seed);
	if (what == "hiding") return !hiding(models, seed);
	if (what == "callbacks") return !callbacks(models, seed);
	for (u32 n = 0; n < models; ++n)
	{
		g_state = (u64(seed) << 32) + n;
		_mm_setcsr(n & 1 ? 0x9fc0 : 0x1f80); // half of them with denormals as zero, as in the engine
		one_model(n);
	}
	printf("%llu comparisons, %llu differ; %llu calls of the game\n", (unsigned long long)g_checks, (unsigned long long)g_differ, (unsigned long long)g_calls);
	return g_differ || !g_calls;
}
