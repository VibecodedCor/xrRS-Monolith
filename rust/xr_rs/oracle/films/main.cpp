// Makes films at random, watches each with the engine's old C++ and with Rust, and compares what is seen.
//     ./rig <films> <first seed>          films of the encoder, with every setting, and films of nonsense
//     ./rig speed <width> <height>        how long both take for a film
#include "stdafx.h"
#include "xrtheora_surface.h"
#include <theora/theoraenc.h>
#include <chrono>
#include <functional>
#include "../common/game_files.h"

struct Film;
extern "C"
{
	Film* xr_rs_film_open(const char* path, const char** fault);
	void xr_rs_film_free(Film*);
	void xr_rs_film_size(const Film*, u32* width, u32* height);
	void xr_rs_film_play(Film*, bool looped, u32 clock);
	void xr_rs_film_stop(Film*);
	bool xr_rs_film_plays(const Film*);
	bool xr_rs_film_update(Film*, u32 clock);
	void xr_rs_film_picture(const Film*, u32* to, u32 columns, u32 rows);
}

extern "C" void* __wrap_malloc(size_t n) { return calloc(1, n); }
RigMemory Memory;
RigFiles FS;
static RigRender render;
RigDevice Device = {&render};

static uint64_t state;
static u32 pick(u32 n)
{
	state = state * 6364136223846793005ull + 1442695040888963407ull;
	return u32((state >> 33) % n);
}
static bool chance(u32 percent) { return pick(100) < percent; }

typedef std::vector<u8> Bytes;
struct Bits
{
	Bytes out;
	u32 used = 0;
	void put(u32 n, u32 size)
	{
		while (size--)
		{
			if (!(used & 7)) out.push_back(0);
			out.back() |= (n >> size & 1) << (7 - (used++ & 7));
		}
	}
};
static u32 needed(u32 most) { u32 n = 0; while (most >> n) ++n; return n; }

static Bytes start(int kind)
{
	Bytes b = {u8(0x80 | kind)};
	for (char c : std::string("theora")) b.push_back(u8(c));
	return b;
}
static Bytes with(Bytes head, const Bits& rest) { head.insert(head.end(), rest.out.begin(), rest.out.end()); return head; }

// ---- headers that no encoder writes ----
struct Shape { u32 width, height, num, den, format, right, below; }; // not all of the picture is seen
static Bytes odd_info(const Shape& s)
{
	Bits b;
	b.put(3, 8), b.put(2, 8), b.put(pick(2), 8);
	b.put(s.width / 16, 16), b.put(s.height / 16, 16);
	const u32 more = chance(6) ? 16 * pick(3) : 0; // seen beyond the edge, which both refuse
	b.put(s.width - s.right + more, 24), b.put(s.height - s.below + (chance(50) ? more : 0), 24), b.put(0, 8), b.put(0, 8);
	b.put(s.num, 32), b.put(s.den, 32);
	b.put(1, 24), b.put(1, 24), b.put(0, 8), b.put(0, 24), b.put(pick(64), 6), b.put(6, 5), b.put(s.format, 2), b.put(0, 3);
	return with(start(0), b);
}
static void odd_tree(Bits& b, u32 leaves, u32 depth)
{
	if (leaves <= 1 || depth > 30)
	{
		b.put(1, 1), b.put(chance(20) ? 7 + pick(25) : pick(32), 5);
		return;
	}
	b.put(0, 1);
	const u32 left = chance(50) ? 1 : 1 + pick(leaves - 1);
	const bool turned = chance(50);
	odd_tree(b, turned ? leaves - left : left, depth + 1);
	odd_tree(b, turned ? left : leaves - left, depth + 1);
}
static Bytes odd_setup()
{
	Bits b;
	const u32 size = pick(8);
	b.put(size, 3);
	for (u32 i = 0; i < 64 && size; ++i) b.put(pick(1 << size), size);
	for (u32 k = 0; k < 2; ++k)
	{
		const u32 wide = 1 + pick(16);
		b.put(wide - 1, 4);
		for (u32 i = 0; i < 64; ++i) b.put(pick(1u << wide), wide);
	}
	const u32 bases = 1 + pick(chance(50) ? 4 : 40);
	b.put(bases - 1, 9);
	for (u32 i = 0; i < bases * 64; ++i) b.put(pick(256), 8);
	const u32 wide = needed(bases - 1);
	for (u32 kind = 0; kind < 6; ++kind)
	{
		if (kind)
		{
			const bool fresh = chance(50);
			b.put(fresh, 1);
			if (!fresh) { if (kind >= 3) b.put(pick(2), 1); continue; }
		}
		b.put(pick(bases), wide);
		for (u32 q = 0; q < 63;)
		{
			const u32 more = chance(50) ? 62 - q : pick(63 - q);
			b.put(more, needed(62 - q));
			q += more + 1;
			b.put(pick(bases), wide);
		}
	}
	for (u32 i = 0; i < 80; ++i) odd_tree(b, chance(3) ? 1 : 32, 0);
	return with(start(2), b);
}

