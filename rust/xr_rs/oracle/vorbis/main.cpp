// Decodes the same files with libvorbis and with the Rust, and compares every answer.
//     rig scenes [count] [first seed]
//     rig bench
// Each scene makes a file: most with the library's own encoder, some with headers and packets made of
// random numbers, many of them damaged. Then it reads and seeks, as the engine does and at random.
extern "C" {
#include <vorbis/codec.h>
#include <vorbis/vorbisenc.h>
#include <vorbis/vorbisfile.h>
}
#include <algorithm>
#include <chrono>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <string>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#include <vector>

typedef std::vector<unsigned char> Bytes;

struct XrRsVorbis;
struct XrRsVorbisInfo
{
	int channels, rate;
	int64_t samples;
	uint32_t comments, comment_len;
	const unsigned char* comment;
};
extern "C" {
XrRsVorbis* xr_rs_vorbis_open(const unsigned char* data, uint32_t len, XrRsVorbisInfo* info, int* bad);
void xr_rs_vorbis_close(XrRsVorbis*);
int64_t xr_rs_vorbis_tell(const XrRsVorbis*);
int xr_rs_vorbis_seek(XrRsVorbis*, int64_t sample);
int xr_rs_vorbis_read(XrRsVorbis*, unsigned char* out, uint32_t len);
}

// ---- random numbers ----

static uint64_t rng;
static uint32_t rnd()
{
	rng = rng * 6364136223846793005ull + 1442695040888963407ull;
	uint64_t x = rng;
	x ^= x >> 33;
	x *= 0xff51afd7ed558ccdull;
	return uint32_t(x >> 32);
}
static uint32_t below(uint32_t n) { return n ? rnd() % n : 0; }
static bool chance(uint32_t percent) { return below(100) < percent; }
static float unit() { return float(rnd()) / 4294967296.f; }

// ---- the engine's reader ----

struct Reader
{
	const Bytes* data;
	int at;
};
static size_t r_read(void* out, size_t size, size_t n, void* p)
{
	Reader& r = *(Reader*)p;
	// A file without samples but with much data: the C divides by zero and goes to a place before the
	// file. The engine's reader would give it whatever is in memory there.
	if (r.at < 0) abort();
	const size_t left = size_t(std::max(0, int(r.data->size()) - r.at)) / size;
	n = std::min(n, left);
	memcpy(out, r.data->data() + r.at, n * size);
	r.at += int(n * size);
	return n;
}
static int r_seek(void* p, ogg_int64_t to, int whence)
{
	Reader& r = *(Reader*)p;
	if (whence == SEEK_SET) r.at = int(to);
	if (whence == SEEK_CUR) r.at += int(to);
	if (whence == SEEK_END) r.at = int(to) + int(r.data->size());
	return 0;
}
static int r_close(void*) { return 0; }
static int r_tell(void* p) { return ((Reader*)p)->at; }
static const ov_callbacks callbacks = {r_read, r_seek, r_close, (int (*)(void*))r_tell};

// ---- making files ----

struct Writer
{
	ogg_stream_state os;
	Bytes out;
	bool other; // pages of another stream in between
	int serial, other_page = 0, flush;

	Writer(int serial, bool other) : other(other), serial(serial), flush(below(3)) { ogg_stream_init(&os, serial); }
	~Writer() { ogg_stream_clear(&os); }
	void put(const ogg_page& p)
	{
		out.insert(out.end(), p.header, p.header + p.header_len);
		out.insert(out.end(), p.body, p.body + p.body_len);
	}
	void noise(bool first = false, bool last = false)
	{
		ogg_stream_state s;
		ogg_stream_init(&s, serial + 1);
		unsigned char junk[600];
		for (unsigned char& c : junk) c = (unsigned char)rnd();
		ogg_packet p = {};
		p.packet = junk;
		p.bytes = int(below(600));
		p.b_o_s = first;
		p.e_o_s = last;
		p.granulepos = rnd();
		s.pageno = other_page++;
		if (!first) s.b_o_s = 1;
		ogg_stream_packetin(&s, &p);
		ogg_page page;
		while (ogg_stream_flush(&s, &page)) put(page);
		ogg_stream_clear(&s);
	}
	void pages(bool all)
	{
		ogg_page p;
		while (all ? ogg_stream_flush(&os, &p) : ogg_stream_pageout(&os, &p))
		{
			put(p);
			if (other && chance(20)) noise();
		}
	}
	void headers(ogg_packet* h)
	{
		ogg_stream_packetin(&os, &h[0]);
		if (other && chance(50)) noise(true), other = chance(90);
		pages(true);
		if (other && !other_page) noise(true);
		ogg_stream_packetin(&os, &h[1]);
		if (chance(20)) pages(true);
		ogg_stream_packetin(&os, &h[2]);
		if (chance(80)) pages(true); // else sound begins on the page of the headers
	}
	void packet(ogg_packet* p)
	{
		ogg_stream_packetin(&os, p);
		pages(flush == 1 ? chance(30) : flush == 2 && chance(3));
	}
};

