// What the renderer decides when it starts: as the engine has it now and as it was.
#include <bitset>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
#include <string>
#include "../common/game_files.h"
#include "../common/rust_setting.h"
#include "../common/shader_engine.h"

typedef const char* LPCSTR;
typedef uint8_t u8;
typedef uint32_t u32;
typedef uint64_t u64;
typedef int BOOL;
#define TRUE 1
#define FALSE 0
#define VERIFY(...)
#define VERIFY2(...)
#define xr_strlen strlen
typedef char string_path[520];
struct Fvector2 { float x, y; };
enum D3DFORMAT { D3DFMT_D24X8 = 77, D3DFMT_D32F_LOCKABLE = 82 };
enum { D3D_FEATURE_LEVEL_10_0 = 0xa000, D3D_FEATURE_LEVEL_10_1 = 0xa100, D3D_FEATURE_LEVEL_11_0 = 0xb000 };
#include "params.inc"
#include "flags.inc"

static std::string g_log;
static void Msg(LPCSTR format, ...)
{
	char text[4096];
	va_list a;
	va_start(a, format);
	vsnprintf(text, sizeof text, format, a);
	va_end(a);
	g_log += text;
	g_log += '\n';
}
template <class T> struct Flags { T flags; BOOL test(u64 m) const { return !!(flags & m); } };
static struct { char Params[64]; struct { std::bitset<256> bits; BOOL test(ECoreParams p) const { return bits[size_t(p)]; } } ParamsData; } Core;
static struct { struct { u32 id_vendor, id_device; struct { u32 dwMRT_count = 8, b_MRT_mixdepth = TRUE, dwInstructions = 256; } raster; } Caps; u32& m_vendor = Caps.id_vendor; int FeatureLevel; struct { u32 Width, Height; } m_ChainDesc; } HW;
static struct { Fvector2 HaltonJittering[72]; } Device;
static Flags<u32> ps_r__common_flags;
static Flags<u64> ps_r2_ls_flags, ps_r2_ls_flags_ext;
static u32 ps_r_ssao, ps_r3_msaa, ps_r3_msaa_atest, ps_r3_minmax_sm, ps_r_sun_quality, ps_r_sun_shafts;
static int ps_r4_hdr10_on;
static BOOL r2_sun_static, r2_advanced_pp, g_shafts;
static u32 g_installed; // a number for each file that is there
static const char* const files[] = {"screenspace_common.h", "ssfx_upscale_pos.ps", "effects_rain_splash.ps", "effects_wallmark_blood.ps", "deffer_tree_branch_aref_bump-hq.ps", "deffer_base_hud_bump.ps",
	"ssfx_ssr.ps", "deffer_terrain_high_flat_d.ps", "ssfx_volumetric_blur.ps", "ssfx_water.ps", "ssfx_ice.ps", "ssfx_ao.ps", "ssfx_il.ps", "ssfx_sss.ps", "ssfx_bloom.ps", "ssfx_taa.ps",
	"ssfx_fog_scattering.ps", "ssfx_motion_blur.ps", "screenspace_mvectors.h", "ssfx_glass.ps"};
static struct
{
	bool exist(char*, LPCSTR folder, LPCSTR name, LPCSTR ending)
	{
		const std::string wanted = std::string(folder) + "/" + name + ending;
		for (u32 i = 0; i < sizeof files / sizeof *files; ++i)
			if (wanted == std::string("$game_shaders$/r3\\") + files[i]) return g_installed >> i & 1;
		printf("asked for %s\n", wanted.c_str());
		exit(1);
	}
} FS;

namespace before
{
enum { MMSM_OFF = 0, MMSM_ON, MMSM_AUTO, MMSM_AUTODETECT };
#include "old_halton.inc"
struct CRender
{
	enum { MMSM_OFF = 0, MMSM_ON, MMSM_AUTO, MMSM_AUTODETECT };
#include "old_options.inc"
	void decide()
	{
#include "old_create.inc"
	}
} RImplementation;
struct CRenderTarget { bool need_to_render_sunshafts() { return g_shafts; } bool use_minmax_sm_this_frame(); };
#include "old_minmax.inc"
}
namespace now
{
#include "rust.inc"
struct CRender
{
	XrRsRendererOptions o = {};
	void decide()
	{
#include "new_create.inc"
	}
} RImplementation;
struct CRenderTarget { bool need_to_render_sunshafts() { return g_shafts; } bool use_minmax_sm_this_frame(); };
#include "new_minmax.inc"
}

// The settings are in Rust now, and it finds the files and what the game was started with itself.
#define GIVE(type, name, value) { static type& of_rust = rust_setting<type>(#name); of_rust = type(value); }
static void settings_to_rust()
{
	GIVE(u32, ps_r__common_flags, ps_r__common_flags.flags) GIVE(u32, ps_r2_ls_flags, ps_r2_ls_flags.flags) GIVE(u32, ps_r2_ls_flags_ext, ps_r2_ls_flags_ext.flags)
	GIVE(u32, ps_r_ssao, ps_r_ssao) GIVE(u32, ps_r3_msaa, ps_r3_msaa) GIVE(u32, ps_r3_msaa_atest, ps_r3_msaa_atest) GIVE(u32, ps_r3_minmax_sm, ps_r3_minmax_sm)
	GIVE(u32, ps_r_sun_quality, ps_r_sun_quality) GIVE(u32, ps_r_sun_shafts, ps_r_sun_shafts) GIVE(int, ps_r4_hdr10_on, ps_r4_hdr10_on)
	GIVE(int, r2_sun_static, r2_sun_static) GIVE(int, r2_advanced_pp, r2_advanced_pp)
}
static const XrRsRigFiles shaders = {[](const char* folder, const char* name) -> int { return FS.exist(nullptr, folder, name, ""); }};
static RigShaderEngine engine;