// A picture of which much makes sense, and then nothing does
static Bytes odd_picture(bool is_key)
{
	Bits b;
	b.put(0, 1), b.put(!is_key, 1), b.put(pick(64), 6);
	for (u32 i = 0; i < 2; ++i)
	{
		const bool more = chance(50);
		b.put(more, 1);
		if (!more) break;
		b.put(pick(64), 6);
	}
	if (is_key) b.put(chance(3) ? pick(8) : 0, 3);
	const u32 kind = pick(4);
	for (u32 n = chance(80) ? pick(400) : pick(6000); n; --n)
		b.put(kind == 0 ? pick(256) : kind == 1 ? pick(256) & pick(256) : kind == 2 ? pick(256) | pick(256) : chance(10) ? 0 : pick(256), 8);
	return b.out;
}

// ---- films ----
static Bytes copy(const ogg_packet& p) { return Bytes(p.packet, p.packet + p.bytes); }

struct Painter // something that moves, over something that does not
{
	Shape s;
	u32 noise, bw, bh, kind;
	std::vector<Bytes> planes;
	int x = 0, y = 0, dx, dy;
	Painter(const Shape& s) : s(s), noise(chance(50) ? 0 : pick(60)), bw(8 + pick(40)), bh(8 + pick(40)), kind(pick(3)), dx(int(pick(13)) - 6), dy(int(pick(13)) - 6)
	{
		for (int p = 0; p < 3; ++p)
		{
			planes.emplace_back(width(p) * height(p));
			for (u32 i = 0; i < planes[p].size(); ++i) planes[p][i] = u8(kind == 0 ? pick(256) : kind == 1 ? i * 3 / 2 % 251 : 128 + 60 * sin(i * 0.01 * (p + 1)));
		}
	}
	u32 width(int p) const { return s.width >> (p && !(s.format & 1)); }
	u32 height(int p) const { return s.height >> (p && !(s.format & 2)); }
	void next()
	{
		x += dx, y += dy;
		if (chance(20)) dx = int(pick(13)) - 6, dy = int(pick(13)) - 6;
		for (int p = 0; p < 3; ++p)
			for (u32 h = 0; h < bh; ++h)
				for (u32 w = 0; w < bw; ++w)
				{
					const u32 at = (u32(y + int(h)) % height(p)) * width(p) + u32(x + int(w)) % width(p);
					if (noise && pick(100) < noise) planes[p][at] = u8(pick(256));
					else planes[p][at] = u8((w * 7 ^ h * 5) + p * 50);
				}
	}
	void show(th_ycbcr_buffer to)
	{
		for (int p = 0; p < 3; ++p) to[p] = {int(width(p)), int(height(p)), int(width(p)), planes[p].data()};
	}
};