static void engine_comment(vorbis_comment* vc)
{
	vorbis_comment_init(vc);
	const int count = chance(10) ? 0 : chance(80) ? 1 : 3;
	for (int i = 0; i < count; ++i)
	{
		// The engine's data has zeros in it, so not through vorbis_comment_add
		vc->user_comments = (char**)realloc(vc->user_comments, (i + 2) * sizeof(char*));
		vc->comment_lengths = (int*)realloc(vc->comment_lengths, (i + 2) * sizeof(int));
		const int n = chance(80) ? 24 : int(below(300));
		vc->user_comments[i] = (char*)calloc(n + 1, 1);
		for (int k = 0; k < n; ++k) vc->user_comments[i][k] = char(rnd());
		vc->comment_lengths[i] = n;
		vc->comments = i + 1;
	}
}

static void signal(float** pcm, int channels, int at, int n, int kind, float loud, int rate)
{
	for (int i = 0; i < n; ++i)
	{
		const float t = float(at + i) / float(rate);
		for (int c = 0; c < channels; ++c)
		{
			float v = 0;
			if (kind & 1) v += sinf(t * (200.f + 700.f * float(c)) * 6.28f) * .6f;
			if (kind & 2) v += (unit() - .5f) * expf(-fmodf(t, .3f) * 20.f);
			if (kind & 4) v += sinf(t * t * 3000.f) * .4f;
			if (kind & 8 && (at + i) % 9001 < 3) v += 1;
			if (kind & 16 && fmodf(t, 1.f) > .5f) v = 0;
			pcm[c][i] = v * loud;
		}
	}
}

static bool mixed; // the last file made has pages of another stream

static Bytes encoded(int channels, int rate, float quality, int samples, int kind, float loud, bool plain = false)
{
	vorbis_info vi;
	vorbis_info_init(&vi);
	int bad;
	if (!plain && chance(15))
		bad = vorbis_encode_init(&vi, channels, rate, -1, int(48000 + below(120000)) * channels, -1);
	else
		bad = vorbis_encode_init_vbr(&vi, channels, rate, quality);
	if (bad)
	{
		vorbis_info_clear(&vi);
		return {};
	}
	vorbis_comment vc;
	engine_comment(&vc);
	vorbis_dsp_state vd;
	vorbis_block vb;
	vorbis_analysis_init(&vd, &vi);
	vorbis_block_init(&vd, &vb);
	Writer w(int(rnd()), !plain && chance(10));
	ogg_packet h[3];
	vorbis_analysis_headerout(&vd, &vc, &h[0], &h[1], &h[2]);
	w.headers(h);
	// Some files do not begin with the first sample, or are cut there
	const ogg_int64_t shift = plain || chance(75) ? 0 : chance(50) ? -ogg_int64_t(below(3000)) : below(100000);
	int at = 0;
	bool end = false;
	while (!end)
	{
		const int n = std::min(samples - at, 1024);
		if (n > 0)
		{
			signal(vorbis_analysis_buffer(&vd, n), channels, at, n, kind, loud, rate);
			at += n;
		}
		vorbis_analysis_wrote(&vd, std::max(n, 0));
		while (vorbis_analysis_blockout(&vd, &vb) == 1)
		{
			vorbis_analysis(&vb, nullptr);
			vorbis_bitrate_addblock(&vb);
			ogg_packet p;
			while (vorbis_bitrate_flushpacket(&vd, &p))
			{
				if (p.granulepos >= 0) p.granulepos = std::max<ogg_int64_t>(0, p.granulepos + shift);
				w.packet(&p);
				if (p.e_o_s) end = true;
			}
		}
		if (n <= 0) end = true;
	}
	w.pages(true);
	mixed = w.other_page > 0;
	if (w.other && chance(50)) w.noise(false, true);
	vorbis_block_clear(&vb);
	vorbis_dsp_clear(&vd);
	vorbis_comment_clear(&vc);
	vorbis_info_clear(&vi);
	return w.out;
}

// A stream whose headers are random but valid, with packets of random bits
static int ilog(unsigned v) { int n = 0; while (v) ++n, v >>= 1; return n; }

static void name(oggpack_buffer* b, int kind)
{
	oggpack_write(b, kind, 8);
	for (char c : {'v', 'o', 'r', 'b', 'i', 's'}) oggpack_write(b, c, 8);
}

struct RandomBook
{
	int dim, entries;
	bool values;
};

