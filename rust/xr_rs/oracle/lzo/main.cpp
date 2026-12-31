// Compares unpacking LZO1X in Rust with the C++, and unpacks with the C++ what Rust has packed.
//
//   lzo_rig <seed> <texts>   random texts, packed by both packers of the engine; whole and damaged
//   lzo_rig time
//   lzo_rig files <...>      packs these files as a whole and in blocks of 300 bytes to 64 KB
#include "rt_lzo1x.h"
#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
#include <string>
#include <vector>
typedef std::vector<uint8_t> Bytes;
typedef std::mt19937_64 Random;
extern "C" uint32_t xr_rs_lzo1x_decompress(const uint8_t*, uint32_t, uint8_t*, uint32_t, uint32_t*);

extern "C" uint32_t xr_rs_lzo1x_pack(const uint8_t*, uint32_t, uint8_t*, uint32_t);
extern "C" uint32_t xr_rs_lzo1x_known(bool pack, const uint8_t* known, uint32_t, const uint8_t* from, uint32_t, uint8_t* to, uint32_t room);

static Bytes random_text(Random& r, size_t most)
{
	Bytes t;
	const size_t size = 1 + (r() % 8 == 0 ? r() % most : r() % 1500);
	const int kind = int(r() % 5);
	while (t.size() < size)
	{
		if (kind == 0) t.push_back(uint8_t(r()));
		else if (t.size() > 3 && r() % (kind == 4 ? 60 : 4) == 0)
		{
			const size_t back = 1 + r() % std::min<size_t>(t.size(), r() % 3 == 0 ? 60000 : r() % 2 ? 2500 : 40);
			for (size_t n = 2 + r() % (r() % 6 ? 12 : 700); n--;) t.push_back(t[t.size() - back]);
		}
		else t.push_back(kind == 1 ? uint8_t(r() % 3) : uint8_t('a' + r() % 26));
	}
	return t;
}

static int failures = 0;
static void expect(bool ok, const char* what, size_t a, size_t b)
{
	if (!ok && ++failures <= 10) printf("DIFFERENT: %s: %zu and %zu\n", what, a, b);
}

static Bytes work(LZO1X_999_MEM_COMPRESS);
static Bytes pack(const Bytes& text, bool well)
{
	Bytes packed(text.size() + text.size() / 16 + 80);
	lzo_uint size = lzo_uint(packed.size());
	(well ? lzo1x_999_compress : lzo1x_1_compress)(text.data(), lzo_uint(text.size()), packed.data(), &size, work.data());
	packed.resize(size);
	return packed;
}

