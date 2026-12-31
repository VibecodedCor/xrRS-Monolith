// What the code under test needs of the engine. Included twice, see side_*.cpp.
#define ECORE_API
#define ZeroMemory(p, n) memset((void*)(p), 0, n)
#define PROF_EVENT(...)
#define PROF_CAT(x) 0
#define stricmp strcasecmp
#undef xr_strcpy
#undef xr_strlen
#undef xr_strcmp
static u32 xr_strlen(const char* s) { return u32(strlen(s)); }
static int xr_strcmp(const char* a, const char* b) { return strcmp(a, b); }
template <size_t N> void xr_strcpy(char (&to)[N], const char* from)
{
	if (strlen(from) >= N) throw Stopped{"name too long"};
	strcpy(to, from);
}
#define strconcat join_names // the stub of the core has names like these
#define FS_File TheFile
#define FS_FileSet TheFileSet
#define FS_ListFiles TheListFiles
static void strconcat(int size, char* to, const char* a, const char* b)
{
	if (strlen(a) + strlen(b) >= size_t(size)) throw Stopped{"name too long"};
	strcpy(to, a);
	strcat(to, b);
}
struct Flags32
{
	u32 flags;
	void assign(u32 f) { flags = f; }
	u32 get() const { return flags; }
	void set(u32 mask, BOOL on) { flags = on ? flags | mask : flags & ~mask; }
	bool is(u32 mask) const { return (flags & mask) == mask; }
	bool is_any(u32 mask) const { return flags & mask; }
};
struct R_constant { float v[4]; };
struct R_constant_setup { virtual void setup(R_constant* C) = 0; virtual ~R_constant_setup() {} };
static struct { void set_c(R_constant* C, float x, float y, float z, float w) { C->v[0] = x; C->v[1] = y; C->v[2] = z; C->v[3] = w; } } RCache;

struct FS_File
{
	std::string name;
	bool operator<(const FS_File& r) const { return name < r.name; }
};
typedef std::set<FS_File> FS_FileSet;
enum { FS_ListFiles = 1 };
struct Files
{
	const Disk* disk;
	void file_list(FS_FileSet& to, const char* folder, u32, const char* mask)
	{
		const Folder& f = disk->at(folder);
		if (!strcmp(mask, "*.thm")) for (auto& i : f.thm) to.insert({i.first});
		else for (auto& i : f.ltx) to.insert({i.first});
	}
	void update_path(string_path& to, const char* folder, const char* name) { snprintf(to, sizeof to, "%s|%s", folder, name); }
	template <class T> const T& find(std::map<std::string, T> Folder::* kind, const char* path)
	{
		const char* bar = strchr(path, '|');
		return (disk->at(std::string(path, bar)).*kind).at(bar + 1);
	}
	std::vector<char> open; // a copy, with zeros behind it for a text that has none
	IReader* r_open(const char* path)
	{
		const std::string& s = find(&Folder::thm, path);
		open.assign(s.begin(), s.end());
		open.resize(s.size() + 64);
		return new IReader(open.data(), int(s.size()), 0);
	}
	void r_close(IReader*& r) { delete r; r = nullptr; }
};
static Files TheFiles;
#undef FS
#define FS TheFiles
struct TextureIni
{
	const Ini& ini;
	TextureIni(const char* path, BOOL, BOOL, BOOL) : ini(TheFiles.find(&Folder::ltx, path)) {}
	bool section_exist(const char*) { return ini.section; }
	bool line_exist(const char*, const char* key) { return ini.lines.count(key); }
	const char* r_string(const char*, const char* key) { const std::string& s = ini.lines.at(key); return s == "(null)" ? nullptr : s.c_str(); }
	float r_float(const char*, const char* key) { return float(atof(ini.lines.at(key).c_str())); }
};
#define CInifile TextureIni

class IWriter;
#ifndef XR_USE_RUST
#include "ETextureParams.h"
#include "params.inc"
#endif
#ifdef XR_USE_RUST
struct XrRsDetail { LPCSTR picture; const R_constant_setup* scale; };
#include "xr_rs_texture.h"
// Rust reads the same files. A folder comes back as "name|".
static const XrRsRigFiles rust_side_files = {
	[](const char* folder, const char* name) -> int { return 1; },
	[](const char* folder, const char* name, char* to) { FS.update_path(*(string_path*)to, folder, name); },
	[](const char* path, const unsigned char** data, unsigned* size) -> void*
	{
		std::string p = path;
		const size_t bar = p.find('|');
		if (bar == p.npos) return nullptr; // configs of configs
		const auto folder = FS.disk->find(p.substr(0, bar));
		if (folder == FS.disk->end()) return nullptr;
		const auto there = [&](const auto& all) // the store of configs knows only small letters
		{
			for (auto& one : all) if (!stricmp(one.first.c_str(), path + bar + 1)) return p = p.substr(0, bar + 1) + one.first, true;
			return false;
		};
		if (!there(folder->second.ltx) && !there(folder->second.thm)) return nullptr;
		path = p.c_str();
		auto* text = new std::string;
		if (!stricmp(p.c_str() + p.size() - 4, ".ltx"))
		{
			const Ini& ini = FS.find(&Folder::ltx, path);
			*text = ini.section ? "[texture]\n" : "[other]\n";
			for (auto& line : ini.lines) *text += line.first + (line.second == "(null)" ? "" : " = " + line.second) + "\n";
		}
		else *text = FS.find(&Folder::thm, path);
		*data = (const unsigned char*)text->data(), *size = unsigned(text->size());
		return text;
	},
	[](void* file) { delete (std::string*)file; },
	[](const char* folder, const char* mask, void (*each)(void* to, const char* name), void* to)
	{
		if (!FS.disk->count(folder)) return; // what changes the files of others
		FS_FileSet found;
		FS.file_list(found, folder, FS_ListFiles, mask);
		for (auto& f : found) each(to, f.name.c_str());
	}};
