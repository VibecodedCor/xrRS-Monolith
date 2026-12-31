#pragma once
#include "xr_rs_passes.h"
// What a test gives the passes of rust/xr_rs/src/graphics/passes in place of the renderer. The game has no part in it.

#define XR_RS_PASSES(X) \
	X(Blur) X(PpBloom) X(Dof) X(Dudv) X(Drops) X(Lut) X(NightVision) X(FakeScope) X(HeatVision) X(Smaa) X(Sunshafts) X(Post) X(Icons) X(Reticle) \
	X(Occlusion) X(MsaaEdges) X(MinMax) X(Wallmarks) X(CombineVolumetric) \
	X(Bloom) X(HdrBloom) X(HdrFlare) X(HalfDepth) X(Ssao) X(Hdao) \
	X(SssSsr) X(SssVolumetric) X(SssWaterBlur) X(SssWaves) X(SssShadows) X(SssFog) X(SssMotionBlur) X(SssTaa) X(SssUpscale) X(SssSharpen) X(SssPosSpecial) \
	X(SssTerrain) X(SssRipples) X(SssRain) X(SssBloom) X(SssAo) X(SssIl)

// What the rest of the renderer does in between
#define XR_RS_ACTS(X) \
	X(AfterLights) X(BrightnessBegin) X(Sky) X(SkyPictures) X(WaterMirrors) X(Water) X(Last) X(Forward) X(AfterScene) X(Distort) X(ScopeMarks) \
	X(Fsr) X(Dlss) X(HudFull) X(ScopeMask) X(ScopeBorder) X(ForgetHud) X(AfterUpscaling) X(Flares) X(BeforeLast) \
	X(BrightnessEnd) X(AfterAll)

enum class XrRsScreenPass : u32
{
#define X(name) name,
	XR_RS_PASSES(X)
#undef X
};
enum class XrRsAct : u32
{
#define X(name) name,
	XR_RS_ACTS(X)
#undef X
};
enum class XrRsAsk : u32 { Water, Distort, ScopeFix, AfterUpscaling }; // what the renderer has found by now
enum class XrRsPassState : u32 { Cull, DepthTest, DepthFunc, Colors, Samples };

