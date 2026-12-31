// What a level made by chance is, and a look at it.
#pragma once
struct CameraStub
{
	Fvector vCameraPosition, vCameraPosition_saved;
	float near_plane;
	u32 dwFrame;
};
extern CameraStub Camera;

// The occlusion buffer of the engine, for both sides.
struct XrRsHom;
struct XrRsHomFrame
{
	const Fmatrix* full_transform;
	Fvector camera;
	u32 number;
};
extern "C"
{
	XrRsHom* xr_rs_hom_new(CRandom* random);
	u32 xr_rs_hom_load(const XrRsHom* hom, const void* file, u32 size, void (*invalid)(const Fvector* corners));
	void xr_rs_hom_unload(const XrRsHom* hom);
	void xr_rs_hom_render(const XrRsHom* hom, const XrRsHomFrame* frame);
	bool xr_rs_hom_sphere_visible(const XrRsHom* hom, const Fsphere* sphere, const Fvector* camera);
	bool xr_rs_hom_points_visible(const XrRsHom* hom, const Fvector* points, u32 count);
}
extern XrRsHom* g_hom;

struct LevelData
{
	std::vector<u8> file; // the chunks of portals and sectors
	std::vector<Fbox> boxes; // of the geometry of each sector
	std::vector<Fvector> verts; // for rays
	std::vector<u32> tris; // three corners and TRI::dummy each
};
struct ThingData // something that moves
{
	Fsphere sphere;
	int sector;
	bool lamp, hud, lost;
};
struct WalkData
{
	Fvector ambient;
	float far_plane, detail;
	std::vector<ThingData> things;
	int start;
	Fvector eye;
	Fmatrix xform, view, project;
	u32 options;
	bool draw_all, stats, clear, fade;
	float ssa[3];
};