static RandomBook write_book(oggpack_buffer* b, int dim, int entries, bool values)
{
	// Code lengths of a full tree: splits a leaf again and again
	std::vector<int> lengths = {0};
	const int used = std::max(1, chance(70) ? entries : int(1 + below(entries)));
	if (used == 1) lengths[0] = 1 + int(below(3));
	const bool chain = chance(10); // one code of every length: very long ones, that packets end in
	while (int(lengths.size()) < used)
	{
		size_t i = chain && lengths.back() < 31 ? lengths.size() - 1 : chance(70) ? size_t(std::min_element(lengths.begin(), lengths.end()) - lengths.begin()) : below(uint32_t(lengths.size()));
		if (lengths[i] >= 31) continue;
		lengths.push_back(++lengths[i]);
	}
	const bool ordered = used == entries && chance(30);
	lengths.resize(entries, 0);
	for (size_t i = lengths.size(); i > 1; --i) std::swap(lengths[i - 1], lengths[below(uint32_t(i))]);
	if (chance(3)) lengths[0] = 1 + int(below(20)); // most likely no tree
	oggpack_write(b, 0x564342, 24);
	oggpack_write(b, dim, 16);
	oggpack_write(b, entries, 24);
	oggpack_write(b, ordered, 1);
	if (ordered)
	{
		std::sort(lengths.begin(), lengths.end());
		int length = std::max(1, lengths[0]);
		oggpack_write(b, length - 1, 5);
		for (int at = 0; at < entries; ++length)
		{
			const int n = int(std::count(lengths.begin() + at, lengths.end(), length));
			oggpack_write(b, n, ilog(entries - at));
			at += n;
			if (length > 32) break;
		}
	}
	else
	{
		const bool gaps = used < entries || chance(20);
		oggpack_write(b, gaps, 1);
		for (int l : lengths)
		{
			if (gaps) oggpack_write(b, l > 0, 1);
			if (l) oggpack_write(b, l - 1, 5);
		}
	}
	const int kind = values ? 1 + below(2) : 0;
	oggpack_write(b, kind, 4);
	if (kind)
	{
		const uint32_t exponent = 768 + 20 - 10;
		oggpack_write(b, (exponent + below(6)) << 21 | below(chance(50) ? 1 << 14 : 1 << 21) | (chance(70) ? 0x80000000u : 0), 32);
		oggpack_write(b, (exponent + below(4)) << 21 | below(chance(50) ? 1 << 12 : 1 << 21) | (chance(20) ? 0x80000000u : 0), 32);
		const int size = 1 + int(below(8));
		oggpack_write(b, size - 1, 4);
		oggpack_write(b, chance(30), 1);
		int count = entries * dim;
		if (kind == 1)
			for (count = 0;; ++count)
			{
				double p = 1;
				for (int i = 0; i < dim; ++i) p *= count + 1;
				if (p > entries) break;
			}
		for (int i = 0; i < count; ++i) oggpack_write(b, below(1u << size), size);
	}
	return {dim, entries, values};
}

