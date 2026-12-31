// As the game has it: Rust, and what it asks of r4.cpp.
#include "scene.h"
#include "../common/game_files.h"
#include "../common/rust_setting.h"
#include "../common/shader_engine.h"
struct ShaderCode;
extern "C" ShaderCode* xr_rs_rig_code_new(char letter);
extern "C" void xr_rs_code_drop(ShaderCode* code);
#define D3D10_SHADER_PACK_MATRIX_ROW_MAJOR 8
#define Msg(...) (void)disk->log.push_back(make_text(__VA_ARGS__))
namespace engine
{
#include "gen/cpp/engine/side.inc"
#define Render engine::Render
#include "gen/cpp/engine/shader.inc"
#undef Render
}

// A graphics card that only makes shaders. They are not looked at.
struct Object
{
	virtual HRESULT QueryInterface(const void*, void**) { abort(); }
	virtual u32 AddRef() { abort(); }
	virtual u32 Release() { delete this; return 0; }
};
template <char kind> static HRESULT make(void*, const void* code, size_t size, void*, Object** to)
{
	const HRESULT answer = made(kind, code, size);
	if (answer >= 0) *to = new Object;
	return answer;
}
struct Card { void** functions; };
static Card* card()
{
	static void* functions[43] = {};
	static Card all = {functions};
	functions[12] = (void*)make<'v'>, functions[13] = (void*)make<'g'>, functions[15] = (void*)make<'p'>;
	functions[16] = (void*)make<'h'>, functions[17] = (void*)make<'d'>, functions[18] = (void*)make<'c'>;
	return &all;
}
struct Screen { void* of_window[3]; Card* device; u8 rest[120]; u32 level, vendor; }; // HWState
static_assert(offsetof(Screen, level) == 152);

static Screen screen;
static engine::XrRsRendererOptions options;
static RigShaderEngine give()
{
	RigShaderEngine e;
	e.screen = &screen, e.options = &options;
	// Nothing is read from it: it only answers.
	e.reflect = [](const void* code, size_t size, void** to) -> int { *to = nullptr; return answer_to(code, size); };
	e.signature = [](const void*, size_t) -> void* { return nullptr; };
	e.show = [](unsigned kind, const char* name, const void* code, size_t size) { disk->log.push_back(make_text("shown %c %s %u", char(kind), name, u32(size))); };
	e.log = [](const char* text) { disk->log.push_back(text); };
	e.fatal = [](const char* what, int) { throw Stopped{what}; };
	return e;
}
struct Three { float x, y, z; };
static void settings_to_rust()
{
	const auto& o = now.o;
	options = {};
#define SAME(name) options.name = o.name;
	SAME(smapsize) SAME(sjitter) SAME(Tshadows) SAME(sunstatic) SAME(forceskinw) SAME(ssao_blur_on) SAME(ssao_hdao) SAME(ssao_hbao) SAME(ssao_half_data) SAME(hbao_vectorized)
	SAME(dx10_msaa) SAME(advancedpp) SAME(dx10_sm4_1) SAME(dx10_minmax_sm) SAME(dx10_msaa_samples) SAME(dx10_msaa_opt) SAME(dx10_msaa_alphatest) SAME(disasm)
	screen.device = card(), screen.level = now.level, screen.vendor = now.vendor;
#define GIVE(type, name, ...) { static type& to = rust_setting<type>(#name); to = type{__VA_ARGS__}; }
	GIVE(u32, ps_r2_anomaly_flags, now.anomaly.flags) GIVE(u32, ps_r2_ls_flags, now.ls.flags) GIVE(u32, psDeviceFlags2, now.device2.flags)
	GIVE(u32, ps_sunshafts_mode, now.shafts_mode) GIVE(u32, ps_r_sun_shafts, now.shafts) GIVE(u32, ps_r_ssao, now.ssao) GIVE(u32, ps_r_sun_quality, now.sun) GIVE(u32, ps_smaa_quality, now.smaa)
	GIVE(Four, ps_ssfx_rain_1, now.rain) GIVE(Four, ps_ssfx_grass_interactive, now.grass) GIVE(Four, ps_ssfx_sss_quality, now.sss) GIVE(Three, ps_ssfx_water_quality, now.water.x, now.water.y, now.water.z)
	GIVE(int, ps_ssfx_ssr_quality, now.ssr) GIVE(int, ps_ssfx_il_quality, now.il) GIVE(int, ps_ssfx_ao_quality, now.ao) GIVE(int, ps_ssfx_pom_refine, now.pom)
	GIVE(int, ps_ssfx_terrain_pom_refine, now.terrain)
}
HRESULT engine_compile(const Job& job)
{
	static const bool is_first = []
	{
		static const RigShaderEngine e = give();
		xr_rs_shader_engine(&e);
		give_rust_files<FS_FileSet>(TheFiles);
		return true;
	}();
	settings_to_rust();
	struct Code { ShaderCode* is; ~Code() { xr_rs_code_drop(is); } } code = {xr_rs_rig_code_new(job.target[0])};
	return engine::compile_shader({job.name, job.text, job.size, u32(job.options.size()), job.entry, job.target, job.options.data(), code.is});
}