static bool rust_stopped;
static void give_all()
{
	static bool given;
	if (given) return;
	given = true;
	give_rust_configs([](const char*) { rust_stopped = true; }, nullptr, [](const char* line) { Msg("%s", line); });
	xr_rs_rig_files(&rust_side_files);
}
// Rust keeps how often a detail repeats. Where, is found with a number that is known.
extern "C" const R_constant_setup* xr_rs_values_scale(const R_constant_setup* setup, float by);
extern float r__dtex_range;
static float scale_of(const R_constant_setup* s)
{
	static const size_t at = []
	{
		const float known = 1234.5f;
		const auto* p = (const u8*)xr_rs_values_scale(nullptr, known);
		size_t i = 0;
		while (memcmp(p + i, &known, 4)) ++i;
		return i;
	}();
	float by;
	memcpy(&by, (const u8*)s + at, 4);
	return by;
}
// What the other side asks with
struct CTextureDescrMngr
{
	void Load()
	{
		give_all(), rust_stopped = false;
		xr_rs_configs_forget(nullptr);
		xr_rs_textures_describe();
		if (rust_stopped) throw Stopped{"Rust"};
	}
	// New descriptions take the place of the old ones also if nobody forgot those.
	void UnLoad() { static u32 times; if (++times & 1) xr_rs_textures_forget(); }
	shared_str GetBumpName(const shared_str& name) { return xr_rs_texture_bump(nullptr, name.c_str()); }
	float GetMaterial(const shared_str& name) { return xr_rs_texture_material(name.c_str()); }
	BOOL UseSteepParallax(const shared_str& name) { return xr_rs_texture_steep(nullptr, name.c_str()); }
	void GetTextureUsage(const shared_str& name, BOOL& colour, BOOL& bumps)
	{
		XrRsDetail d;
		if (!xr_rs_texture_detail(nullptr, name.c_str(), &d)) return;
		const u32 usage = xr_rs_texture_usage(nullptr, name.c_str());
		colour = !!(usage & 1), bumps = !!(usage & 2);
	}
	BOOL GetDetailTexture(const shared_str& name, LPCSTR& picture, const R_constant_setup*& setup)
	{
		XrRsDetail d;
		if (!xr_rs_texture_detail(nullptr, name.c_str(), &d)) return FALSE;
		picture = d.picture, setup = d.scale;
		return TRUE;
	}
};
typedef const R_constant_setup* Setup;
#else
typedef R_constant_setup* Setup;
#include "TextureDescrManager.h"
#include "manager.inc"
#endif
#undef FS
#undef CInifile

static std::string number(double n) { char b[64]; snprintf(b, sizeof b, "%.17g ", n); return b; }
static std::string bits(float f)
{
	u32 x;
	memcpy(&x, &f, 4);
	if (!(x & 0x7F800000)) x &= 0x80000000; // too small for the engine's threads
	char b[16];
	snprintf(b, sizeof b, "%08x ", f != f ? 0x7FC00000 : x);
	return b;
}
static std::string text(const char* s) { return s ? "\"" + std::string(s) + "\" " : "- "; }

static std::string load(const Disk& disk, const std::vector<std::string>& textures)
{
	TheFiles.disk = &disk;
	g_messages.clear();
	CTextureDescrMngr m;
	std::string s;
	try { m.Load(); }
	catch (const Stopped&) { return "stopped"; }
	for (auto& t : textures)
	{
		const shared_str name = t.c_str();
		s += "\n" + text(t.c_str()) + text(m.GetBumpName(name).c_str()) + bits(m.GetMaterial(name));
		s += m.UseSteepParallax(name) ? "steep " : "";
		BOOL colour = 7, bumps = 7;
		m.GetTextureUsage(name, colour, bumps);
		s += number(colour) + number(bumps);
		LPCSTR detail = nullptr;
		Setup setup = nullptr;
		if (m.GetDetailTexture(name, detail, setup))
		{
			s += text(detail);
			R_constant c = {};
#ifdef XR_USE_RUST
			if (setup) { const float by = scale_of(setup); RCache.set_c(&c, by, by, by, 1 / r__dtex_range); }
#else
			if (setup) setup->setup(&c);
#endif
			for (float f : c.v) s += bits(f);
		}
	}
	for (auto& line : g_messages) if (line.find("xr_rs") == std::string::npos && line[0] != '!' || line.find("bump_mode") != std::string::npos) s += "\n" + line;
	m.UnLoad();
	return s;
}