static std::vector<Bytes> encode(const Shape& s, u32 pictures)
{
	th_info info;
	th_info_init(&info);
	info.frame_width = s.width, info.frame_height = s.height;
	info.pic_width = s.width - s.right, info.pic_height = s.height - s.below;
	info.fps_numerator = s.num, info.fps_denominator = s.den;
	info.pixel_fmt = th_pixel_fmt(s.format);
	info.quality = pick(64);
	info.target_bitrate = chance(20) ? 20000 + pick(500000) : 0;
	info.keyframe_granule_shift = 6;
	th_enc_ctx* const e = th_encode_alloc(&info);
	ogg_uint32_t keys = 1 + pick(chance(50) ? 6 : 60);
	th_encode_ctl(e, TH_ENCCTL_SET_KEYFRAME_FREQUENCY_FORCE, &keys, sizeof keys);
	int speed = pick(3);
	th_encode_ctl(e, TH_ENCCTL_SET_SPLEVEL, &speed, sizeof speed);
	int old = chance(20);
	th_encode_ctl(e, TH_ENCCTL_SET_VP3_COMPATIBLE, &old, sizeof old);
	std::vector<Bytes> out;
	th_comment c;
	th_comment_init(&c);
	th_comment_add(&c, (char*)"TITLE=nothing");
	ogg_packet p;
	while (th_encode_flushheader(e, &c, &p) > 0) out.push_back(copy(p));
	Painter painter(s);
	const u32 still = s.width > 500 ? 50 : chance(30) ? 60 : 0;
	for (u32 i = 0; i < pictures; ++i)
	{
		if (!chance(still)) painter.next();
		th_ycbcr_buffer b;
		painter.show(b);
		th_encode_ycbcr_in(e, b);
		while (th_encode_packetout(e, i + 1 == pictures, &p) > 0) out.push_back(copy(p));
	}
	th_comment_clear(&c);
	th_encode_free(e);
	return out;
}

static void pages(Bytes& to, ogg_stream_state& s, bool all)
{
	ogg_page g;
	while (all ? ogg_stream_flush(&s, &g) : ogg_stream_pageout(&s, &g))
	{
		to.insert(to.end(), g.header, g.header + g.header_len);
		to.insert(to.end(), g.body, g.body + g.body_len);
	}
}
static Bytes pack(const std::vector<Bytes>& packets, bool lossy)
{
	Bytes file;
	ogg_stream_state film, sound;
	ogg_stream_init(&film, 7), ogg_stream_init(&sound, 9);
	auto put = [&](ogg_stream_state& s, const Bytes& data, int number, bool first, bool last)
	{
		ogg_packet p = {(unsigned char*)data.data(), long(data.size()), first, last, number, number};
		ogg_stream_packetin(&s, &p);
	};
	const bool has_sound = chance(50), sound_first = chance(50);
	auto noise = [&](bool first) { Bytes b(1 + pick(first ? 50 : 3000)); for (u8& c : b) c = u8(pick(256)); put(sound, b, 0, first, false); };
	if (has_sound && sound_first) noise(true), pages(file, sound, true);
	const u32 flushes = pick(100);
	for (size_t i = 0; i < packets.size(); ++i)
	{
		put(film, packets[i], int(i), i == 0, i + 1 == packets.size());
		const size_t before = file.size();
		pages(file, film, i == 0 || i == 2 || i + 1 == packets.size() || chance(flushes));
		if (lossy && i > 3 && file.size() > before && chance(5)) file.resize(before);
		if (i == 0 && has_sound && !sound_first) noise(true), pages(file, sound, true);
		if (i > 2 && has_sound && chance(30)) noise(false), pages(file, sound, chance(50));
	}
	// The C++ lost pictures at the end of a file that it had read before it came to count them.
	for (int i = 0; i < 8; ++i) { Bytes b(3000, 1); put(sound, b, 0, false, false); }
	pages(file, sound, true);
	ogg_stream_clear(&film), ogg_stream_clear(&sound);
	return file;
}

