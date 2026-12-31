// Writes GIF files at random, with every kind of part and packed in odd ways, damages some of them, and reads each with
// the engine's old C++ and with Rust.
//     ./rig <files> <first seed>
#include "stdafx.h"
#include "GIFResource.h"
#include <map>
#include <string>
#include "gif_lib.h"
#include "../common/game_files.h"

struct Gif;
extern "C"
{
	Gif* xr_rs_gif_read(const char* path, const char** fault);
	void xr_rs_gif_free(Gif*);
	u32 xr_rs_gif_size(const Gif*, u32* width, u32* height);
	const u32* xr_rs_gif_picture(const Gif*, u32 number, u32* delay);
}

RigMemory Memory;
RigFiles FS;
static CStreamReader reader;
CStreamReader* RigFiles::rs_open(const char*, const char*) { return &reader; }

static uint64_t state;
static u32 pick(u32 n)
{
	state = state * 6364136223846793005ull + 1442695040888963407ull;
	return u32((state >> 33) % n);
}
static bool chance(u32 percent) { return pick(100) < percent; }

typedef std::vector<u8> Bytes;
static void word(Bytes& f, u32 n) { f.push_back(u8(n)); f.push_back(u8(n >> 8)); }

struct Bits
{
	Bytes out;
	uint64_t held = 0;
	u32 count = 0;
	void put(u32 code, u32 size)
	{
		for (held |= uint64_t(code) << count, count += size; count >= 8; held >>= 8, count -= 8) out.push_back(u8(held));
	}
};

// Follows what a reader knows after every code. `lazy` percent of the codes are single pixels.
static Bytes pack(const std::string& pixels, u32 least, u32 lazy, u32 clears, bool clear_first)
{
	const u32 clear = 1u << least;
	Bits bits;
	std::map<std::string, u32> codes;
	std::string before;
	u32 next = clear + 2, size = least + 1;
	auto forget = [&] { bits.put(clear, size); codes.clear(); before.clear(); next = clear + 2; size = least + 1; };
	if (clear_first) forget();
	for (size_t at = 0; at < pixels.size();)
	{
		if (pick(1000) < clears) forget();
		u32 code = u8(pixels[at]);
		size_t length = 1;
		if (!chance(lazy))
		{
			for (size_t n = 2; at + n <= pixels.size(); ++n)
			{
				const auto found = codes.find(pixels.substr(at, n));
				if (found == codes.end()) break;
				code = found->second, length = n;
			}
			// The run that this code itself finishes
			if (!before.empty() && next < 4096)
			{
				const std::string own = before + before[0];
				if (own.size() > length && pixels.compare(at, own.size(), own) == 0) code = next, length = own.size();
			}
		}
		bits.put(code, size);
		const std::string now = pixels.substr(at, length);
		if (!before.empty() && next < 4096) codes.emplace(before + now[0], next++);
		if (next + 1 > 1u << size && size < 12) ++size;
		before = now;
		at += length;
	}
	if (chance(90)) bits.put(clear + 1, size);
	if (chance(5)) for (u32 n = pick(700); n; --n) bits.put(pick(256), 8);
	if (bits.count) bits.put(0, 7);
	return bits.out;
}

static void pieces(Bytes& f, const Bytes& data, u32 most)
{
	for (size_t at = 0; at < data.size();)
	{
		size_t n = 1 + pick(most);
		if (chance(70)) n = most;
		if (n > data.size() - at) n = data.size() - at;
		f.push_back(u8(n));
		f.insert(f.end(), data.begin() + at, data.begin() + at + n);
		at += n;
	}
	f.push_back(0);
}

static u32 palette(Bytes& f, u32 bits)
{
	for (u32 i = 3 << bits; i; --i) f.push_back(u8(pick(256)));
	return 1u << bits;
}

