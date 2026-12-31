// Random settings, shaders and files on disk, for the C++ and for the engine's build with Rust in it. What they give the
// compiler, what they make, write and say must be the same every time.
//
//     ./shader_compile_rig [rounds] [seed]
#include "scene.h"

Settings now = {};
Disk* disk;
FilesStub TheFiles;

static u64 g_state;
static u32 rnd()
{
	g_state += 0x9E3779B97F4A7C15ull;
	u64 z = g_state;
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return u32((z ^ (z >> 31)) >> 32);
}
static u32 below(u32 n) { return n ? rnd() % n : 0; }

u32 sum_of(const void* data, u32 size, u32 start)
{
	u32 h = start * 16777619u ^ 0x811C9DC5u;
	for (u32 i = 0; i < size; ++i) h = (h ^ ((const u8*)data)[i]) * 16777619u;
	return h;
}

// Stands in for the compiler: its code says what it was given. A text with "bad" in it does not compile.
HRESULT Compile(const void* text, size_t size, const char* file, const D3D_SHADER_MACRO* defines, ID3DInclude* include, const char* entry, const char* target, u32 flags, u32 effect, ID3DBlob** code, ID3DBlob** errors)
{
	const std::string t((const char*)text, size);
	std::string all = std::string(file) + "|" + entry + "|" + target + "|" + std::to_string(flags) + "|" + std::to_string(effect);
	for (; defines->Name; ++defines) all += std::string("|") + defines->Name + "=" + defines->Definition;
	if (defines->Definition) abort();
	std::vector<const void*> open;
	for (size_t at = 0; (at = t.find('<', at)) != std::string::npos; ++at)
	{
		const std::string name = t.substr(at + 1, t.find('>', at) - at - 1);
		const void* data = nullptr;
		u32 n = 0;
		const HRESULT hr = include->Open(D3D_INCLUDE_LOCAL, name.c_str(), text, &data, &n);
		all += "|include " + name + " " + std::to_string(hr);
		if (hr < 0) continue;
		if (((const char*)data)[n]) abort(); // ends with a zero
		all += " " + std::string((const char*)data, n);
		open.push_back(data);
	}
	for (const void* data : open) if (include->Close(data) != D3D_OK) abort();
	disk->log.push_back("compiled " + all);
	ID3DBlob** to = code;
	HRESULT result = 0;
	if (t.find("bad") != std::string::npos)
	{
		result = E_FAIL + 5;
		to = t.find("silent") != std::string::npos ? nullptr : errors;
		all = "line 7: it is bad";
		all.push_back(0);
	}
	if (to) ++g_blobs, *to = new ID3DBlob, (*to)->content = all;
	return result;
}

static u32 g_refuse; // now and then Direct3D does not take the code
HRESULT answer_to(const void* code, size_t size)
{
	const u32 sum = sum_of(code, u32(size), 7);
	return sum % 16 == g_refuse ? E_FAIL : sum % 16 == g_refuse + 1 ? 1 : 0;
}
HRESULT made(char kind, const void* code, size_t size)
{
	disk->log.push_back(make_text("made %c %u %08x", kind, u32(size), sum_of(code, u32(size), 7)));
	return 0;
}
// As the C++ from before made it, but that nothing can be learned of the shader: that gives it the answer.
HRESULT create_shader(const char* target, const u32* code, u32 size, const char* name, void*& result, bool disasm)
{
	const char kind = target[0];
	made(kind, code, size);
	const HRESULT answer = answer_to(code, size);
	if (kind == 'v' || kind == 'p' || kind == 'g')
	{
		disk->log.push_back(make_text("! %cS: %s", kind - 'a' + 'A', name));
		disk->log.push_back(make_text("! D3DReflectShader hr == 0x%08x", answer));
	}
	else disk->log.push_back(make_text("! D3DReflectShader %s hr == 0x%08x", name, answer));
	if (disasm) disk->log.push_back(make_text("shown %c %s %u", kind, name, size));
	return answer;
}