static Bytes made_up()
{
	const int channels = chance(80) ? 1 + int(below(2)) : 1 + int(below(8));
	const int small = 6 + int(below(5)), large = small + int(below(14 - small));
	oggpack_buffer b[3];
	for (auto& o : b) oggpack_writeinit(&o);
	name(&b[0], 1);
	oggpack_write(&b[0], 0, 32);
	oggpack_write(&b[0], channels, 8);
	oggpack_write(&b[0], 44100, 32);
	for (int i = 0; i < 3; ++i) oggpack_write(&b[0], 0, 32);
	oggpack_write(&b[0], small, 4);
	oggpack_write(&b[0], large, 4);
	oggpack_write(&b[0], 1, 1);
	name(&b[1], 3);
	oggpack_write(&b[1], 0, 32);
	oggpack_write(&b[1], 0, 32);
	oggpack_write(&b[1], 1, 1);

	oggpack_buffer* s = &b[2];
	name(s, 5);
	// Books: some for residues with values, some without, and one guide for each residue
	const int residues = 1 + int(below(3)), plain = 1 + int(below(4)), valued = 1 + int(below(5));
	std::vector<RandomBook> books;
	std::vector<int> ways(residues);
	oggpack_write(s, residues + plain + valued - 1, 8);
	for (int& w : ways)
	{
		w = 1 + int(below(6));
		int dim = 1 + int(below(4)), entries = 1;
		for (int i = 0; i < dim; ++i) entries *= w;
		if (chance(20)) entries += int(below(5));
		books.push_back(write_book(s, dim, entries, chance(20)));
	}
	for (int i = 0; i < plain; ++i) books.push_back(write_book(s, 1 + int(below(3)), 1 + int(below(chance(10) ? 3000 : 100)), false));
	for (int i = 0; i < valued; ++i) books.push_back(write_book(s, 1 + int(below(8)), 1 + int(below(chance(10) ? 3000 : 200)), true));
	oggpack_write(s, 0, 6);
	oggpack_write(s, 0, 16);

	const int floors = 1 + int(below(3));
	oggpack_write(s, floors - 1, 6);
	for (int f = 0; f < floors; ++f)
	{
		oggpack_write(s, 1, 16);
		const int groups = int(below(9)), classes = 1 + int(below(4));
		oggpack_write(s, groups, 5);
		int most = -1;
		std::vector<int> group(groups), dims(classes);
		for (int& g : group) oggpack_write(s, g = int(below(classes)), 4), most = std::max(most, g);
		for (int c = 0; c <= most; ++c)
		{
			oggpack_write(s, (dims[c] = 1 + int(below(7))) - 1, 3);
			const int sub = int(below(4));
			oggpack_write(s, sub, 2);
			if (sub) oggpack_write(s, below(uint32_t(books.size())), 8);
			for (int k = 0; k < 1 << sub; ++k) oggpack_write(s, chance(20) ? 0 : 1 + residues + below(plain), 8);
		}
		oggpack_write(s, below(4), 2);
		const int range = std::max(7, chance(70) ? large - 1 : int(7 + below(6)));
		oggpack_write(s, range, 4);
		std::vector<int> posts = {0, 1 << range};
		for (int g : group)
			for (int k = 0; k < dims[g]; ++k)
			{
				int x;
				do x = int(below(1u << range)); while (std::count(posts.begin(), posts.end(), x));
				posts.push_back(x);
				oggpack_write(s, x, range);
			}
	}

	oggpack_write(s, residues - 1, 6);
	for (int r = 0; r < residues; ++r)
	{
		const int kind = int(below(3));
		oggpack_write(s, kind, 16);
		const int most = (1 << large) / 2 * (kind == 2 ? channels : 1);
		const int begin = chance(50) ? 0 : int(below(most / 4));
		oggpack_write(s, begin, 24);
		oggpack_write(s, chance(50) ? most : begin + int(below(most)), 24);
		oggpack_write(s, below(chance(50) ? 8 : 64) + (chance(80) ? 7 : 0), 24);
		oggpack_write(s, ways[r] - 1, 6);
		oggpack_write(s, r, 8);
		int count = 0;
		for (int w = 0; w < ways[r]; ++w)
		{
			const int stages = int(chance(60) ? below(8) : below(256));
			oggpack_write(s, stages & 7, 3);
			oggpack_write(s, stages > 7, 1);
			if (stages > 7) oggpack_write(s, stages >> 3, 5);
			count += __builtin_popcount(stages);
		}
		for (int i = 0; i < count; ++i) oggpack_write(s, residues + plain + below(valued), 8);
	}

	const int maps = 1 + int(below(2));
	oggpack_write(s, maps - 1, 6);
	for (int m = 0; m < maps; ++m)
	{
		oggpack_write(s, 0, 16);
		const int groups = chance(60) ? 1 : 1 + int(below(3));
		oggpack_write(s, groups > 1, 1);
		if (groups > 1) oggpack_write(s, groups - 1, 4);
		const int pairs = channels > 1 && chance(70) ? 1 + int(below(channels)) : 0;
		oggpack_write(s, pairs > 0, 1);
		if (pairs) oggpack_write(s, pairs - 1, 8);
		for (int i = 0; i < pairs; ++i)
		{
			const int a = int(below(channels)), c = (a + 1 + int(below(channels - 1))) % channels;
			oggpack_write(s, a, ilog(channels - 1));
			oggpack_write(s, c, ilog(channels - 1));
		}
		oggpack_write(s, 0, 2);
		if (groups > 1)
			for (int c = 0; c < channels; ++c) oggpack_write(s, below(groups), 4);
		for (int g = 0; g < groups; ++g)
		{
			oggpack_write(s, 0, 8);
			oggpack_write(s, below(floors), 8);
			oggpack_write(s, below(residues), 8);
		}
	}
	const int modes = 1 + int(below(5));
	oggpack_write(s, modes - 1, 6);
	std::vector<int> longs;
	for (int m = 0; m < modes; ++m)
	{
		longs.push_back(int(below(2)));
		oggpack_write(s, longs[m], 1);
		oggpack_write(s, 0, 16);
		oggpack_write(s, 0, 16);
		oggpack_write(s, below(maps), 8);
	}
	oggpack_write(s, 1, 1);

	Writer w(int(rnd()), chance(10));
	ogg_packet h[3] = {};
	for (int i = 0; i < 3; ++i)
	{
		h[i].packet = oggpack_get_buffer(&b[i]);
		h[i].bytes = oggpack_bytes(&b[i]);
		h[i].b_o_s = i == 0;
		h[i].packetno = i;
	}
	w.headers(h);
	const int packets = int(below(120));
	ogg_int64_t granule = 0;
	int last = 0;
	for (int i = 0; i < packets; ++i)
	{
		oggpack_buffer o;
		oggpack_writeinit(&o);
		oggpack_write(&o, chance(1), 1);
		const int mode = int(below(modes)), size = 1 << (longs[mode] ? large : small);
		oggpack_write(&o, mode, ilog(modes - 1));
		const int bytes = chance(5) ? int(below(4)) : int(below(chance(50) ? 200 : 3000));
		// Some end in equal bits, which are the longest codes
		const int random = chance(30) ? int(below(20)) : bytes, tail = chance(50) ? 255 : 0;
		for (int k = 0; k < bytes; ++k) oggpack_write(&o, k < random ? rnd() & 255 : tail, 8);
		if (last) granule += (last + size) / 4;
		last = size;
		ogg_packet p = {};
		p.packet = oggpack_get_buffer(&o);
		p.bytes = oggpack_bytes(&o);
		p.e_o_s = i == packets - 1;
		p.granulepos = granule - (p.e_o_s ? below(100) : 0);
		p.packetno = 3 + i;
		w.packet(&p);
		oggpack_writeclear(&o);
	}
	w.pages(true);
	mixed = w.other_page > 0;
	for (auto& o : b) oggpack_writeclear(&o);
	return w.out;
}

