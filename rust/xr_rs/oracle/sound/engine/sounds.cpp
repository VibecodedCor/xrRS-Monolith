// Makes the sound files for the rig, with the encoder of the repository's libvorbis.
//     sounds <folder> <first> <count>
// The name says what is special about a file: good_, rate_ (not the engine's sample rate), near_ (its distances
// stop the game) and none_ (no Ogg Vorbis; stops the game too).
extern "C" {
#include <vorbis/vorbisenc.h>
}
#include <algorithm>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <vector>

static uint64_t state;
static uint32_t rnd()
{
	state ^= state << 13;
	state ^= state >> 7;
	state ^= state << 17;
	return uint32_t(state >> 16);
}
static uint32_t below(uint32_t n) { return rnd() % n; }
static bool chance(uint32_t n) { return below(n) == 0; }
static float unit() { return float(rnd() & 0xffffff) / 16777216.f; }
static float between(float a, float b) { return a + (b - a) * unit(); }

typedef std::vector<uint8_t> Bytes;
static void put(Bytes& f, uint32_t v) { f.insert(f.end(), (uint8_t*)&v, (uint8_t*)&v + 4); }
static void put(Bytes& f, float v) { f.insert(f.end(), (uint8_t*)&v, (uint8_t*)&v + 4); }

// The game's data in the first comment
static Bytes comment(bool too_near)
{
	static const uint32_t types[] = {0, 0x08000080, 0x80200000, 0x20008000};
	Bytes c;
	const uint32_t version = chance(12) ? below(9) : 1 + below(3);
	put(c, too_near ? 3u : version);
	const float near_to = chance(8) ? 0.f : between(0.1f, 20.f);
	put(c, near_to);
	put(c, too_near ? 0.05f : near_to + between(1.f, 150.f));
	if (too_near || version != 1) put(c, chance(4) ? unit() * 2.f : 1.f);
	put(c, types[below(4)]);
	put(c, between(0.1f, 100.f));
	put(c, rnd());
	return c;
}

static void write(FILE* f, const ogg_page& p)
{
	fwrite(p.header, 1, p.header_len, f);
	fwrite(p.body, 1, p.body_len, f);
}

int main(int argc, char** argv)
{
	if (argc < 4) return 2;
	const int first = atoi(argv[2]), count = atoi(argv[3]);
	for (int i = first; i < first + count; ++i)
	{
		state = uint64_t(i) * 0x9E3779B97F4A7C15ull + 1;
		rnd();
		const int kind = i < 8 ? 0 : int(below(40));
		const char* const name = kind == 1 ? "rate" : kind == 2 ? "near" : kind == 3 ? "none" : "good";
		char path[1024];
		snprintf(path, sizeof(path), "%s/%s_%03d.ogg", argv[1], name, i);
		FILE* f = fopen(path, "wb");
		if (kind == 3)
		{
			for (int k = int(below(9000)); k; --k) fputc(int(rnd() & 255), f);
			fclose(f);
			continue;
		}
		// Lengths around those of a line in the cache (6910 samples of mono) and of a voice's buffers
		static const int lengths[] = {1, 3000, 20000, 100000, 441000, 800000};
		const int samples = chance(8) ? 6910 * int(1 + below(3)) : 1 + int(below(lengths[below(6)]));
		const int channels = chance(6) ? 2 : 1, rate = kind == 1 ? 22050 : 44100;

		vorbis_info vi;
		vorbis_info_init(&vi);
		if (vorbis_encode_init_vbr(&vi, channels, rate, float(below(8)) / 10.f)) return 1;
		vorbis_comment vc;
		vorbis_comment_init(&vc);
		if (kind == 2 || !chance(12))
		{
			// It has zeros in it, so not through vorbis_comment_add
			const Bytes data = comment(kind == 2);
			vc.comments = 1;
			vc.user_comments = (char**)calloc(2, sizeof(char*));
			vc.comment_lengths = (int*)calloc(2, sizeof(int));
			vc.user_comments[0] = (char*)calloc(data.size() + 1, 1);
			memcpy(vc.user_comments[0], data.data(), data.size());
			vc.comment_lengths[0] = int(data.size());
		}
		vorbis_dsp_state vd;
		vorbis_block vb;
		vorbis_analysis_init(&vd, &vi);
		vorbis_block_init(&vd, &vb);
		ogg_stream_state os;
		ogg_stream_init(&os, int(rnd()));
		ogg_packet h[3], p;
		ogg_page page;
		vorbis_analysis_headerout(&vd, &vc, &h[0], &h[1], &h[2]);
		for (ogg_packet& x : h) ogg_stream_packetin(&os, &x);
		while (ogg_stream_flush(&os, &page)) write(f, page);
		const float tone = between(80.f, 4000.f), noise = unit() * .3f;
		for (int at = 0; at <= samples;)
		{
			const int n = std::min(samples - at, 4096);
			if (n)
			{
				float** pcm = vorbis_analysis_buffer(&vd, n);
				for (int c = 0; c < channels; ++c)
					for (int k = 0; k < n; ++k) pcm[c][k] = sinf(float(at + k) / 44100.f * tone * float(c + 1)) * .7f + (unit() - .5f) * noise;
			}
			vorbis_analysis_wrote(&vd, n);
			at += n ? n : 1;
			while (vorbis_analysis_blockout(&vd, &vb) == 1)
			{
				vorbis_analysis(&vb, nullptr);
				vorbis_bitrate_addblock(&vb);
				while (vorbis_bitrate_flushpacket(&vd, &p))
				{
					ogg_stream_packetin(&os, &p);
					while (ogg_stream_pageout(&os, &page)) write(f, page);
				}
			}
			if (!n) break;
		}
		while (ogg_stream_flush(&os, &page)) write(f, page);
		fclose(f);
		ogg_stream_clear(&os);
		vorbis_block_clear(&vb);
		vorbis_dsp_clear(&vd);
		vorbis_info_clear(&vi);
	}
}
