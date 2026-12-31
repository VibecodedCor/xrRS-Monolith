#pragma once
#include "xr_rs_pass_host.h"
#include "xr_rs_lights.h"
// The order in which a picture is made, from the first thing that is drawn to the step that puts it together, in Rust. C++ says what
// the settings are and does the steps: r4_R_render.cpp. Keep in step with rust/xr_rs/src/graphics/frame/picture.rs, where a test
// compares this list with its own.

#define XR_RS_FRAME_ACTS(X) \
	X(Begin) X(MenuPicture) X(MenuDistort) X(LampsStart) X(ForgetTextures) X(Start) X(SunBegin) X(RainBegin) X(Look) X(Find) X(SkyMoves) \
	X(Anisotropy) X(NoAnisotropy) X(Solid) X(IceWater) X(FindLamps) X(Grass) X(Hud) X(BusMask) X(Wallmarks) X(Rain) X(BusScene) X(SmallShadows) X(Sun) \
	X(Accumulate) X(FromCamera) X(Emissive) X(EmissiveBloom) X(LampsKnown) X(LampsAsked) X(Combine) X(GrassDone) \
	X(LevelSecond) X(ThingsSecond) X(Faded) X(Sorted) X(HudUi) X(HudSorted) X(Icons)

enum class XrRsFrameAct : u32
{
#define X(name) name,
	XR_RS_FRAME_ACTS(X)
#undef X
};
enum class XrRsFramePart : u32 { First, Second, Sun, Lights, End }; // as in xr_rs_frame_parts, from SceneFirst on

struct XrRsFrameStepsHost
{
	XrRsPassHost pass;
	void (*act)(XrRsFrameAct what);
	void (*run)(XrRsScreenPass which);
	void (*timed)(XrRsFramePart which, void (*part)(void* data), void* data); // does the part and measures it
};
struct XrRsFrameView // the settings, as they are when the picture begins
{
	u32 menu, scene; // the menu draws the picture; the level is drawn
	u32 frame, forget_textures; // after how many pictures those are looked for that are not used any more
	u32 target_size[2], real_size[2]; // of what is shown, and of what is drawn
	u32 sun, wet, second; // the sun is on, rain makes wet, this picture is for a scope
	u32 msaa, scope_3d, wallmarks;
	u32 sss_24, sss_moves, sss_ice, sss_terrain, sss_bloom, sss_volumetric; // modules of Screen Space Shaders
	u32 shadows, shadows_sun, shadows_lamps; // small shadows: the module, and what they are for
	XrRsLightNow::Gloss gloss;
	Fvector sun_color;
	const Fmatrix *view, *camera_to_world, *project, *full;
	Fmatrix *previous, *current, *previous_to_current; // written before the light
};
struct XrRsFrameKept // from one picture to the next
{
	u32 after_reset, terrain; // nothing was drawn since the last reset; what the ground is made of is to be drawn again
	u32 shadows_sun, shadows_lamps; // something is in these pictures
	Fmatrix view, full;
};
struct XrRsIcons
{
	u32 size[2], screen[2], msaa; // of the picture with all icons, and of what is shown
	const Fmatrix* view;
	Fmatrix *project, *full; // for all icons
};
struct XrRsIconsKept
{
	u32 active; // icons are being drawn
	Fmatrix project, full; // as they were before
};
static_assert(sizeof(XrRsFrameStepsHost) == 216 && sizeof(XrRsFrameView) == 184 && sizeof(XrRsFrameKept) == 144 && sizeof(XrRsIcons) == 48 && sizeof(XrRsIconsKept) == 132, "xr_rs: layout differs from graphics/frame/picture.rs");

extern "C" void xr_rs_frame_picture(const XrRsFrameStepsHost& host, const XrRsFrameView& p, XrRsFrameKept& kept);
extern "C" void xr_rs_frame_forward(const XrRsFrameStepsHost& host);
extern "C" void xr_rs_frame_icons_begin(const XrRsFrameStepsHost& host, const XrRsIcons& icons, XrRsIconsKept& kept);
extern "C" void xr_rs_frame_icons_end(const XrRsFrameStepsHost& host, const XrRsIcons& icons, XrRsIconsKept& kept);