static uint64_t g_text = 0, g_new = 0, g_old = 0, g_blocks = 0;
// What Rust packs, both unpackers of the engine read, and it fits into the room that callers give (rtc_csize).
static Bytes pack_new(const Bytes& text)
{
	const size_t room = text.size() + text.size() / 64 + 16 + 3;
	Bytes packed(room + 8, 7);
	const uint32_t size = xr_rs_lzo1x_pack(text.data(), uint32_t(text.size()), packed.data(), uint32_t(room));
	expect(size >= 3 && size <= room, "packed size and room", size, room);
	expect(std::all_of(packed.begin() + size, packed.end(), [](uint8_t v) { return v == 7; }), "bytes behind what was packed", size, room);
	packed.resize(size);
	return packed;
}
static void check_new(const Bytes& text)
{
	Bytes packed = pack_new(text);
	for (int safe = 0; safe < 2; ++safe)
	{
		Bytes out(text.size() + 16, 9);
		lzo_uint n = lzo_uint(text.size());
		const int error = (safe ? lzo1x_decompress_safe : lzo1x_decompress)(packed.data(), lzo_uint(packed.size()), out.data(), &n, nullptr);
		expect(error == LZO_E_OK && n == text.size(), "C++ unpacks what Rust has packed", size_t(-error), n);
		expect(!memcmp(out.data(), text.data(), text.size()) && std::all_of(out.begin() + text.size(), out.end(), [](uint8_t v) { return v == 9; }), "its bytes", n, text.size());
	}
	g_text += text.size(), g_new += packed.size(), g_old += pack(text, false).size(), ++g_blocks;
}
// Messages of the network with a dictionary
static void check_known(Random& r, const Bytes& known, const Bytes& text)
{
	const uint32_t room = uint32_t(text.size() + text.size() / 64 + 16 + 3);
	Bytes packed(room), out(text.size() + 1, 9);
	const uint32_t size = xr_rs_lzo1x_known(true, known.data(), uint32_t(known.size()), text.data(), uint32_t(text.size()), packed.data(), room);
	expect(size <= room, "size with a dictionary", size, room);
	lzo_uint n = lzo_uint(text.size());
	int error = lzo1x_decompress_dict_safe(packed.data(), size, out.data(), &n, nullptr, known.data(), lzo_uint(known.size()));
	expect(error == LZO_E_OK && n == text.size() && !memcmp(out.data(), text.data(), n), "C++ unpacks with a dictionary", size_t(-error), n);
	packed.assign(text.size() + text.size() / 16 + 80, 0);
	lzo_uint was = lzo_uint(packed.size());
	lzo1x_999_compress_dict(text.data(), lzo_uint(text.size()), packed.data(), &was, work.data(), known.data(), lzo_uint(known.size()));
	out.assign(text.size() + 1, 9);
	const uint32_t k = xr_rs_lzo1x_known(false, known.data(), uint32_t(known.size()), packed.data(), uint32_t(was), out.data(), uint32_t(text.size()));
	expect(k == text.size() && !memcmp(out.data(), text.data(), k) && out.back() == 9, "Rust unpacks with a dictionary", k, text.size());
}
static double ms(std::chrono::steady_clock::time_point from) { return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - from).count(); }