// ---- damage ----

struct Place
{
	size_t at, header, size;
};
static std::vector<Place> places(const Bytes& f)
{
	std::vector<Place> list;
	for (size_t i = 0; i + 27 <= f.size();)
	{
		if (memcmp(&f[i], "OggS", 4)) break;
		size_t size = 27 + f[i + 26];
		const size_t header = size;
		for (size_t k = 0; k < f[i + 26] && i + 27 + k < f.size(); ++k) size += f[i + 27 + k];
		if (i + size > f.size()) break; // cut short by an earlier damage
		list.push_back({i, header, size});
		i += size;
	}
	return list;
}
static void sign(Bytes& f, const Place& p)
{
	ogg_page page = {&f[p.at], int(p.header), &f[p.at + p.header], int(p.size - p.header)};
	ogg_page_checksum_set(&page);
}

static void damage(Bytes& f)
{
	const std::vector<Place> list = places(f);
	if (list.size() < 3) return;
	const size_t first_sound = std::min<size_t>(list.size() - 1, 2);
	const Place p = list[chance(90) ? first_sound + below(uint32_t(list.size() - first_sound)) : below(uint32_t(list.size()))];
	switch (below(10))
	{
	case 0: // a wrong checksum
		f[p.at + below(uint32_t(p.size))] ^= 1 << below(8);
		break;
	case 1: // a lost page
		f.erase(f.begin() + p.at, f.begin() + p.at + p.size);
		break;
	case 2: // the end is missing
		f.resize(p.at + below(uint32_t(p.size)));
		break;
	case 3: // rubbish in between, with letters that look like a page
	{
		Bytes junk(below(chance(20) ? 200000 : 3000));
		for (unsigned char& c : junk) c = chance(3) ? 'O' : (unsigned char)rnd();
		f.insert(f.begin() + p.at, junk.begin(), junk.end());
		break;
	}
	case 4: // wrong data with the right checksum
	case 5:
		if (p.size > p.header)
			for (int i = 1 + int(below(20)); i; --i) f[p.at + p.header + below(uint32_t(p.size - p.header))] = (unsigned char)rnd();
		sign(f, p);
		break;
	case 6: // a wrong position or mark
	{
		unsigned char* g = &f[p.at + 6];
		const int kind = int(below(5));
		if (kind == 0) memset(g, 255, 8);
		if (kind == 1) memset(g, 0, 8);
		if (kind == 2) g[below(3)] ^= rnd();
		if (kind == 3) f[p.at + 5] ^= 1 << below(3);
		if (kind == 4) f[p.at + 18] ^= 1 << below(3);
		sign(f, p);
		break;
	}
	case 7: // a page twice
	{
		const Bytes copy(f.begin() + p.at, f.begin() + p.at + p.size);
		f.insert(f.begin() + p.at, copy.begin(), copy.end());
		break;
	}
	case 8: // two pages change places
	{
		const Bytes copy(f.begin() + p.at, f.begin() + p.at + p.size);
		f.erase(f.begin() + p.at, f.begin() + p.at + p.size);
		const size_t to = list[below(uint32_t(list.size() - 1))].at;
		f.insert(f.begin() + std::min(to, f.size()), copy.begin(), copy.end());
		break;
	}
	case 9: // something behind the end
		for (int i = int(below(100000)); i; --i) f.push_back((unsigned char)rnd());
	}
}

