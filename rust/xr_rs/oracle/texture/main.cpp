// Makes folders of texture descriptions, whole and damaged, and compares what the two sides read.
//   texture_rig <folders> <seed>
#include "side.h"
#include <random>
#include <xmmintrin.h>

static std::mt19937 g_random;
static u32 below(u32 n) { return g_random() % n; }

static void put(std::string& s, const void* p, size_t n) { s.append((const char*)p, n); }
static void put32(std::string& s, u32 v) { put(s, &v, 4); }
static void put_float(std::string& s)
{
	static const float odd[] = {0, -0.0f, 1, 0.5f, 1e-40f, 1e30f, INFINITY, NAN};
	const float f = below(4) ? float(below(4000)) / 1000 : odd[below(8)];
	put(s, &f, 4);
}
static void put_text(std::string& s)
{
	static const char* const texts[] = {"", "", "detail\\detail_dirt", "ston\\ston_a_bump", "x", "a.tga", "\xcf\xf0\xe8", "bump\\bump_wall"};
	s += texts[below(8)];
	s += '\0';
}
static void chunk(std::string& file, u32 id, const std::string& data)
{
	// The editor wrote some sizes wrong; the engine repairs them.
	const u32 wrong = below(25) ? 0 : 1 + below(2) * below(60);
	put32(file, below(60) ? id : id | 1u << 31);
	put32(file, below(2) ? u32(data.size()) + wrong : u32(data.size()) - _min(wrong, u32(data.size())));
	file += data;
}
static std::string thm()
{
	static const u32 bump_flags[] = {0, 1u << 23, 1u << 26, 1u << 23 | 1u << 26};
	std::vector<u32> ids = {0x810, 0x813, 0x812, 0x814, 0x815, 0x816, 0x817, 0x818, 0x819};
	if (!below(8)) std::shuffle(ids.begin(), ids.end(), g_random);
	if (!below(20)) ids.push_back(ids[below(u32(ids.size()))]); // twice
	std::string file;
	for (u32 id : ids)
	{
		if (!below(id == 0x812 || id == 0x813 ? 100 : 12)) continue; // missing
		std::string d;
		switch (id)
		{
		case 0x810: d.assign(2, 1); break;
		case 0x813: put32(d, 1); break;
		case 0x812:
			put32(d, below(14));
			put32(d, bump_flags[below(4)] | (g_random() & 0x3FF));
			for (int i = 0; i < 6; ++i) put32(d, below(5) ? below(2048) : 0x812 + below(4)); // looks like a chunk
			break;
		case 0x814: put32(d, below(6) ? below(3) ? 0 : 4 : below(7)); break;
		case 0x815: put_text(d); put_float(d); break;
		case 0x816: put32(d, below(10) ? below(5) : g_random()); put_float(d); break;
		case 0x817: put_float(d); put32(d, below(10) ? below(4) : g_random()); put_text(d); break;
		case 0x818: put_text(d); break;
		case 0x819: d += char(below(256)); break;
		}
		chunk(file, id, d);
	}
	if (!below(150)) file.resize(below(u32(file.size()) + 1)); // cut off
	if (!below(150) && file.size()) file[below(u32(file.size()))] = char(below(256));
	return file;
}
static std::string mixed(std::string s)
{
	if (!below(3)) for (char& c : s) if (below(2)) c = char(toupper(c));
	return s;
}
static Ini ltx()
{
	static const char* const modes[] = {"none", "use", "parallax", "Use", "PARALLAX", "steep", "", "(null)", "used"};
	static const char* const names[] = {"wall\\wall_bump", "wall\\wall_bump.dds", "", "(null)", "a.b.TGA", "a.b", "wall\\wall_bump.gif"};
	Ini ini;
	ini.section = below(10);
	if (below(6)) ini.lines["bump_mode"] = modes[below(3) ? below(3) : below(9)];
	if (below(2)) ini.lines["bump_name"] = below(100) ? names[below(7)] : std::string(517 + below(4), 'n');
	if (below(2)) ini.lines["material"] = std::to_string(below(5000) / 1000.0);
	return ini;
}

int main(int argc, char** argv)
{
	if (argc < 3) return 2;
	const int folders = atoi(argv[1]);
	g_random.seed(atoi(argv[2]));
	_mm_setcsr(_mm_getcsr() | 0x8040); // as the engine's threads
	std::vector<std::string> textures;
	for (const char* s : {"wall\\wall_brick", "ston\\ston.a", "act\\act_face", "sky", "prop\\prop_x", "ab.tga", "ab.gif", "ab.x", "ab.", "ab", "ab.tgax"}) textures.push_back(s);
	u64 differ = 0, stopped = 0, repaired = 0, files = 0;
	const auto compare = [&](const std::string& a, const std::string& b, const char* what)
	{
		if (a != b && ++differ <= 10) printf("%s DIFFERS:\n--- C++\n%s\n--- Rust\n%s\n", what, a.c_str(), b.c_str());
	};
	std::vector<std::string> messages;
	for (int i = 0; i < folders; ++i)
	{
		Disk disk;
		for (const char* name : {"$game_textures$", "$level$"})
		{
			Folder& f = disk[name];
			for (auto& t : textures)
			{
				if (below(2)) f.thm[mixed(t).substr(0, t.size() - 1) + t.back() + mixed(".thm")] = thm();
				if (!below(5)) f.ltx[t + mixed(".ltx")] = ltx();
			}
			files += f.thm.size() + f.ltx.size();
		}
		// as the file system gives them: small letters
		for (auto& d : disk)
		{
			std::map<std::string, std::string> low;
			for (auto& t : d.second.thm) { std::string s = t.first; for (char& c : s) c = char(tolower(c)); low[s] = t.second; }
			d.second.thm = low;
		}
		const std::string a = plain_side.load(disk, textures), b = engine_side.load(disk, textures);
		compare(a, b, "a folder");
		for (auto& m : g_messages) if (m.find("DIFFERS") != std::string::npos) messages.push_back(m);
		stopped += a == "stopped";
		repaired += a.find("fixed, wrong size") != std::string::npos;
	}
	g_messages.clear();
	engine_report();
	messages.insert(messages.end(), g_messages.begin(), g_messages.end());
	for (auto& m : messages) printf("%s\n", m.c_str());
	printf("%d comparisons of folders with %llu files, %llu differ; %llu stop the game, %llu with repaired sizes\n", folders, files, differ, stopped, repaired);
	return !(!differ && stopped && stopped < u64(folders) / 2 && repaired);
}