struct XrRsPassStep // null: nothing there. Without its set_ it stays as it was.
{
	ID3DRenderTargetView* targets[4]; // three, and the fourth by itself
	ID3DDepthStencilView* depth;
	const void* vertices; // four, or null
	ShaderElement* element; // or null
	u32 set_targets, set_fourth, set_depth;
	u32 plain; // both sides of triangles, no stencil
	u32 form;
};
struct KeptTargets; // xr_rs_targets.h
struct XrRsPassHost
{
	void* to;
	KeptTargets* kept;
	ID3D11DeviceContext* context;
	ID3DRenderTargetView* shown; // the picture that is shown, and its depth
	ID3DDepthStencilView* shown_depth;
	u32* screen; // Device.dwWidth and dwHeight, which Rust changes too
	const Fmatrix* camera; // from the camera to the world
	void (*step)(void* to, const XrRsPassStep& step);
	void (*draw)(void* to, u32 form); // the four vertices that were written last
	void (*number)(void* to, LPCSTR name, const Fvector4& v);
	void (*single)(void* to, LPCSTR name, float v);
	void (*row)(void* to, LPCSTR name, u32 row, const Fvector4& v);
	void (*matrix)(void* to, LPCSTR name, const Fmatrix& m);
	void (*state)(void* to, XrRsPassState what, u32 value);
	void (*stencil)(void* to, const u32 (&v)[8]); // as CBackend::set_Stencil
	void (*computes)(void* to, ShaderElement& element); // with this from now on
	void (*compute)(void* to, u32 x, u32 y);
	void (*picture_size)(void* to, u32 stage, u32 (&size)[2]);
	s32 (*random)(void* to, s32 below);
	void (*act)(void* to, XrRsAct what);
	u32 (*ask)(void* to, XrRsAsk what);
	void (*scope)(void* to, XrRsScope name, void (*part)(void* data), void* data); // does the part within it
	void (*whole_number)(void* to, LPCSTR name, s32 v);
	void* (*memory)(void* to, LPCSTR name, u32 bytes); // where the numbers of an array go, or null
};
struct XrRsView // what is so when a pass begins
{
	u32 screen[2], target[2], icons[2];
	u32 msaa, sss, sss_bloom, half_depth; // sss: 0, 23 or 24
	u32 volume_size, volume, volume_lamps;
	u32 menu, fast_bloom, tonemap, ssao;
	s32 night_vision, heat_vision;
	s32 hdr_bloom_passes, hdr_flare_passes;
	float hdr_bloom_scale, hdr_flare_scale;
	float time, angle;
	float rain, wind_place, wind_speed;
	float sunshafts, sunshafts_length, sunshafts_radius;
	float sss_fog, sharpness, sss_bloom_size;
	float dof_size, dof_sky;
	float bloom_threshold, bloom_speed, bloom_fast, bloom_radius, bloom_scale;
	float tonemap_speed, tonemap_amount, tonemap_middle, tonemap_low;
	float moved[2];
	Fvector3 dof, drops;
	Fvector4 mask, pp_bloom_threshold, pp_bloom_weight;
	Fvector4 ssr, water, shadows, taa, ao, il;
};
struct XrRsEye // what stays from one picture to the next
{
	float bloom = .5f, brightness = .5f;
	float noise_time = 1.f / 100.f;
	u32 noise_at[2] = {0, 0};
};
struct XrRsCombineKept // of the last picture
{
	Fmatrix full;
	Fvector camera;
};
struct XrRsCombine // what the step that puts the picture together also needs
{
	u32 hdao, shadows_half, shadows_old;
	u32 ao, il, ssr, water, ice, rain, glass, volumetric, fog_far, motion_blur, taa;
	u32 msaa_opt, msaa_samples, distort, hdr_bloom, hdr_flare;
	u32 second, sunshafts, dof, smooth, flares, smaa;
	u32 scope_3d, scope_fake;
	s32 upscaler;
	u32 target_size[2], real_size[2];
	float blur_strength, weight, ambient_scale, hemi_scale;
	Fvector ambient, hemi, fog;
	Fvector4 sun_color, sun_direction;
	Fvector aa_barrier, aa_weight;
	float aa_kernel;
	float tones[10];
	Fmatrix projection, full, camera_to_world;
	Fvector camera;
	// Written before anything is drawn
	Fmatrix *previous, *current;
	Fvector* camera_before;
	XrRsCombineKept* kept;
};
static_assert(sizeof(XrRsPassStep) == 80 && sizeof(XrRsPassHost) == 192 && sizeof(XrRsView) == 356 && offsetof(XrRsView, dof) == 188 && sizeof(XrRsPostEffects) == 56 && sizeof(XrRsEye) == 20 && sizeof(XrRsCombine) == 520 && offsetof(XrRsCombine, projection) == 280,
              "xr_rs: layout differs from graphics/passes");
static_assert(D3DCULL_NONE == 1 && D3DCULL_CCW == 3 && D3DCMP_EQUAL == 3 && D3DCMP_LESSEQUAL == 4 && D3DCMP_ALWAYS == 8 && D3DSTENCILOP_KEEP == 1 && D3DSTENCILOP_REPLACE == 3 &&
              (D3DCOLORWRITEENABLE_RED | D3DCOLORWRITEENABLE_GREEN | D3DCOLORWRITEENABLE_BLUE) == 7 && D3DCOLORWRITEENABLE_ALPHA == 8, "xr_rs: numbers differ from canvas.rs");

extern "C" void xr_rs_pass_run(XrRsScreenPass pass, const XrRsPassHost& host, const XrRsView& view, const XrRsPostEffects& post, XrRsEye& eye);
extern "C" void xr_rs_pass_combine(const XrRsPassHost& host, const XrRsView& view, const XrRsCombine& a, const XrRsPostEffects& post, XrRsEye& eye);
extern "C" void xr_rs_pass_small_shadows(const XrRsPassHost& host, const XrRsView& view); // of the lamps of this picture