static Bytes make_file(std::string& what)
{
	Bytes f;
	if (chance(30))
	{
		f = made_up();
		what = mixed ? "made up, with another stream" : "made up";
	}
	else
	{
		static const int rates[] = {8000, 11025, 16000, 22050, 32000, 48000};
		const int rate = chance(80) ? 44100 : rates[below(6)], channels = chance(90) ? 1 + int(below(2)) : 3 + int(below(4));
		const int samples = chance(5) ? int(below(3000)) : int(below(chance(20) ? 500000 : 60000));
		const float quality = float(int(below(12)) - 1) / 10.f;
		const int kind = int(below(32));
		f = encoded(channels, rate, quality, samples, kind, chance(20) ? 3.f : .8f);
		char text[100];
		sprintf(text, "%d channels, %d Hz, quality %.1f, %d samples", channels, rate, quality, samples);
		what = text;
		if (mixed) what += ", with another stream";
		for (int more = 0; more < 4 && chance(more ? 40 : 10); ++more)
		{
			const Bytes next = encoded(channels, rate, .3f, 5000 + int(below(chance(20) ? 200000 : 3000)), 1, .8f);
			f.insert(f.end(), next.begin(), next.end());
			what += ", another sound";
		}
	}
	if (chance(35))
		for (int i = 1 + int(below(3)); i; --i) damage(f), what += ", damaged";
	return f;
}

// ---- comparing ----

struct Step
{
	char what; // 's' or 'r'
	int64_t a;
	int64_t result, tell;
	Bytes data;
};

// The same rows of reads and seeks for both, made before
struct Order
{
	char what;
	int64_t a;
};

static std::vector<Order> orders(int64_t total, int channels)
{
	std::vector<Order> list;
	const int frame = 2 * channels;
	const int64_t bytes = std::max<int64_t>(0, std::min<int64_t>(total, 1 << 21)) * frame;
	const int line = chance(50) ? 65536 : 8192;
	// 'l': a line of the engine's cache, decoded as CSoundRender_Source::decompress does
	if (chance(70))
		for (int64_t at = 0; at < bytes; at += line) list.push_back({'l', at / line << 24 | line});
	const int more = int(below(12));
	for (int i = 0; i < more; ++i)
	{
		if (chance(40))
			list.push_back({'l', int64_t(below(uint32_t(bytes / line + 1))) << 24 | line});
		else if (chance(60))
			list.push_back({'s', chance(5) ? int64_t(-1) : chance(10) ? total : chance(10) ? total + 1 : total > 0 ? int64_t(rnd()) % (total + 1) : 0});
		else
			for (int k = int(below(10)); k; --k) list.push_back({'r', chance(5) ? int64_t(below(8)) : int64_t(1 + below(chance(50) ? 9000 : 100000))});
	}
	return list;
}

template <class Seek, class Read, class Tell>
static std::vector<Step> play(const std::vector<Order>& list, int64_t total, int channels, Seek seek, Read read, Tell tell)
{
	std::vector<Step> steps;
	const auto do_seek = [&](int64_t to) { const int r = seek(to); steps.push_back({'s', to, r, tell(), {}}); };
	const auto do_read = [&](int64_t most) {
		Bytes data(most);
		const int r = read(data.data(), int(most));
		data.resize(r > 0 ? r : 0);
		steps.push_back({'r', most, r, tell(), std::move(data)});
		return r;
	};
	for (const Order& o : list)
	{
		if (o.what == 's') do_seek(o.a);
		if (o.what == 'r') do_read(o.a);
		if (o.what == 'l')
		{
			const uint32_t size = o.a & 0xffffff, at = uint32_t(o.a >> 24) * size / 2 / channels;
			const uint32_t end = uint32_t(total * 2 * channels);
			const int left = int(std::min(end - at, size));
			if (uint32_t(tell()) != at) do_seek(at);
			for (int done = 0; done < left;)
			{
				const int r = do_read(left - done);
				if (r <= 0) break;
				done += r;
			}
		}
	}
	return steps;
}

struct Phase
{
	int rust;
	uint64_t steps, bytes;
	char text[400];
};

