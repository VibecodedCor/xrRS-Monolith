// What the function under test uses of the engine: settings, files, the compiler. All that it does to them is written down.
#pragma once
#include <algorithm>
#include <map>
#include <set>
#include <string>
#include <vector>
#include "xrCore.h"

typedef unsigned int UINT;
typedef int HRESULT;
typedef const void* LPCVOID;
#undef R_ASSERT
#undef R_ASSERT2
#undef VERIFY
#undef E_FAIL
#undef FAILED
#undef SUCCEEDED
#define __stdcall
#define DWORD u32
#define E_FAIL HRESULT(0x80004005)
#define D3D_OK 0
#define FAILED(x) ((x) < 0)
#define SUCCEEDED(x) ((x) >= 0)
#define VERIFY(x)
struct Stopped { std::string why; };
#define R_ASSERT(x) do { if (!(x)) throw Stopped{"feature level"}; } while (0)
#define R_ASSERT2(x, text) do { if (!(x)) throw Stopped{std::string(text)}; } while (0)

#define MAX_PATH 260
#define xr_strlen strlen
#define xr_strcmp strcmp
#define xr_strcat(to, from) strcat(to, from)
#define xr_strcpy(to, from) strcpy(to, from)
#define xr_free(p) free((void*)(p))
#define CopyMemory memcpy
#ifndef xr_sprintf
#define xr_sprintf(to, ...) snprintf(to, sizeof(to), __VA_ARGS__)
#endif
typedef char string4096[4096];
template <class T> T* xr_alloc(u32 n) { return (T*)malloc(n * sizeof(T)); }
inline void strconcat(int room, char* to, const char* a, const char* b) { strcpy(to, a); strcat(to, b); }
inline void strncpy_s(char* to, const char* from, u32 n) { strncpy(to, from, n); to[n] = 0; }

struct D3D_SHADER_MACRO { const char *Name, *Definition; };
enum D3D10_INCLUDE_TYPE { D3D_INCLUDE_LOCAL, D3D_INCLUDE_SYSTEM };
struct ID3DInclude
{
	virtual HRESULT Open(D3D10_INCLUDE_TYPE type, LPCSTR name, LPCVOID parent, LPCVOID* data, UINT* size) = 0;
	virtual HRESULT Close(LPCVOID data) = 0;
};
inline int g_blobs = 0; // living ones
struct ID3DBlob
{
	virtual int QueryInterface(const void*, void**) { abort(); }
	virtual u32 AddRef() { abort(); }
	virtual u32 Release() { --g_blobs; delete this; return 0; }
	virtual void* GetBufferPointer() { return (void*)content.data(); }
	virtual size_t GetBufferSize() { return content.size(); }
	std::string content;
};
typedef ID3DBlob* LPD3DBLOB;
enum { D3D_FEATURE_LEVEL_10_0 = 0xA000, D3D_FEATURE_LEVEL_10_1 = 0xA100, D3D_FEATURE_LEVEL_11_0 = 0xB000, D3D_FEATURE_LEVEL_11_1 = 0xB100, D3D_FEATURE_LEVEL_12_0 = 0xC000 };

struct Flags { u32 flags; int test(u32 mask) const { return !!(flags & mask); } };
enum { R2_AN_FLAG_MBLUR = 1 << 1, R2_AN_FLAG_WATER_REFLECTIONS = 1 << 0, rsPrecompiledShaders = 1 << 1 }; // the numbers of the game, for Rust
enum { R2FLAG_SOFT_WATER = 1 << 18, R2FLAG_SOFT_PARTICLES = 1 << 19, R2FLAG_DOF = 1 << 22, R2FLAG_STEEP_PARALLAX = 1 << 21 };
struct Four { float x, y, z, w; };
struct Settings
{
	struct
	{
		u32 smapsize : 16, fp16_filter : 1, fp16_blend : 1, HW_smap : 1, HW_smap_PCF : 1, HW_smap_FETCH4 : 1, sjitter : 1, Tshadows : 1, sunfilter : 1, sunstatic : 1, forceskinw : 1,
			ssao_blur_on : 1, ssao_hdao : 1, ssao_hbao : 1, ssao_half_data : 1, hbao_vectorized : 1, dx10_msaa : 1, advancedpp : 1, dx10_sm4_1 : 1, dx10_minmax_sm : 2,
			dx10_msaa_samples : 4, dx10_msaa_opt : 1, dx10_msaa_alphatest : 2, disasm : 1;
	} o;
	u32 raster, vtf, vendor, level;
	int skinning, bus;
	Flags anomaly, ls, device2;
	u32 shafts_mode, shafts, ssao, sun, smaa;
	Four rain, grass, water, sss;
	int ssr, il, ao, pom, terrain;
};
extern Settings now;
#define ps_r2_anomaly_flags now.anomaly
#define ps_r2_ls_flags now.ls
#define psDeviceFlags2 now.device2
#define ps_sunshafts_mode now.shafts_mode
#define ps_r_sun_shafts now.shafts
#define ps_r_ssao now.ssao
#define ps_r_sun_quality now.sun
#define ps_smaa_quality now.smaa
#define ps_ssfx_rain_1 now.rain
#define ps_ssfx_grass_interactive now.grass
#define ps_ssfx_water_quality now.water
#define ps_ssfx_sss_quality now.sss
#define ps_ssfx_ssr_quality now.ssr
#define ps_ssfx_il_quality now.il
#define ps_ssfx_ao_quality now.ao
#define ps_ssfx_pom_refine now.pom
#define ps_ssfx_terrain_pom_refine now.terrain
namespace ShaderBus { inline int version() { return now.bus; } }
struct HWStub
{
	struct { struct { u32& bVTF; } geometry; u32& raster_major; u32& id_vendor; } Caps{{now.vtf}, now.raster, now.vendor};
	u32& m_vendor = now.vendor;
	u32& FeatureLevel = now.level;
};
struct EngineStub { struct { int GetSkinningMode() const { return now.skinning; } } External; };

