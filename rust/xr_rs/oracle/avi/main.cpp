// Makes AVI files at random, watches each with the engine's old C++ and with Rust, and compares the pictures and
// everything that the codec was asked.
//     ./rig <films> <first seed>
#include "stdafx.h"
#include "tntQAVI.h"
#include "../common/game_files.h"

struct Avi;
extern "C"
{
	Avi* xr_rs_avi_open(const char* path, void (*log)(const char*));
	void xr_rs_avi_free(Avi*);
	void xr_rs_avi_size(const Avi*, u32* width, u32* height);
	bool xr_rs_avi_is_due(Avi*, u32 clock);
	const u32* xr_rs_avi_picture(Avi*, u32 clock);
}

RigFiles FS;
RigDevice RDEVICE;
static uint64_t state;
static u32 pick(u32 n) { state = state * 6364136223846793005ull + 1442695040888963407ull; return u32((state >> 33) % n); }
static bool chance(u32 percent) { return pick(100) < percent; }

// ---- Windows ----
static std::string notes;
template <class... A> static void note(const char* how, A... a) { char s[300]; snprintf(s, sizeof s, how, a...); notes += s; notes += '\n'; }
static u32 sum_of(const void* p, size_t n) { u32 s = 2166136261u; for (size_t i = 0; i < n; ++i) s = (s ^ ((const u8*)p)[i]) * 16777619; return s; }

HMMIO mmioOpen(char* name, void*, u32) { return FS.exist(name) ? new RigFile{&FS.all.at(name), 0} : nullptr; }
u32 mmioClose(HMMIO f, u32) { delete f; return 0; }
LONG mmioRead(HMMIO f, HPSTR to, LONG n)
{
	const size_t left = f->data->size() - std::min(f->at, f->data->size()), got = std::min(left, size_t(u32(n)));
	memcpy(to, f->data->data() + std::min(f->at, f->data->size()), got);
	f->at += got;
	return LONG(got);
}
LONG mmioSeek(HMMIO f, LONG to, int) { f->at = u32(to); return to; }
MMRESULT mmioDescend(HMMIO f, MMCKINFO* c, const MMCKINFO*, u32 how)
{
	const FOURCC list = how == MMIO_FINDRIFF ? mmioFOURCC('R', 'I', 'F', 'F') : how == MMIO_FINDLIST ? mmioFOURCC('L', 'I', 'S', 'T') : 0;
	const FOURCC wanted = list ? c->fccType : c->ckid ? c->ckid : c->fccType;
	for (;;)
	{
		u32 head[3] = {};
		if (mmioRead(f, (char*)head, 8) != 8) return 265;
		c->ckid = head[0], c->cksize = head[1], c->dwDataOffset = u32(f->at);
		if (head[0] == mmioFOURCC('R', 'I', 'F', 'F') || head[0] == mmioFOURCC('L', 'I', 'S', 'T')) { if (mmioRead(f, (char*)&c->fccType, 4) != 4) return 265; }
		else c->fccType = 0;
		if (list ? head[0] == list && c->fccType == wanted : head[0] == wanted) return 0;
		f->at = size_t(c->dwDataOffset) + c->cksize + (c->cksize & 1);
	}
}
MMRESULT mmioAscend(HMMIO f, MMCKINFO* c, u32) { f->at = size_t(c->dwDataOffset) + c->cksize + (c->cksize & 1); return 0; }