// 0: the same, 1: different, 2: left to the C, 3: neither opens it
static int scene(uint32_t seed, Phase* phase)
{
	rng = seed * 0x9e3779b97f4a7c15ull;
	std::string what;
	const Bytes file = make_file(what);
	if (file.empty()) return 3;
	if (const char* save = getenv("SAVE"))
	{
		FILE* f = fopen(save, "wb");
		fwrite(file.data(), 1, file.size(), f);
		fclose(f);
	}
	int bad = 0;
	const auto different = [&](const char* where, int64_t a, int64_t b) {
		if (bad && what.find("damaged") != std::string::npos) return 2; // several sounds, and damaged
		snprintf(phase->text, sizeof(phase->text), "%s: C %lld, Rust %lld (%s)", where, (long long)a, (long long)b, what.c_str());
		return 1;
	};

	snprintf(phase->text, sizeof(phase->text), "%s", what.c_str());
	Reader reader = {&file, 0};
	OggVorbis_File vf;
	const int opened = ov_open_callbacks(&reader, &vf, nullptr, 0, callbacks);
	std::vector<Step> expected;
	std::vector<Order> list;
	XrRsVorbisInfo c = {};
	std::string comment;
	if (!opened)
	{
		const vorbis_info* vi = ov_info(&vf, 0);
		const vorbis_comment* vc = ov_comment(&vf, 0); // in the engine it was that of any sound in the file
		c = {vi->channels, vi->rate, ov_pcm_total(&vf, -1), uint32_t(vc->comments), 0, nullptr};
		if (vc->comments) comment.assign(vc->user_comments[0], vc->comment_lengths[0]);
		list = orders(c.samples, c.channels);
		// Where the C is in several sounds before the first seek is any place. The engine always goes to one first.
		if (vf.links > 1) list.insert(list.begin(), {'s', 0});
		expected = play(list, c.samples, c.channels, [&](int64_t to) { return ov_pcm_seek(&vf, to); },
			[&](unsigned char* out, int n) { int section; return ov_read(&vf, (char*)out, n, 0, 2, 1, &section); },
			[&] { return ov_pcm_tell(&vf); });
	}
	ov_clear(&vf);

	phase->rust = 1;
	XrRsVorbisInfo r = {};
	XrRsVorbis* rs = xr_rs_vorbis_open(file.data(), uint32_t(file.size()), &r, &bad);
	if (!rs)
	{
		if (!bad)
		{
			snprintf(phase->text, sizeof(phase->text), "%s", what.c_str());
			return 2;
		}
		return opened ? 3 : different("open", opened, -1);
	}
	// The Rust plays the sounds in front of one that the C does not take, which then takes none.
	if (opened && bad) return xr_rs_vorbis_close(rs), 2;
	if (opened) return different("open", opened, 0);
	if (c.channels != r.channels || c.rate != r.rate) return different("channels or rate", c.rate, r.rate);
	if (c.samples != r.samples) return different("samples", c.samples, r.samples);
	if (c.comments != r.comments || comment != std::string((const char*)r.comment, r.comment_len)) return different("comments", c.comments, r.comments);
	const std::vector<Step> got = play(list, c.samples, c.channels, [&](int64_t to) { return xr_rs_vorbis_seek(rs, to); },
		[&](unsigned char* out, int n) { return xr_rs_vorbis_read(rs, out, uint32_t(n)); }, [&] { return xr_rs_vorbis_tell(rs); });
	xr_rs_vorbis_close(rs);
	for (size_t i = 0; i < std::min(expected.size(), got.size()); ++i)
	{
		const Step &x = expected[i], &y = got[i];
		char where[100];
		sprintf(where, "step %zu of %zu, %c %lld", i, expected.size(), x.what, (long long)x.a);
		if (x.what != y.what || x.a != y.a) return different((where + std::string(" is another step")).c_str(), x.a, y.a);
		// A sound that is so short that it is on the page of its headers, with others behind it: the C goes on with those.
		if (bad && x.what == 's' && y.result == -129) return 2;
		if (x.result != y.result) return different(where, x.result, y.result);
		if (x.tell != y.tell) return different((where + std::string(" position")).c_str(), x.tell, y.tell);
		for (size_t k = 0; k + 1 < x.data.size(); k += 2)
			if (memcmp(&x.data[k], &y.data[k], 2))
				return different((where + (" sample " + std::to_string(k / 2))).c_str(), int16_t(x.data[k] | x.data[k + 1] << 8), int16_t(y.data[k] | y.data[k + 1] << 8));
		phase->steps++;
		// Codebooks that make no sense: after the first failure the C goes on with those it has not set up.
		if (x.result == OV_EBADLINK) return 0;
		phase->bytes += x.data.size();
	}
	if (expected.size() != got.size()) return different("number of steps", int64_t(expected.size()), int64_t(got.size()));
	return 0;
}

