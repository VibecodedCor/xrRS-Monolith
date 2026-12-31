// The calls of the old CWallmarksEngine, passed on to Rust as r4.cpp and r4_R_render.cpp do it.
#include "../../../../common/painter_watch.h"
#include "../../../../common/rust_setting.h"
struct CWallmarksEngine
{
	XrRsMarks* marks = xr_rs_wm_new();
	~CWallmarksEngine() { xr_rs_wm_free(marks); }
	const XrRsMarks* All() const { return marks; }

	void AddStaticWallmark(CDB::TRI* T, const Fvector*, const Fvector& P, ref_shader picture, float s, float ttl, bool, float rotation)
	{
		const CDB::MODEL* level = g_pGameLevel->ObjectSpace.GetStaticModel();
		const ptrdiff_t first = T - level->get_tris();
		if (first < 0 || first >= level->get_tris_count()) return;
		const XrRsWallmark mark = {u32(first), P, s, rotation};
		xr_rs_wm_add(marks, level->handle(), &mark, picture.p, RDEVICE.fTimeGlobal, ttl, [](const Fvector* p)
		{
			const auto* sector = static_cast<CSector*>(RImplementation.detectLastSector(*p));
			return sector ? u32(sector - RImplementation.sectors) : u32(-1);
		});
	}
#ifdef RIG_BONED
	void AddSkeletonWallmark(const Fmatrix* xf, IKinematics* obj, Shader* picture, const Fvector& start, const Fvector& dir, float size, float ttl)
	{
		const XrRsSkinNewMark mark = {xf, start, dir, size, RDEVICE.fTimeGlobal, ttl, &::Random};
		xr_rs_skin_mark(obj, &mark, picture);
	}
	void RemoveSkeletonWallmarksFromObject(IKinematics* obj) { xr_rs_wm_forget(marks, obj); }
#endif
	void UpdateWallmarks() { xr_rs_wm_update(marks, RDEVICE.fTimeGlobal); }
	void clear() { xr_rs_wm_clear(marks); }
	void Render()
	{
		const XrRsMarksCamera camera = {&RImplementation.ViewBase, &Device.mProject, &Device.mView, Device.vCameraPosition, Device.vCameraDirection, Device.vCameraTop, Device.fTimeGlobal,
		                                [](u32 sector) { return RImplementation.GMBase.is_sector_visible(sector == u32(-1) ? nullptr : &RImplementation.sectors[sector]); },
		                                [] { RImplementation.GMBase.draw(XrRsSceneStep::Marks); }};
		const XrRsMarksInView seen = xr_rs_wm_draw(marks, &camera);
		StatisticStub& S = *Device.Statistic;
		S.RenderDUMP_WMS_Count = seen.level, S.RenderDUMP_WMD_Count = seen.models, S.RenderDUMP_WMT_Count = seen.triangles;
	}
};

// Passes what Rust draws on to the backend that the old C++ uses.
static void watch_marks(u32 triangles)
{
	static PainterWatch w = {};
	w.vertices = [](u32 stream, u32 count, u32* first) -> void*
	{
		if (stream != 1) printf("DIFFERS: another stream\n"), exit(1); // Stream::World
		return RCache.Vertex.Lock(count, sizeof(FVF::LIT), *first);
	};
	w.vertices_done = [](u32, u32 count) { RCache.Vertex.Unlock(count, sizeof(FVF::LIT)); };
	w.shader = [](Shader* s, u32 element)
	{
		if (element) printf("DIFFERS: another element\n"), exit(1);
		RCache.set_Shader(s);
	};
	w.state = [](u32 what, u32 to)
	{
		if (what) printf("DIFFERS: another state\n"), exit(1); // State::Cull
		RCache.set_CullMode(to);
	};
	w.draw = [](u32, u32 shape, u32 first, u32 vertices, u32, u32 shapes)
	{
		if (vertices != shapes * 3) printf("DIFFERS: how many corners\n"), exit(1);
		RCache.Render(shape, first, shapes);
	};
	w.transform = [](u32 which, const Fmatrix* m) { which == 0 ? RCache.set_xform_world(*m) : which == 1 ? RCache.set_xform_view(*m) : RCache.set_xform_project(*m); };
	w.hold_shader = [](Shader* s) { ++s->refs; };
	w.drop_shader = [](Shader* s) { --s->refs; };
	xr_rs_painter_watched(&w);
	xr_rs_wm_room_for_rigs(triangles * 3);
}