static bool no_film, no_info, no_codec, no_begin;
static std::map<const Bytes*, AVIFILEINFO> infos;
extern "C"
{
	void AVIFileInit() {}
	int AVIFileOpenA(PAVIFILE* f, const char* name, u32 how, const void*) { note("film %s %u", name, how); if (no_film) return -1; *f = &FS.all.at(name); return 0; }
	int AVIFileInfoA(PAVIFILE f, AVIFILEINFO* i, LONG size) { if (no_info) return -1; if (size != 108) note("size %d", size); *i = infos.at(f); return 0; }
	u32 AVIFileRelease(PAVIFILE) { note("film goes"); return 0; }
	static int codecs;
	HIC ICLocate(DWORD kind, DWORD name, BITMAPINFOHEADER* from, BITMAPINFOHEADER* to, WORD how)
	{
		note("codec %08x %u %u, %08x, %08x", kind, name, how, sum_of(from, 40), sum_of(to, 40));
		if (no_codec) return nullptr;
		++codecs;
		return new u32(0x1000 + to->biWidth * to->biHeight);
	}
	LRESULT ICSendMessage(HIC, u32 what, uintptr_t a, uintptr_t b)
	{
		if (what == 0x400c) return note("begins %08x %08x", sum_of((void*)a, 40), sum_of((void*)b, 40)), no_begin ? -1 : 0;
		if (what != 0x400e || a || b) note("another message");
		return 0;
	}
	DWORD ICDecompress(HIC c, DWORD flags, BITMAPINFOHEADER* from, void* data, BITMAPINFOHEADER* to, void* out)
	{
		const u32 sum = sum_of(data, from->biSizeImage), n = *(u32*)c - 0x1000;
		note("%08x, %u bytes %08x, %08x %08x", flags, from->biSizeImage, sum, sum_of(from, 40), sum_of(to, 40));
		// The picture depends on the one before.
		for (u32 i = 0; i < n; ++i) ((u32*)out)[i] = (flags & ICDECOMPRESS_NOTKEYFRAME ? ((u32*)out)[i] * 31 : 0) + sum * (i + 1);
		return sum % 11 ? ICERR_OK : ICERR_DONTDRAW;
	}
	LRESULT ICClose(HIC c) { delete (u32*)c; --codecs; return 0; }
}

// ---- files ----
static void number(Bytes& b, u32 n) { for (int i = 0; i < 4; ++i) b.push_back(u8(n >> 8 * i)); }
static void word(Bytes& b, const char* w) { b.insert(b.end(), w, w + 4); }
static Bytes noise(u32 n) { Bytes b(n); for (u8& c : b) c = u8(pick(256)); return b; }
static void part(Bytes& to, const char* name, const Bytes& what, const char* list = nullptr)
{
	word(to, name), number(to, u32(what.size()) + (list ? 4 : 0));
	if (list) word(to, list);
	to.insert(to.end(), what.begin(), what.end());
	if (what.size() & 1) to.push_back(0);
}
static void other(Bytes& to, u32 percent)
{
	while (chance(percent)) { if (chance(50)) part(to, "JUNK", noise(pick(30))); else { Bytes in; part(in, "ISFT", noise(pick(20))); part(to, "LIST", in, "INFO"); } }
}
struct Shape { u32 width, height, count, scale, rate, keys; };
static Bytes film(const Shape& s, bool odd)
{
	Bytes header, stream, h(56), f(40), movi, index;
	memcpy(&h[0], "vidsXVID", 8);
	BITMAPINFOHEADER b = {40, int(s.width), int(s.height), 1, 24, pick(1000), pick(1000), 0, 0, 0, 0};
	memcpy(&f[0], &b, 40);
	other(stream, 20), part(stream, "strh", h), other(stream, 20);
	if (chance(20)) f.resize(41);
	part(stream, "strf", f), other(stream, 30);
	part(header, "avih", noise(56)), other(header, 20), part(header, "LIST", stream, "strl"), other(header, 20);
	for (u32 i = 0; i < s.count; ++i)
	{
		word(index, "00dc"), number(index, (i == 0 || pick(s.keys) == 0 ? 0x10 : 0) | pick(2) | (odd && chance(3) ? 0x20 : 0)), number(index, u32(movi.size()) + 4);
		const Bytes data = noise(1 + pick(60));
		number(index, u32(data.size()));
		part(movi, "00dc", data);
	}
	if (chance(20)) movi.push_back(0);
	Bytes all, file;
	other(all, 10), part(all, "LIST", header, "hdrl"), other(all, 20), part(all, "LIST", movi, "movi"), other(all, 20), part(all, "idx1", index), other(all, 20);
	other(file, 5), part(file, "RIFF", all, "AVI ");
	if (odd)
	{
		const char* const names[] = {"RIFF", "AVI ", "LIST", "hdrl", "strl", "strh", "strf", "movi", "idx1"};
		if (chance(60)) { const char* n = names[pick(9)]; const auto at = std::search(file.begin(), file.end(), n, n + 4); if (at != file.end()) *at = 'x'; }
		else file.resize(pick(u32(file.size())));
	}
	return file;
}