static float fraction(float most) { return below(6) ? below(u32(most * 4)) / 4.f : below(2) ? -1.f : most + below(3); }
static void settings()
{
	auto& o = now.o;
	static const u32 sizes[] = {1536, 2048, 4096, 8192, 10240, 16384, 512, 0};
	const auto bit = [] { return below(2); };
	o.smapsize = sizes[below(8)];
	o.fp16_filter = o.fp16_blend = o.HW_smap = o.HW_smap_PCF = true; o.HW_smap_FETCH4 = false; o.sjitter = bit(); o.Tshadows = bit();
	o.sunfilter = false; o.sunstatic = bit(); o.forceskinw = bit(); o.ssao_blur_on = bit(); o.ssao_hdao = !below(3); o.ssao_hbao = bit(); o.ssao_half_data = bit();
	o.hbao_vectorized = bit(); o.dx10_msaa = bit(); o.advancedpp = !!below(4); o.dx10_sm4_1 = bit(); o.dx10_minmax_sm = below(4); o.dx10_msaa_samples = 1 << below(4);
	o.dx10_msaa_opt = bit(); o.dx10_msaa_alphatest = below(4); o.disasm = !below(8);
	now.raster = 4; // of a card with Direct3D 11, the only ones there are
	now.vtf = 1;
	static const u32 vendors[] = {0x1002, 0x10DE, 0x8086};
	now.vendor = vendors[below(3)];
	now.level = below(40) ? below(2) ? D3D_FEATURE_LEVEL_11_0 : D3D_FEATURE_LEVEL_11_1 : below(2) ? D3D_FEATURE_LEVEL_12_0 : D3D_FEATURE_LEVEL_10_1;
	now.skinning = -1; // only models say more, in Rust (engine.rs, for_model)
	now.bus = below(3) ? below(12) : below(200);
	now.anomaly.flags = rnd();
	now.ls.flags = rnd();
	now.device2.flags = below(4) ? 0 : ~0u;
	now.shafts_mode = below(3);
	now.shafts = below(5); now.ssao = below(6); now.sun = below(5); now.smaa = below(5);
	now.rain = {9, 9, 9, fraction(3)};
	now.grass = {9, fraction(16), 9, 9};
	now.water = {fraction(5), fraction(4), 9, 9};
	now.sss = {fraction(26), fraction(14), 9, 9};
	now.ssr = int(below(9)) - 2; now.il = int(below(70)) - 2; now.ao = int(below(12)) - 1; now.pom = int(below(4)) - 1; now.terrain = int(below(4)) - 1;
}

struct Outcome { HRESULT result = 0; std::string stopped; };
template <class F> static Outcome run(Disk& d, F f)
{
	Outcome r;
	disk = &d;
	d.log.clear();
	try { r.result = f(); }
	catch (Stopped& s) { r.stopped = s.why; }
	return r;
}

