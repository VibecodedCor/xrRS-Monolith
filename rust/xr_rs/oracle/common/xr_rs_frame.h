#pragma once
#include "xr_rs_lights.h"
#include "xrCDB/Frustum.h"
#include <cstddef>
// The order of a picture in Rust, as far as it is done there: shadow maps of the sun, the rain and the lamps, and what these do
// with them. C++ finds what a map shows and draws it: r4_frame.cpp. Keep in step with rust/xr_rs/src/graphics/frame.

struct XrRsMapVolume // what a shadow map shows
{
	CFrustum frustum;
	Fvector from; // where the light comes from
	Fmatrix xform; // from the world to the map
};
enum { XR_RS_SUN_MAPS = 3, XR_RS_RAIN_LIST = XR_RS_SUN_MAPS }; // the lists are those of the sun's maps, then that of the rain
struct XrRsSunMap // from one picture to the next
{
	XrRsMapVolume volume;
	Fmatrix drawn; // xform when it was drawn last
	u32 kept_until;
	u32 draw; // in this picture
};
struct XrRsRainMap
{
	XrRsMapVolume volume;
};
struct XrRsFrameSun // the sun and the settings, as they are now
{
	const Fmatrix* project;
	Fvector camera, camera_direction, position, direction, color;
	Fvector sizes, delays; // of the maps: in metres, and how many pictures they are kept for
	u32 pixels[XR_RS_SUN_MAPS];
	u32 grass; // throws shadows, in so many of the maps
	float grass_maps, grass_distance, grass_part;
	u32 shafts; // are seen, so that the last map starts at the eye
	float range_near, range, moved, far_end;
	u32 minmax, depth_test, beams;
	float wind_direction, wind_speed, time;
	u32 unused;
};
struct XrRsFrameRain
{
	Fvector camera, camera_direction;
	float fov, aspect, near_plane; // fov in degrees
	float density, wetness;
	float near_end, far_end; // where wet ground begins to fade, and where it ends
	s32 pixels; // how much of the map is used
};
struct XrRsFrameLamps
{
	const CFrustum* view;
	Fvector camera, camera_direction;
	float fov, aspect, near_plane; // fov in degrees
	u32 unasked[2]; // those without and with shadows count as seen
	float quality; // of shadow maps
	u32 beams, beams_seen, whole_beams, beams_smaller;
	u32 grass; // throws shadows
	float grass_maps, grass_reach;
	u32 mirrors; // walls give light back
	float mirrors_least;
	float fog;
	u32 no_shadows;
};
struct XrRsLampJobs;
enum class XrRsMaps : u32 { Sun, Rain, Lamps };
struct XrRsFrameHost
{
	XrRsLightHost lights;
	u32 (*may_work_beside)();
	void (*begin_beside)(XrRsMaps which);
	u32 (*wait_beside)(XrRsMaps which); // 0 if it was not begun
	u32 (*find)(u32 list); // 1: something solid, 2: something that is seen through, 4: only what a lamp belongs to
	void (*draw)(u32 list, u32 priority);
	void (*draw_sorted)(u32 list);
	void (*draw_grass)(float fade);
	void (*see_from)(const Fmatrix& view, const Fmatrix& project);
	void (*see_from_camera)();
	void (*minmax)();

	// Of lamps
	void (*stand)(const Fmatrix& place); // where the body of a lamp is, for a question to the graphics card
	void (*begin_lamps)(const XrRsLampJobs& jobs);
	void (*shadow_phase)(); // what is looked for from now on is for a shadow map
	void (*show)(CObject* O, CDSGraphManager* scene);
	void (*draw_scene)(CDSGraphManager* scene, u32 priority);
	void (*draw_scene_sorted)(CDSGraphManager* scene);
	void (*draw_grass_for_lamp)(XrRsLamp* L);
};
static_assert(sizeof(XrRsMapVolume) == 320 && offsetof(XrRsMapVolume, from) == 244 && offsetof(XrRsMapVolume, xform) == 256 && sizeof(XrRsSunMap) == 392 && sizeof(XrRsRainMap) == 320 &&
              sizeof(XrRsFrameSun) == 168 && offsetof(XrRsFrameSun, grass) == 104 && sizeof(XrRsFrameRain) == 56 && sizeof(XrRsFrameHost) == 384 &&
              sizeof(XrRsFrameLamps) == 104 && sizeof(XrRsLampCounts) == 44, "xr_rs: layout differs from graphics/frame");

extern "C"
{
	void xr_rs_frame_sun_begin(const XrRsFrameHost& host, const XrRsLightNow& now, XrRsSunMap (&maps)[XR_RS_SUN_MAPS], const XrRsFrameSun& sun);
	void xr_rs_frame_sun(const XrRsFrameHost& host, const XrRsLightNow& now, XrRsLightKept& kept, XrRsSunMap (&maps)[XR_RS_SUN_MAPS], const XrRsFrameSun& sun);
	void xr_rs_frame_rain_begin(const XrRsFrameHost& host, const XrRsLightNow& now, XrRsRainMap& map, const XrRsFrameRain& rain);
	void xr_rs_frame_rain(const XrRsFrameHost& host, const XrRsLightNow& now, XrRsRainMap& map, const XrRsFrameRain& rain);
	void xr_rs_frame_lamps_start(); // there is nothing in their shadow maps
	void xr_rs_frame_find_lamps(const XrRsFrameHost& host, const XrRsLightNow& now, const XrRsFrameLamps& set, CDSGraphManager* scene);
	void xr_rs_frame_lamps(const XrRsFrameHost& host, const XrRsLightNow& now, XrRsLightKept& kept, const XrRsFrameLamps& set, bool waiting, XrRsLampCounts& count);
	void xr_rs_frame_lamps_beside(const XrRsLampJobs& jobs); // on another thread
}