static u32 films, updates, seen, refused, blind, hung;
static u32 moments_for(size_t size) { return size > 300000 ? 8 : size > 100000 ? 30 : 60; }
static void give_files()
{
	auto& files = rust_files();
	files.clear();
	for (auto& f : FS.all) files[f.first].assign(f.second.begin(), f.second.end());
}
static const char* watch(u32 kind)
{
	const Bytes& colors = FS.all.at("a.ogm");
	const auto alpha = FS.all.find("a#alpha.ogm");
	const bool has_alpha = alpha != FS.all.end();
	const char* fault = nullptr;
	give_files();
	Film* const now = xr_rs_film_open("a.ogm", &fault);
	struct Free { Film* f; ~Free() { xr_rs_film_free(f); } } free{now};
	CTheoraSurface old;
	bool loaded = false;
	try { loaded = old.Load("a.ogm"); } catch (int) {}
	const bool may_fail = kind >= 5, damaged = kind == 5 || kind == 6;
	if (now && !loaded && damaged) return ++refused, nullptr; // libtheora counts the nodes of codes in another way
	if (loaded != !!now) return loaded ? fault : "only Rust opens it";
	if (!now) return ++refused, may_fail ? nullptr : fault;
	++films;
	u32 w, h;
	xr_rs_film_size(now, &w, &h);
	if (w != old.Width(true) || h != old.Height(true)) return "size";
	u32 clock = pick(100000);
	const u32 gap = chance(50) ? w & 1 : (w & 1) + pick(20), rows = h + (h & 1);
	std::vector<u32> a((w + gap) * rows + 1, 5), b(a);
	const u32 moments = moments_for(colors.size()); // large ones take long
	for (u32 i = 0; i < moments; ++i)
	{
		clock += chance(8) ? pick(3000) : pick(90);
		if (i == 0 || chance(5)) { const bool again = chance(60); old.Play(again, clock), xr_rs_film_play(now, again, clock); }
		if (chance(2)) old.Stop(), xr_rs_film_stop(now);
		bool one;
		try { one = old.Update(clock); } catch (int) { ++hung; return nullptr; }
		const bool other = xr_rs_film_update(now, clock);
		++updates;
		if (one != other) return "whether there is a new picture";
		if (!!old.IsPlaying() != xr_rs_film_plays(now)) return "whether it plays";
		if (!one) continue;
		int pos = 0;
		try { old.DecompressFrame(a.data(), gap, pos); } catch (int) { ++blind; return nullptr; }
		xr_rs_film_picture(now, b.data(), w + gap, rows);
		// The C++ wrote the alpha of the last pixel behind the picture.
		for (size_t i = 0; i + 1 < a.size(); ++i)
			if (a[i] != b[i]) { static char s[200]; sprintf(s, "picture %u, column %zu, row %zu of %u: %08x, Rust %08x", seen, i % (w + gap), i / (w + gap), h, a[i], b[i]); return s; }
		++seen;
	}
	return nullptr;
}

