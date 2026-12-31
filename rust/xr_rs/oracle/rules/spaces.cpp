// Random cameras and places.
#include "game.h"
#include "main.h"
#include "device.h"

static Views views;
static Fvector any(float most) { return {real(-most, most), real(-most, most), real(-most, most)}; }
static void any(Fmatrix& m, float most)
{
	for (int i = 0; i < 16; ++i) m.m[i / 4][i % 4] = real(-most, most);
}
static void show(LPCSTR what, const void* at, int count)
{
	printf(" %s", what);
	for (int i = 0; i < count; ++i) printf(" %08x", ((const u32*)at)[i]);
	putchar('\n');
}
void set_up() {}
void step()
{
	const float most = chance(50) ? 1.f : 50.f;
	for (Fmatrix* m : {&views.mView, &views.mProjectHud, &views.mProjectCamAttached, &views.mInvView, &views.mInvProject, &views.mFullTransform}) any(*m, most);
	views.vCameraRight = any(1);
	views.ViewportNear = real(0, 1);
	Fvector v;
	Fmatrix m, p;
	show("out", &views.hud_to_world(v = any(100)), 3);
	show("back", &views.world_to_hud(v = any(100)), 3);
	show("out turned", &views.hud_to_world_dir(v = any(1)), 3);
	show("back turned", &views.world_to_hud_dir(v = any(1)), 3);
	any(p, 2);
	any(m, 2), show("place", &views.hud_to_world(m, p), 16);
	any(m, 2), show("place out", &views.hud_to_world(m), 16);
	any(m, 2), show("place of the camera", &views.cam_to_world(m), 16);
	any(m, 2), show("place back", &views.world_to_hud(m), 16);
	const float size = views.CalcSSADynamic(any(100), real(0, 5));
	show("size", &size, 1);
}