int main(int argc, char** argv)
{
	xr_rs_rig_files(&shaders);
	engine.log = [](const char* text) { Msg("%s", text); };
	xr_rs_shader_engine(&engine);
	std::mt19937 rnd(argc > 1 ? atoi(argv[1]) : 1);
	const u32 rounds = argc > 2 ? atoi(argv[2]) : 1000000;
	const auto below = [&](u32 n) { return u32(rnd() % n); };
	u32 differ = 0;
	for (u32 i = 0; i < rounds; ++i)
	{
#define OPTION(name) { const bool is = !below(4); Core.ParamsData.bits[size_t(ECoreParams::name)] = is; xr_rs_rig_option(#name, is); }
		OPTION(volumetric1) OPTION(volumetric2) OPTION(volumetric4) OPTION(smap1536) OPTION(smap2048) OPTION(smap2560) OPTION(smap3072) OPTION(smap4096)
		OPTION(noshadows) OPTION(r4_dev) OPTION(tsh) OPTION(sjitter) OPTION(nodistort) OPTION(disasm) OPTION(skinw) OPTION(noramtex)
		const u32 vendors[] = {0x1002, 0x10DE, 0x8086}, levels[] = {D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, 0xb100};
		HW.Caps.id_vendor = vendors[below(3)], HW.FeatureLevel = levels[below(4)];
		HW.m_ChainDesc = {1 + below(4000), 1 + below(2000)};
		if (!below(4)) HW.m_ChainDesc = below(2) ? decltype(HW.m_ChainDesc){1600, 1200 - below(2)} : decltype(HW.m_ChainDesc){1280, 1024 - below(2)};
		ps_r__common_flags.flags = rnd(), ps_r2_ls_flags.flags = u64(rnd()) << 32 | rnd(), ps_r2_ls_flags_ext.flags = u64(rnd()) << 32 | rnd();
		ps_r_ssao = below(5), ps_r3_msaa = below(4), ps_r3_msaa_atest = below(3), ps_r3_minmax_sm = below(4), ps_r_sun_quality = below(5), ps_r_sun_shafts = below(5);
		ps_r4_hdr10_on = !below(4), r2_sun_static = below(2), r2_advanced_pp = below(2), g_shafts = below(2);
		settings_to_rust();
		g_installed = rnd() | (below(8) ? 1 : 0);

		auto& a = before::RImplementation.o;
		auto& b = now::RImplementation.o;
		memset(&a, 0, sizeof a); // each start of the game has them at zero
		memset(&b, 0xCC, sizeof b);
		memset(&Device, 0, sizeof Device);
		g_log.clear();
		before::RImplementation.decide();
		const std::string log = g_log;
		const auto places = Device;
		memset(&Device, 0, sizeof Device);
		g_log.clear();
		now::RImplementation.decide();

		const char* wrong = nullptr;
#define SAME(name) if (u32(a.name) != u32(b.name)) wrong = #name;
		SAME(ssfx_core) SAME(ssfx_24) SAME(ssfx_rain) SAME(ssfx_blood) SAME(ssfx_branches) SAME(ssfx_hud_raindrops) SAME(ssfx_ssr) SAME(ssfx_terrain) SAME(ssfx_volumetric) SAME(ssfx_water)
		SAME(ssfx_ice) SAME(ssfx_ao) SAME(ssfx_il) SAME(ssfx_sss) SAME(ssfx_bloom) SAME(ssfx_taa) SAME(ssfx_fog) SAME(ssfx_motionblur) SAME(ssfx_motionvectors) SAME(ssfx_glass)
		SAME(ssao_blur_on) SAME(ssao_opt_data) SAME(ssao_half_data) SAME(ssao_hbao) SAME(ssao_hdao) SAME(hbao_vectorized) SAME(no_ram_textures) SAME(distortion_enabled) SAME(sunstatic) SAME(sjitter)
		SAME(noshadows) SAME(Tshadows) SAME(disasm) SAME(forceskinw) SAME(advancedpp) SAME(volumetricfog) SAME(dx10_msaa) SAME(dx10_msaa_opt) SAME(dx10_sm4_1) SAME(dx11_enable_tessellation)
		SAME(dx11_hdr10) SAME(dx10_msaa_alphatest) SAME(dx10_msaa_samples) SAME(dx10_minmax_sm) SAME(volsize) SAME(smapsize) SAME(HW_smap_FORMAT)
		// What Rust and the rest of the engine take for granted
		if (!a.mrtmixdepth || a.albedo_wo || a.nvstencil || a.nullrt || a.sunfilter || a.HW_smap_FETCH4 || !a.HW_smap || !a.HW_smap_PCF || !a.fp16_blend || !a.fp16_filter) wrong = "one that is always the same";
		if (before::CRenderTarget().use_minmax_sm_this_frame() != now::CRenderTarget().use_minmax_sm_this_frame()) wrong = "use_minmax_sm_this_frame";
		if (memcmp(&places, &Device, sizeof Device)) wrong = "HaltonJittering";
		if (log != g_log) wrong = "log";
		if (wrong && ++differ < 6) printf("round %u: %s differs\n%s", i, wrong, wrong == std::string("log") ? (log + "---\n" + g_log).c_str() : "");
	}
	printf("%u starts, %u differ\n", rounds, differ);
	return !!differ;
}