static int scenes(uint32_t count, uint32_t first)
{
	Phase* phase = (Phase*)mmap(nullptr, sizeof(Phase), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	uint64_t steps = 0, bytes = 0;
	uint32_t same = 0, bad = 0, left = 0, broken = 0, neither = 0;
	for (uint32_t seed = first; seed < first + count; ++seed)
	{
		*phase = {};
		fflush(stdout);
		const pid_t child = fork();
		if (!child)
		{
			alarm(8);
			_exit(scene(seed, phase));
		}
		int status;
		waitpid(child, &status, 0);
		steps += phase->steps;
		bytes += phase->bytes;
		if (!WIFEXITED(status) || WEXITSTATUS(status) > 3)
		{
			// Damaged files can make the C crash or go on for ever. Then there is nothing to compare.
			if (!phase->rust) { ++broken; if (getenv("VERBOSE")) printf("seed %u: the C stopped with %d (%s)\n", seed, status, phase->text); }
			else ++bad, printf("seed %u: DIFFERENT: the Rust stopped with %d\n", seed, status);
		}
		else if (WEXITSTATUS(status) == 0) ++same;
		else if (WEXITSTATUS(status) == 1) ++bad, printf("seed %u: DIFFERENT: %s\n", seed, phase->text);
		else if (WEXITSTATUS(status) == 2) { ++left; if (getenv("VERBOSE")) printf("seed %u: left to the C: %s\n", seed, phase->text); }
		else ++neither;
	}
	printf("%u files: %u the same (%llu reads and seeks, %.1f million samples), %u DIFFERENT, %u that neither opens, %u left to the C, "
	       "%u where the C itself crashed\n",
	       count, same, (unsigned long long)steps, double(bytes) / 2e6, bad, neither, left, broken);
	return bad != 0;
}

// ---- speed ----

static int bench(int runs)
{
	using clock = std::chrono::steady_clock;
	const auto ms = [](clock::duration d) { return std::chrono::duration<double, std::milli>(d).count(); };
	for (int channels = 1; channels <= 2; ++channels)
		for (float quality : {.1f, .5f})
		{
			rng = 1;
			const Bytes file = encoded(channels, 44100, quality, 44100 * 20, 7, .8f, true);
			// Least of several runs: opening, decoding it all in lines of 64 KB, 100 seeks with a line each
			double best[2][3];
			for (auto& b : best) for (double& t : b) t = 1e9;
			Bytes out(65536);
			for (int run = 0; run < runs; ++run)
			{
				uint32_t places[100];
				for (uint32_t& p : places) p = below(44100 * 19);
				Reader reader = {&file, 0};
				OggVorbis_File vf;
				int section;
				auto t = clock::now();
				ov_open_callbacks(&reader, &vf, nullptr, 0, callbacks);
				best[0][0] = std::min(best[0][0], ms(clock::now() - t));
				t = clock::now();
				while (ov_read(&vf, (char*)out.data(), 65536, 0, 2, 1, &section) > 0) {}
				best[0][1] = std::min(best[0][1], ms(clock::now() - t));
				t = clock::now();
				for (uint32_t p : places)
				{
					ov_pcm_seek(&vf, p);
					for (int done = 0; done < 65536;) { const int r = ov_read(&vf, (char*)out.data() + done, 65536 - done, 0, 2, 1, &section); if (r <= 0) break; done += r; }
				}
				best[0][2] = std::min(best[0][2], ms(clock::now() - t));
				ov_clear(&vf);

				XrRsVorbisInfo info;
				int bad;
				t = clock::now();
				XrRsVorbis* rs = xr_rs_vorbis_open(file.data(), uint32_t(file.size()), &info, &bad);
				best[1][0] = std::min(best[1][0], ms(clock::now() - t));
				t = clock::now();
				while (xr_rs_vorbis_read(rs, out.data(), 65536) > 0) {}
				best[1][1] = std::min(best[1][1], ms(clock::now() - t));
				t = clock::now();
				for (uint32_t p : places)
				{
					xr_rs_vorbis_seek(rs, p);
					for (int done = 0; done < 65536;) { const int r = xr_rs_vorbis_read(rs, out.data() + done, 65536 - done); if (r <= 0) break; done += r; }
				}
				best[1][2] = std::min(best[1][2], ms(clock::now() - t));
				xr_rs_vorbis_close(rs);
			}
			printf("%d channel(s), quality %.1f, 20 s, %zu KB: open C %.3f ms, Rust %.3f ms; decode all C %.2f ms, Rust %.2f ms; "
			       "100 seeks with 64 KB each C %.1f ms, Rust %.1f ms\n",
			       channels, quality, file.size() / 1024, best[0][0], best[1][0], best[0][1], best[1][1], best[0][2], best[1][2]);
		}
	return 0;
}

int main(int argc, char** argv)
{
	const std::string what = argc > 1 ? argv[1] : "scenes";
	if (what == "bench") return bench(argc > 2 ? atoi(argv[2]) : 15);
	const uint32_t count = argc > 2 ? uint32_t(atoi(argv[2])) : 1000, first = argc > 3 ? uint32_t(atoi(argv[3])) : 1;
	return scenes(count, first);
}