static int speed(u32 width, u32 height)
{
	state = 5;
	const Shape s = {width, height, 30, 1, 0};
	th_info info;
	const Bytes file = pack(encode(s, 90), false);
	FS.all["a.ogm"] = file;
	const char* fault;
	give_files();
	Film* const now = xr_rs_film_open("a.ogm", &fault);
	CTheoraSurface old;
	old.Load("a.ogm");
	auto time = [](std::function<void(u32)> f)
	{
		const auto from = std::chrono::steady_clock::now();
		for (u32 i = 0; i < 88; ++i) f(1000 + i * 33);
		return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - from).count() / 88;
	};
	old.Play(true, 1000), xr_rs_film_play(now, true, 1000);
	std::vector<u32> to(width * height + 1);
	int pos;
	double best[4] = {1e9, 1e9, 1e9, 1e9};
	for (int i = 0; i < 5; ++i)
	{
		best[0] = std::min(best[0], time([&](u32 t) { old.Update(t); }));
		best[1] = std::min(best[1], time([&](u32 t) { xr_rs_film_update(now, t); }));
		best[2] = std::min(best[2], time([&](u32) { old.DecompressFrame(to.data(), 0, pos); }));
		best[3] = std::min(best[3], time([&](u32) { xr_rs_film_picture(now, to.data(), width, height); }));
		old.Stop(), xr_rs_film_stop(now);
		old.Play(true, 1000), xr_rs_film_play(now, true, 1000);
	}
	printf("%u x %u, %zu bytes a picture: unpacking C %.2f ms, Rust %.2f ms; texture C++ %.2f ms, Rust %.2f ms\n", width, height, file.size() / 90, best[0], best[1], best[2], best[3]);
	return 0;
}

int main(int count, char** a)
{
	setvbuf(stdout, nullptr, _IOLBF, 0);
	if (count > 3) return speed(u32(atoi(a[2])), u32(atoi(a[3])));
	const u32 all = u32(atoi(a[1])), first = u32(atoi(a[2]));
	u32 different = 0;
	for (u32 seed = first; seed < first + all; ++seed)
	{
		state = seed * 0x9e3779b97f4a7c15ull;
		pick(2);
		const u32 large = chance(10) ? 12 : 5;
		const Shape s = {16 * (1 + pick(large)), 16 * (1 + pick(large)), chance(50) ? 25 : 1 + pick(60000), 0, chance(60) ? 0u : 2 + pick(2)};
		Shape shape = s;
		shape.den = shape.num == 25 ? 1 : 1 + pick(2) * 1000 + shape.num / (5 + pick(50));
		if (chance(40)) shape.right = pick(16), shape.below = pick(16);
		const bool still = chance(3); // so large that a run of blocks is as long as can be, and again
		if (still) shape.width = shape.height = 544, shape.right = shape.below = 0;
		const u32 pictures = still ? 4 : 1 + pick(chance(large > 5 ? 100 : 70) ? 12 : 50);
		const u32 kind = pick(10); // 0 to 4: as it should be, 5 and 6: damaged, others: nonsense
		auto make = [&]
		{
			std::vector<Bytes> packets = encode(shape, pictures);
			if (kind >= 7)
			{
				if (chance(70)) packets[0] = odd_info(shape), packets[2] = odd_setup();
				for (size_t i = 3; i < packets.size(); ++i) if (i > 3 ? chance(80) : packets[2].size() && true) packets[i] = chance(3) && i > 3 ? Bytes() : odd_picture(i == 3 || chance(20));
				packets[3] = odd_picture(true);
				packets[3][0] &= 0xbf;
			}
			else if (kind >= 5)
				for (u32 n = 1 + pick(6); n; --n)
				{
					const size_t i = chance(15) ? pick(3) : 3 + pick(u32(packets.size()) - 3);
					Bytes& p = packets[i];
					if (p.size() < 2) continue;
					if (chance(30)) p.resize(1 + pick(u32(p.size())));
					else p[i == 3 ? 1 + pick(u32(p.size()) - 1) : pick(u32(p.size()))] = u8(pick(256));
				}
			return pack(packets, kind == 6);
		};
		FS.all.clear();
		FS.all["a.ogm"] = make();
		if (kind != 6 && kind != 5 && chance(30)) FS.all["a#alpha.ogm"] = make();
		if (const char* bad = watch(kind)) ++different, printf("DIFFERENT: seed %u, kind %u, format %u, %u x %u, %u pictures: %s\n", seed, kind, s.format, s.width, s.height, pictures, bad);
	}
	printf("%u films, %u moments, %u pictures seen, %u films that both refuse, %u without a good picture, %u where the C++ hung, %u DIFFERENT\n", films, updates, seen, refused, blind, hung, different);
	return different != 0;
}