int main(int argc, char** argv)
{
	const u32 rounds = argc > 1 ? atoi(argv[1]) : 1000, seed = argc > 2 ? atoi(argv[2]) : 1;
	static const char* const texts[] = {"float4 main <common.h> <only_here.h>", "a shader", "bad", "bad silent <none.h>", "", "<common.h><common.h><empty.h>"};
	static const char* const kinds[] = {"vs_2_0", "ps_2_0", "gs_4_0", "cs_5_0", "hs_5_0", "ds_5_0"};
	static const char* const names[] = {"deffer_base", "hud\\visor", "a(3)"};
	u64 compared = 0, differ = 0;
	std::map<std::string, u64> seen;
	const auto differs = [&](u32 n, const char* what)
	{
		if (++differ <= 10) printf("DIFFERS: round %u: %s\n", n, what);
	};
	for (u32 n = 0; n < rounds; ++n)
	{
		g_state = (u64(seed) << 32) + n;
		_mm_setcsr(n & 1 ? 0x9fc0 : 0x1f80);
		settings();
		g_refuse = below(16);
		Job job;
		job.name = names[below(3)];
		job.text = texts[below(6)];
		job.size = strlen(job.text);
		job.entry = below(5) ? "main" : "main_other";
		job.target = kinds[below(6)];
		static const D3D_SHADER_MACRO options[] = {{"USE_TDETAIL", "1"}, {"USE_LM_HEMI", "1"}, {"TESS_HM", "1"}};
		for (u32 i = below(4); i--;) job.options.push_back(options[i]);

		Disk disks[2];
		disks[0].files = {{"$game_shaders$:\\r3\\common.h", "of this renderer"}, {"$game_shaders$:\\common.h", "of all"}, {"$game_shaders$:\\only_here.h", "of all, only"},
			{"$game_shaders$:\\r3\\empty.h", ""}};
		disks[1].files = disks[0].files;
		Outcome a, b;
		// Again and again: the first makes a file that the others can use
		for (u32 step = 0; step < 4; ++step)
		{
			if (step)
			{
				// Something happens to the files
				std::string made;
				for (auto& f : disks[0].files) if (f.first.compare(0, 14, "$game_shaders$")) made = f.first;
				const u32 what = below(9);
				if (!made.empty())
				{
					std::string content = disks[0].files[made];
					const size_t slash = made.rfind('\\');
					const std::string key = made.substr(slash + 1);
					if (what == 0 && !content.empty()) content[below(content.size())] ^= 1;
					if (what == 1) content.resize(below(content.size()));
					if (what == 2) content.resize(below(10));
					if (what >= 3 && what <= 6) // it comes with the game
					{
						const std::string from = "$app_data_root$:\\shaders_cache\\r4\\";
						std::string name = "$game_shaders$:\\r3\\objects\\r4\\" + made.substr(from.size());
						const size_t start = name.size() - key.size();
						if (what == 4) for (u32 i = below(9); i--;) name[start + below(key.size())] = '_';
						if (what == 5) name[start + below(key.size())] ^= 1;
						if (what == 6 && !below(4)) name += "0";
						std::string other = name;
						other[start + below(key.size())] = '9';
						std::string old = content.size() > 4 ? content.substr(4) : content;
						if (!below(6) && !old.empty()) old[below(old.size())] ^= 1;
						if (!below(12)) old.resize(below(5));
						// Only the folder itself counts. The name is too short, which stops the game if it is looked at
						const std::string below_it = name.substr(0, start) + "a\\0";
						for (Disk& d : disks)
						{
							d.files[other] = "of other settings";
							d.files[name] = old;
							d.files[below_it] = "in a folder below it";
							if (what == 3) d.files.erase(made);
						}
					}
					if (what <= 2) for (Disk& d : disks) d.files[made] = content;
				}
				if (what == 7) job.text = texts[below(6)], job.size = strlen(job.text); // somebody changed the shader
				if (what == 8) settings();
			}
			a = run(disks[0], [&] { return plain_compile(job); });
			g_blobs = 0;
			b = run(disks[1], [&] { return engine_compile(job); });
			if (a.stopped != b.stopped) differs(n, (a.stopped + " / " + b.stopped).c_str());
			if (a.result != b.result) differs(n, "result");
			if (g_blobs) differs(n, "memory of the compiler is not given back");
			if (disks[1].open && b.stopped.empty()) differs(n, "files are left open");
			disks[0].open = disks[1].open = 0;
			if (disks[0].log != disks[1].log)
			{
				differs(n, "log");
				if (differ <= 3)
					for (size_t i = 0; i < std::max(disks[0].log.size(), disks[1].log.size()); ++i)
						for (Disk& d : disks) printf("  %s\n", i < d.log.size() ? d.log[i].c_str() : "-");
			}
			if (disks[0].files != disks[1].files) differs(n, "files");
			compared += disks[0].log.size() + disks[0].files.size() + 2;
			++seen[a.stopped.empty() ? "went on" : a.stopped.substr(0, 9)];
			for (auto& l : disks[0].log) ++seen[l[0] == '!' ? "does not compile" : l.substr(0, l.find(' '))];
		}
	}
	for (auto& s : seen) printf("%s: %llu times\n", s.first.c_str(), (unsigned long long)s.second);
	printf("seed %u: %llu things compared, %llu differ\n", seed, (unsigned long long)compared, (unsigned long long)differ);
	return differ != 0;
}
