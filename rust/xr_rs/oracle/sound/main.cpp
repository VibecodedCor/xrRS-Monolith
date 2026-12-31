// Runs the engine's own reverb environment code on generated input and writes every input with
// its result, for tests/sound_oracle.rs to repeat in Rust.
//
//     oracle <output> <seed> <library cases> <blend cases> [real sEnvironment.xr ...]
//
// Records (little-endian, floats as raw bits; ENV is the 25 numbers in the order of `fields`):
//   'D' ENV ENV                         after the constructor, after set_identity
//   'L' kind size bytes ok              kind 0 valid, 1 damaged, 2 a real file; ok = 0: the C++ crashed
//       [count {version len name ENV}]  only if ok
//       [queries {len name index}]
//   'B' alias f THIS A B RESULT         lerp; alias = 1: called as this->lerp(*this, B, f)
//   'E'                                 end
#include "stdafx.h"
#include "SoundRender.h"
#include "SoundRender_Environment.h"

TestFS FS;
typedef CSoundRender_Environment Env;

static u64 S;
static u32 rnd() { S ^= S << 13; S ^= S >> 7; S ^= S << 17; return u32(S >> 16); }
static u32 below(u32 n) { return rnd() % n; }
static float unit() { return float(rnd() & 0xffffff) / 16777216.f; }

static FILE* out;
static void w(const void* p, size_t n) { if (n && fwrite(p, 1, n, out) != n) { puts("write failed"); exit(1); } }
static void w32(u32 v) { w(&v, 4); }

static void* fields(Env& e, int i)
{
	void* f[25] = {
		&e.Environment, &e.Room, &e.RoomHF, &e.RoomLF, &e.RoomRolloffFactor, &e.DecayTime, &e.DecayHFRatio,
		&e.DecayLFRatio, &e.DecayHFLimit, &e.Reflections, &e.ReflectionsDelay, &e.ReflectionsPan[0], &e.EchoTime,
		&e.EchoDepth, &e.ReverbPan[0], &e.Reverb, &e.ReverbDelay, &e.EnvironmentSize, &e.EnvironmentDiffusion,
		&e.AirAbsorptionHF, &e.ModulationTime, &e.ModulationDepth, &e.Density, &e.HFReference, &e.LFReference };
	return f[i];
}
static void wenv(Env& e) { for (int i = 0; i < 25; i++) w(fields(e, i), 4); }

static float value()
{
	static const u32 special[] = { 0, 0x80000000, 0x7f800000, 0xff800000, 0x7fc00000, 0xffc00000, 0x7f7fffff, 1,
		0x807fffff, 0x3f800000, 0x404a3d71, 0x3dcccccd, 0x3e99999a, 0x3f645a1d, 0x469c4000, 0x7fa00001 };
	u32 b; float f;
	switch (below(8))
	{
	case 0: b = rnd(); memcpy(&f, &b, 4); return f;           // any bits
	case 1: b = special[below(16)]; memcpy(&f, &b, 4); return f;
	case 2: return -10000.f * unit();                         // millibels
	case 3: return float(int(below(12000)) - 10000);
	case 4: return 25.f * unit();
	case 5: return 21000.f * unit();
	default: return 1.2f * unit();
	}
}
static void randomize(Env& e)
{
	for (int i = 0; i < 25; i++)
	{
		float v = value();
		if (i == 8) { int n = int(below(5)) - 1; memcpy(fields(e, i), &n, 4); }
		else memcpy(fields(e, i), &v, 4);
	}
}

// a structured exception (reading outside memory) counts as "the C++ crashed"
static bool load(SoundEnvironment_LIB& lib)
{
	__try { lib.Load("test"); return true; }
	__except (EXCEPTION_EXECUTE_HANDLER) { return false; }
}

static void run_library(const std::vector<u8>& file, u32 kind)
{
	// zeros after the file, so that reading a bit too far has a repeatable result
	std::vector<u8> mem(file); mem.resize(file.size() + 65536, 0);
	FS.data = mem.data(); FS.size = int(file.size());
	w("L", 1); w32(kind); w32(u32(file.size())); w(file.data(), file.size());
	SoundEnvironment_LIB& lib = *new SoundEnvironment_LIB;
	bool ok = load(lib);
	w32(ok);
	if (!ok) return;
	w32(u32(lib.Library().size()));
	for (Env* e : lib.Library()) { w32(e->version); w32(e->name.size()); w(*e->name, e->name.size()); wenv(*e); }
	u32 q = 4; w32(q);
	for (u32 i = 0; i < q; i++)
	{
		std::string n = "no such name";
		if (i && lib.Library().size()) n = *lib.Library()[below(u32(lib.Library().size()))]->name;
		for (char& c : n) { if (c & 0x80) c = '?'; else if (isalpha((u8)c) && below(2)) c ^= 32; }
		w32(u32(n.size())); w(n.data(), n.size()); w32(u32(lib.GetID(n.c_str())));
	}
	lib.Unload();
	delete &lib;
}