// Files by full name
struct Disk
{
	std::map<std::string, std::string> files;
	std::vector<std::string> log;
	int open = 0;
};
extern Disk* disk;
struct FileReader
{
	const std::string& content;
	size_t at = 0;
	int length() const { return int(content.size()); }
	int elapsed() const { return int(content.size() - at); }
	void* pointer() const { return (void*)(content.data() + at); }
	u32 r_u32() { u32 v; memcpy(&v, content.data() + at, 4); at += 4; return v; }
	void close() { --disk->open; delete this; }
};
struct FileWriter
{
	std::string name, content;
	void w(const void* p, u32 n) { content.append((const char*)p, n); }
	void w_u32(u32 v) { w(&v, 4); }
};
#define IReader FileReader
#define IWriter FileWriter
struct FileName { std::string name; bool operator<(const FileName& r) const { return name < r.name; } };
typedef std::set<FileName> FS_FileSet;
enum { FS_ListFiles = 1, FS_RootOnly = 4 };
struct FilesStub
{
	void update_path(string_path& to, const char* folder, const char* name)
	{
		const std::string all = std::string(folder) + ":\\" + name;
		if (all.size() >= sizeof(string_path)) abort();
		strcpy(to, all.c_str());
	}
	bool exist(const char* name) { return disk->files.count(name); }
	bool exist(const char* folder, const char* name)
	{
		string_path all;
		update_path(all, folder, name);
		return exist(all);
	}
	FileReader* r_open(const char* name)
	{
		auto i = disk->files.find(name);
		if (i == disk->files.end()) return nullptr;
		++disk->open;
		return new FileReader{i->second};
	}
	FileReader* r_open(const char* folder, const char* name)
	{
		string_path all;
		update_path(all, folder, name);
		return r_open(all);
	}
	void r_close(FileReader*& r) { if (!r) abort(); r->close(); r = nullptr; }
	FileWriter* w_open(const char* name) { ++disk->open; return new FileWriter{name}; }
	void w_close(FileWriter*& w)
	{
		--disk->open;
		disk->files[w->name] = w->content;
		disk->log.push_back("written " + w->name);
		delete w;
		w = nullptr;
	}
	void file_list(FS_FileSet& to, const char* folder, u32 flags, const char* mask)
	{
		if (!(flags & FS_ListFiles) || strcmp(mask, "*")) abort();
		const size_t n = strlen(folder);
		for (auto& f : disk->files)
			if (!f.first.compare(0, n, folder) && (!(flags & FS_RootOnly) || f.first.find('\\', n) == std::string::npos)) to.insert({f.first.substr(n)});
	}
};
extern FilesStub TheFiles;
#undef FS
#define FS TheFiles

u32 sum_of(const void* data, u32 size, u32 start);
extern "C" u32 xr_rs_core_checksum(const void* data, u32 size, u32 start); // the engine's own, of rust/xr_rs/src/crc.rs
#define crc32(p, n) xr_rs_core_checksum(p, n, 0)
#define getShaderSourceCrc32(p, n, folder) sum_of(p, n, u32(strlen(folder)))
inline void Tell(const char* a, const char* b) { disk->log.push_back(b ? std::string(a) + " " + b : a); }
#define Log Tell
template <class... T> std::string make_text(const char* format, T... v) { char t[4096]; snprintf(t, sizeof(t), format, v...); return t; }
#define make_string make_text

HRESULT Compile(const void* text, size_t size, const char* file, const D3D_SHADER_MACRO* defines, ID3DInclude* include, const char* entry, const char* target, u32 flags, u32 effect, ID3DBlob** code, ID3DBlob** errors);
#define D3DCompile Compile
HRESULT create_shader(const char* target, const u32* code, u32 size, const char* name, void*& result, bool disasm);
HRESULT made(char kind, const void* code, size_t size); // notes what Direct3D is given, and says what it answers
HRESULT answer_to(const void* code, size_t size);

namespace xr_rs_load_parts { enum { Shaders, ShadersCompiled }; struct Tally { Tally(int) {} ~Tally() {} }; }

struct Job { const char *name, *text, *entry, *target; u32 size; std::vector<D3D_SHADER_MACRO> options; };
HRESULT plain_compile(const Job& job);
HRESULT engine_compile(const Job& job);