static u32 films, moments, seen, refused;
static const char* watch()
{
	const char *fault = "", *const name = "a.avi", *const alpha_name = "a.avi_alpha";
	const bool has_alpha = FS.exist(alpha_name);
	notes.clear();
	{ char path[260]; strcpy(path, name); CAviPlayerCustom gone; try { gone.Load(path); } catch (int) {} }
	const std::string before = notes;
	auto& files = rust_files();
	files.clear();
	for (auto& f : FS.all) files[f.first].assign(f.second.begin(), f.second.end());
	bool good = true;
	if (has_alpha) { Avi* const alpha = xr_rs_avi_open(alpha_name, [](const char*) {}); good = alpha; xr_rs_avi_free(alpha); }
	notes.clear();
	static std::string said;
	said.clear();
	Avi* now = xr_rs_avi_open(name, [](const char* text) { said = text; });
	fault = said.c_str();
	const std::string now_notes = notes;
	struct Free { Avi* a; ~Free() { xr_rs_avi_free(a); } } free{now};
	CAviPlayerCustom old;
	bool loaded = false;
	char path[260];
	strcpy(path, name);
	try { loaded = old.Load(path); } catch (int) {}
	if (!good) return ++refused, nullptr; // the C++ went on with half a film and read from nowhere
	if (loaded != !!now) return loaded ? fault : "only Rust opens it";
	if (!now) return ++refused, nullptr;
	if (before != now_notes) return "opening it";
	++films;
	u32 w, h;
	xr_rs_avi_size(now, &w, &h);
	if (w != old.m_dwWidth || h != old.m_dwHeight) return "size";
	RDEVICE.dwTimeContinual = 1 + pick(100000);
	for (u32 i = 0; i < 60; ++i)
	{
		RDEVICE.dwTimeContinual += chance(80) ? pick(60) : pick(chance(95) ? 5000 : 1 << 30);
		++moments;
		const u32 clock = RDEVICE.dwTimeContinual;
		const bool a = old.NeedUpdate(), b = xr_rs_avi_is_due(now, clock);
		if (a != b) return "whether a picture is due";
		if (!a && chance(50)) continue;
		notes.clear();
		BYTE* shown;
		if (!!old.GetFrame(&shown) != a) return "the C++ itself";
		const std::string asked = notes;
		notes.clear();
		const u32* const picture = xr_rs_avi_picture(now, clock);
		if (asked != notes) { static std::string s; s = "what is unpacked at " + std::to_string(clock) + ":\n" + asked + "Rust:\n" + notes; return s.c_str(); }
		if (memcmp(shown, picture, w * h * 4)) return "the picture";
		seen += a;
	}
	return nullptr;
}

int main(int, char** a)
{
	const u32 all = u32(atoi(a[1])), first = u32(atoi(a[2]));
	u32 different = 0;
	for (u32 seed = first; seed < first + all; ++seed)
	{
		state = seed * 0x9e3779b97f4a7c15ull;
		pick(2);
		Shape s = {1 + pick(16), 1 + pick(16), 1 + pick(60), 1 + pick(3000), 1 + pick(60000), 1 + pick(20)};
		FS.all.clear(), infos.clear();
		no_film = chance(2), no_info = chance(2), no_codec = chance(2), no_begin = chance(2);
		auto add = [&](const char* name) { Bytes& f = FS.all[name]; f = film(s, chance(15)); infos[&f] = {1, 2, 3, 1, 5, s.width, s.height, s.scale, s.rate, s.count - (chance(20) ? pick(s.count) : 0), 9, "x"}; };
		add("a.avi");
		if (chance(40))
		{
			if (chance(30)) s.count = 1 + pick(60), s.rate = 1 + pick(60000);
			if (chance(5)) ++s.width;
			add("a.avi_alpha");
		}
		if (const char* bad = watch()) ++different, printf("DIFFERENT: seed %u: %s\n", seed, bad);
		if (codecs) printf("DIFFERENT: seed %u: %d codecs are left\n", seed, codecs), codecs = 0, ++different;
	}
	printf("%u films, %u moments, %u new pictures, %u that both refuse, %u DIFFERENT\n", films, moments, seen, refused, different);
	return different != 0;
}
