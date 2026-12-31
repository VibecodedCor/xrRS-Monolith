#pragma once
#include "xr_rs_pass_host.h"
struct XrRsLamp;
// How the sun and the lamps light what is seen, in Rust. C++ keeps the objects (CRenderTarget) and offers what a light is drawn
// with: r4_rendertarget_lights.cpp. Keep in step with rust/xr_rs/src/graphics/lighting.

struct XrRsLightKept // from one light to the next
{
	u32 marker = 5; // the number of the next light in the stencil
	u32 cleared = 0; // the picture in which the light was cleared last
	u32 beams = 0, lamp_beams = 0; // something is in the pictures for light in the air
	float clouds = 0;
};
struct XrRsLightNow // the camera and the settings
{
	const Fmatrix *view, *camera_to_world, *full, *picture_to_world;
	u32 screen[2];
	u32 frame, samples, samples_at_once; // of MSAA; samples is 0 without
	u32 sss_24, sss_beams, second;
	Fvector4 beams;
	struct Gloss // as for u_diffuse2s
	{
		int method;
		float min, factor, new_min, new_max, new_factor;
	} gloss;
	u32 map_size;
	float map_range, map_bias;
	u32 unused;
};
enum class XrRsLightShader : u32 { Mask, Sun, Point, Spot, Mirror, SunShafts, SunShaftsMinmax, LampSlices, Rain };

struct XrRsLightHost // all of it gets canvas.to
{
	XrRsPassHost canvas;
	void (*world)(void* to, const Fmatrix& place, Fmatrix& full); // and the camera; full: from a corner to the picture
	void (*element)(void* to, XrRsLightShader shader, XrRsLamp* lamp, s32 sample, u32 element); // sample -1: for whole pixels
	void (*volume)(void* to, u32 kind);
	void (*set_box)(void* to, const Fvector4 (&corners)[8], const u16 (&faces)[12][3]);
	void (*draw_box)(void* to);
	void (*draw_slices)(void* to, u32 count);
	void (*give_map)(void* to, XrRsLightShader shader);
};
static_assert(sizeof(XrRsLightKept) == 20 && sizeof(XrRsLightNow) == 120 && offsetof(XrRsLightNow, gloss) == 80 && sizeof(XrRsLightHost) == 248, "xr_rs: layout differs from graphics/lighting");
static_assert(IRender_Light::POINT == 1 && IRender_Light::SPOT == 2 && IRender_Light::OMNIPART == 3 && IRender_Light::REFLECTED == 4 && D3DCULL_CW == 2 && D3DCMP_LESS == 2 &&
              D3DCMP_GREATEREQUAL == 7 && D3DSTENCILOP_ZERO == 2, "xr_rs: numbers differ from graphics/lighting");

enum { XR_RS_LIGHT_SLICES = 100 }; // the most that a beam has
extern "C"
{
	void xr_rs_lighting_accumulate(const XrRsLightHost& host, const XrRsLightNow& now, XrRsLightKept& kept);
	const Fvector* xr_rs_lighting_body(u32 kind, u32& corner_count, const u16*& faces, u32& face_count); // 0 a ball, 1 a cone, 2 one of six sides
	void xr_rs_lighting_slices(Fvector (&corners)[XR_RS_LIGHT_SLICES][4], u16 (&faces)[XR_RS_LIGHT_SLICES][6]); // in a box from 0 to 1
}