// clears `damage` if the file was left valid
static std::vector<u8> make_library(bool& damage)
{
	IWriter F;
	std::vector<size_t> heads;
	bool packed = false;
	u32 n = below(8);
	std::vector<u32> ids;
	for (u32 i = 0; i < n; i++) ids.push_back(i);
	if (n > 1 && below(4) == 0) std::swap(ids[below(n)], ids[below(n)]);   // out of order
	if (n > 1 && below(8) == 0) ids[below(n)] = below(n);                  // double and missing ids
	for (u32 id : ids)
	{
		static const u32 versions[] = { 4, 4, 5, 5, 3, 0, 6, 0xffffffff };
		IWriter C;
		u32 version = versions[below(8)];
		C.w_u32(version);
		for (u32 k = below(12); k; k--) { u8 c = below(16) ? u8(32 + below(95)) : u8(128 + below(128)); C.w(&c, 1); }
		u8 z = 0; C.w(&z, 1);
		for (int k = 0; k < 12; k++) C.w_float(value());
		C.w_u32(rnd());
		if (version == 5)
		{
			for (int k = 0; k < 3; k++) C.w_float(value());
			C.w_u32(below(3));
			for (int k = 0; k < 9; k++) C.w_float(value());
		}
		for (u32 k = below(4) ? 0 : below(9); k; k--) C.w(&z, 1);          // unread bytes
		if (below(40) == 0) C.d.clear();                                   // empty chunk
		heads.push_back(F.d.size());
		if (C.d.size() && below(4) == 0)
		{
			u8* p = 0; unsigned pn = 0;
			_compressLZ(&p, &pn, C.d.data(), u32(C.d.size()));
			F.open_chunk(id | CFS_CompressMark); F.w(p, pn); F.close_chunk();
			free(p); packed = true;
		}
		else { F.open_chunk(id); F.w(C.d.data(), u32(C.d.size())); F.close_chunk(); }
	}
	// Files with a compressed chunk are not damaged: the C++ unpacker can then free the same memory
	// twice (it returns its previous buffer when the stated size is 0), which ends the test program.
	damage = damage && F.d.size() && !packed;
	if (damage)
	{
		u32 mode = below(3);
		if (mode == 0) F.d.resize(below(u32(F.d.size())));                 // cut short
		else if (mode == 1)                                                // wrong chunk size
		{
			u32 v = below(u32(F.d.size()) * 2);
			memcpy(&F.d[heads[below(u32(heads.size()))] + 4], &v, 4);
		}
		else                                                               // changed bytes, not in the headers
			for (int k = 0; k < 4; k++)
			{
				size_t at = below(u32(F.d.size())); bool head = false;
				for (size_t h : heads) head |= at >= h && at < h + 8;
				if (!head) F.d[at] = u8(rnd());
			}
	}
	return F.d;
}

int main(int argc, char** argv)
{
	if (argc < 5) { puts("usage: oracle <output> <seed> <library cases> <blend cases> [real files]"); return 2; }
	out = fopen(argv[1], "wb");
	if (!out) { puts("cannot write output"); return 1; }
	S = strtoull(argv[2], 0, 10) * 0x9E3779B97F4A7C15ull + 1;

	Env* d = xr_new<Env>();
	w("D", 1); wenv(*d); d->set_identity(); wenv(*d);

	for (int i = 5; i < argc; i++)
	{
		FILE* f = fopen(argv[i], "rb");
		if (!f) { printf("cannot open %s\n", argv[i]); return 1; }
		std::vector<u8> b; int c; while ((c = fgetc(f)) != EOF) b.push_back(u8(c));
		fclose(f); run_library(b, 2);
	}
	for (int n = atoi(argv[3]); n; n--) 
	{
		bool damage = below(4) == 0;
		std::vector<u8> file = make_library(damage);
		run_library(file, damage);
	}

	Env &t = *xr_new<Env>(), &a = *xr_new<Env>(), &b = *xr_new<Env>();
	for (int n = atoi(argv[4]); n; n--)
	{
		randomize(t); randomize(a); randomize(b);
		if (below(2)) { a.clamp(); b.clamp(); t.clamp(); }
		static const float fs[] = { 0.f, 1.f, 0.5f, -0.f };
		float f = below(8) == 0 ? value() : below(16) == 0 ? fs[below(4)] : unit();
		u32 alias = below(2);
		w("B", 1); w32(alias); w(&f, 4); wenv(t); wenv(a); wenv(b);
		if (alias) t.lerp(t, b, f); else t.lerp(a, b, f);
		wenv(t);
	}
	w("E", 1);
	if (fclose(out)) { puts("write failed"); return 1; }
	return 0;
}