int main(int argc, char** argv)
{
	if (lzo_init() != LZO_E_OK) return 1;
	const std::string what = argc > 1 ? argv[1] : "1";
	Random r(what == "time" ? 1 : strtoull(argv[1], 0, 10));
	if (what == "files")
	{
		double old_time = 0, new_time = 0;
		uint64_t whole_text = 0, whole_new = 0, whole_old = 0;
		for (int i = 2; i < argc; ++i)
		{
			FILE* f = fopen(argv[i], "rb");
			if (!f) return printf("no %s\n", argv[i]), 1;
			Bytes text;
			uint8_t part[65536];
			while (const size_t n = fread(part, 1, sizeof(part), f)) text.insert(text.end(), part, part + n);
			fclose(f);
			check_new(text);
			auto from = std::chrono::steady_clock::now();
			whole_old += pack(text, false).size(), old_time += ms(from);
			from = std::chrono::steady_clock::now();
			whole_new += pack_new(text).size(), new_time += ms(from);
			whole_text += text.size();
			for (size_t at = 0; at < text.size();)
			{
				const size_t n = std::min<size_t>(text.size() - at, 300 + r() % (r() % 2 ? 3000 : 65000));
				check_new(Bytes(text.begin() + at, text.begin() + at + n)), at += n;
			}
		}
		printf("%d files, %llu bytes: packed by C++ %llu in %.1f ms, by Rust %llu in %.1f ms; %llu blocks, %d differences\n", argc - 2, (unsigned long long)whole_text, (unsigned long long)whole_old, old_time,
		       (unsigned long long)whole_new, new_time, (unsigned long long)g_blocks, failures);
		return failures != 0;
	}
	if (what == "time")
	{
		std::vector<Bytes> texts, packed;
		size_t all = 0;
		for (int i = 0; i < 300; ++i) { texts.push_back(random_text(r, 300000)); packed.push_back(pack(texts.back(), true)); all += texts.back().size(); }
		Bytes out(400000);
		double best[2] = {1e9, 1e9};
		for (int round = 0; round < 40; ++round)
		{
			const auto from = std::chrono::steady_clock::now();
			for (size_t i = 0; i < texts.size(); ++i)
				if (round % 2) { uint32_t d; xr_rs_lzo1x_decompress(packed[i].data(), uint32_t(packed[i].size()), out.data(), uint32_t(texts[i].size()), &d); }
				else { lzo_uint n = lzo_uint(texts[i].size()); lzo1x_decompress(packed[i].data(), lzo_uint(packed[i].size()), out.data(), &n, nullptr); }
			best[round % 2] = std::min(best[round % 2], std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - from).count());
		}
		printf("%zu bytes: C++ %.2f ms, Rust %.2f ms\n", all, best[0], best[1]);
		return 0;
	}
	const int count = argc > 2 ? atoi(argv[2]) : 1000;
	int damaged_ones = 0, whole = 0;
	for (size_t n = 0; n < 600; ++n) check_new(Bytes(n, 5));
	for (size_t n = 0; n < 600; ++n) { Bytes t(n); for (auto& b : t) b = uint8_t(r()); check_new(t); }
	check_new(random_text(r, 10'000'000)), check_new(Bytes(20'000'000, 0));
	for (int i = 0; i < count; ++i)
	{
		const Bytes text = random_text(r, 100000);
		Bytes packed = pack(text, r() % 2);
		if (r() % 10 == 0) packed.insert(packed.end(), 1 + r() % 3, uint8_t(r())); // something behind the end
		Bytes a(text.size() + 1, 7), b(a);
		lzo_uint n = lzo_uint(text.size());
		lzo1x_decompress(packed.data(), lzo_uint(packed.size()), a.data(), &n, nullptr);
		uint32_t damaged = 9;
		const uint32_t k = xr_rs_lzo1x_decompress(packed.data(), uint32_t(packed.size()), b.data(), uint32_t(text.size()), &damaged);
		expect(n == k && k == text.size() && !damaged, "size", n, k);
		expect(a == b && !memcmp(b.data(), text.data(), text.size()), "bytes", text.size(), k);
		check_new(text);
		if (i % 4 == 0) check_known(r, random_text(r, 80000), text), check_known(r, text, Bytes(text.begin() + r() % text.size(), text.end()));
		// Damaged, cut off, or without enough room
		for (int again = 0; again < 3; ++again)
		{
			Bytes bad = packed;
			const int how = int(r() % 4);
			if (how < 2) for (size_t m = 1 + r() % 3; m--;) bad[r() % bad.size()] = uint8_t(r());
			if (how == 2) bad.resize(r() % bad.size());
			const size_t room = how == 3 ? r() % text.size() : text.size();
			a.assign(text.size() + 1, 7);
			b = a;
			const size_t size = bad.size();
			bad.insert(bad.end(), 32, 0); // the C++ looks a little past the end before it notices
			n = lzo_uint(room);
			const int error = lzo1x_decompress_safe(bad.data(), lzo_uint(size), a.data(), &n, nullptr);
			const uint32_t k = xr_rs_lzo1x_decompress(bad.data(), uint32_t(size), b.data(), uint32_t(room), &damaged);
			const bool ok = error == LZO_E_OK || error == LZO_E_INPUT_NOT_CONSUMED;
			++(ok ? whole : damaged_ones);
			expect(damaged == !ok, "damaged", size_t(-error), damaged);
			if (ok) expect(n == k, "size of changed", n, k);
			// The two notice damage at slightly different moments. What both have made is the same, the rest is zeroes.
			const size_t same = std::min<size_t>(n, k);
			expect(!memcmp(a.data(), b.data(), same), "bytes of damaged", n, k);
			expect(std::all_of(b.begin() + k, b.begin() + room, [](uint8_t v) { return !v; }), "zeroes", n, k);
			expect(std::all_of(b.begin() + room, b.end(), [](uint8_t v) { return v == 7; }), "bytes behind the end", n, k);
		}
	}
	printf("packed %llu bytes: C++ %llu, Rust %llu\n", (unsigned long long)g_text, (unsigned long long)g_old, (unsigned long long)g_new);
	printf("%s: %d texts, %d damaged, %d changed but whole, %d differences\n", what.c_str(), count, damaged_ones, whole, failures);
	return failures != 0;
}