static Bytes make()
{
	Bytes f;
	for (char c : std::string(chance(80) ? "GIF89a" : "GIF87a")) f.push_back(u8(c));
	const u32 large = chance(10) ? 200 : 40, w = 1 + pick(large), h = 1 + pick(large);
	word(f, w), word(f, h);
	const bool shared = chance(80);
	const u32 shared_bits = 1 + pick(8);
	f.push_back(u8((shared ? 0x80 : 0) | pick(16) << 3 | (shared_bits - 1)));
	word(f, pick(65536));
	if (shared) palette(f, shared_bits);
	for (u32 records = pick(12); records; --records)
	{
		if (chance(45))
		{
			f.push_back('!');
			if (chance(80))
			{
				f.push_back(0xf9);
				for (u32 n = chance(95) ? 1 : 2; n; --n)
				{
					f.push_back(4);
					f.push_back(u8(pick(8) << 5 | pick(chance(90) ? 4 : 8) << 2 | pick(4)));
					word(f, chance(20) ? 0 : pick(chance(80) ? 100 : 65536));
					f.push_back(u8(pick(chance(50) ? 4 : 256)));
				}
				f.push_back(0);
			}
			else
			{
				f.push_back(chance(50) ? 0xfe : chance(50) ? 0xff : 0x01);
				Bytes text(pick(600));
				for (u8& c : text) c = u8(pick(256));
				pieces(f, text, 255);
			}
			continue;
		}
		const bool whole = chance(30);
		const u32 left = whole ? 0 : pick(w), top = whole ? 0 : pick(h);
		const u32 across = whole ? w : 1 + pick(w - left), down = whole ? h : 1 + pick(h - top);
		f.push_back(',');
		word(f, left), word(f, top), word(f, across), word(f, down);
		const bool own = !shared || chance(30);
		u32 bits = own ? 1 + pick(8) : shared_bits;
		f.push_back(u8((own ? 0x80 : 0) | (chance(35) ? 0x40 : 0) | pick(8) << 3 | (own ? bits - 1 : 0)));
		if (own) palette(f, bits);
		if (chance(5)) bits = 8;
		std::string pixels(size_t(across) * down, 0);
		const u32 kinds = chance(60) ? 1 + pick(1u << bits) : 1 + pick(2), run = chance(20) ? 1 : 1 + pick(30);
		for (size_t i = 0; i < pixels.size(); ++i) pixels[i] = i && pick(run) ? pixels[i - 1] : char(pick(kinds));
		u32 least = bits < 8 && chance(10) ? bits + 1 : bits;
		f.push_back(u8(least));
		pieces(f, pack(pixels, least, chance(50) ? pick(100) : 0, chance(50) ? 0 : pick(30), chance(95)), chance(80) ? 255 : 1 + pick(255));
	}
	f.push_back(';');
	if (chance(10)) f.push_back(u8(pick(256)));
	return f;
}

static u32 done, loaded, pictures, refused, only_old, only_new;
// giflib lost its place in such a part, and stumbled over its data.
static bool has_part_without_pixels(const Bytes& f)
{
	for (size_t i = 0; i + 8 < f.size(); ++i)
		if (f[i] == ',' && ((!f[i + 5] && !f[i + 6]) || (!f[i + 7] && !f[i + 8]))) return true;
	return false;
}
static bool compare(const Bytes& f, bool is_whole, u32 seed)
{
	reader = {&f, 0};
	CGIFResource old;
	bool is_loaded = false;
	try { is_loaded = old.Load("a.gif"); } catch (int) {}
	const char* fault = nullptr;
	rust_files()["a.gif"].assign(f.begin(), f.end());
	Gif* now = xr_rs_gif_read("a.gif", &fault);
	const char* bad = nullptr;
	++done;
	if (is_whole && !is_loaded) bad = "the rig's file is no good";
	else if (now && !is_loaded) !is_whole && has_part_without_pixels(f) ? (void)++only_new : (void)(bad = "only Rust reads it");
	else if (!now && is_loaded && is_whole) bad = fault;
	else if (!now) is_loaded ? ++only_old : ++refused;
	else
	{
		u32 w, h;
		const u32 count = xr_rs_gif_size(now, &w, &h);
		if (w != old.GetWidth() || h != old.GetHeight() || count != old.GetImages().size()) bad = "size or number of pictures";
		for (u32 i = 0; i < count && !bad; ++i)
		{
			u32 delay;
			const u32* pixels = xr_rs_gif_picture(now, i, &delay);
			if (delay != old.GetImages()[i].delay) bad = "time";
			else if (memcmp(pixels, old.GetImages()[i].data, old.GetImageSize())) bad = "pixels";
			++pictures;
		}
		++loaded;
	}
	if (bad) printf("DIFFERENT: seed %u%s: %s\n", seed, is_whole ? "" : ", damaged", bad);
	xr_rs_gif_free(now);
	return !bad;
}

int main(int, char** a)
{
	const u32 files = u32(atoi(a[1])), first = u32(atoi(a[2]));
	u32 different = 0;
	for (u32 seed = first; seed < first + files; ++seed)
	{
		state = seed * 0x9e3779b97f4a7c15ull;
		pick(2);
		Bytes f = make();
		different += !compare(f, true, seed);
		for (u32 n = 2; n; --n)
		{
			Bytes g = f;
			if (chance(40)) g.resize(pick(u32(g.size())));
			else for (u32 i = 1 + pick(3); i; --i) g[chance(30) ? 6 + pick(7) : pick(u32(g.size()))] = u8(pick(256));
			// Pictures of a gigabyte are not worth the wait.
			if (g.size() > 9 && (g[7] > 1 || g[9] > 1)) continue;
			different += !compare(g, false, seed);
		}
	}
	printf("files: %u, %u loaded with %u pictures, %u that both refuse, %u damaged ones that only the old one took, %u that only Rust took, %u DIFFERENT\n",
		done, loaded, pictures, refused, only_old, only_new, different);
	return different != 0;
}
