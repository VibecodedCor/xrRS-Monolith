// The engine's marks on a level, with what they need. Included twice, see side_*.cpp.
#include "../../../renderer.inc"
template <class T> using intrusive_ptr = std::shared_ptr<T>;

#ifdef XR_USE_RUST
class IKinematics;
#include "xr_rs_wallmark.h"
#include "../../../engine_marks.inc"
#else
struct CKinematics;
struct CSkeletonWallmark
{
	ref_shader Shader() { return {}; }
	CKinematics* Parent() { return nullptr; }
	u32 VCount() { return 0; }
	float TimeStart() { return 0; }
	float TimeEnd() { return 0; }
	Fsphere m_Bounds;
};
struct CKinematics
{
	void RenderWallmark(intrusive_ptr<CSkeletonWallmark>, FVF::LIT*&, u32, u32) {}
	void AddWallmark(const Fmatrix*, const Fvector&, const Fvector&, ref_shader, float, float) {}
};
#include "WallmarksEngine.h"
#include "WallmarksEngine.inc"
#endif
#undef Device

struct TheSide : Side
{
	GameLevel level;
	const LevelData& data;
	CWallmarksEngine* W;

	TheSide(const LevelData& _data) : data(_data)
	{
		level.ObjectSpace.Static.set(data.verts, data.tris);
		enter();
#ifdef XR_USE_RUST
		watch_marks(ROOM);
#endif
		W = new CWallmarksEngine();
	}
	~TheSide()
	{
		enter();
		delete W;
		if (shaders_held()) printf("DIFFERS: %u pictures not given back\n", shaders_held()), exit(1);
	}
	void enter()
	{
		g_out = &out;
		g_pGameLevel = &level;
		RImplementation.seed = data.seed;
		RImplementation.GMBase.first = RImplementation.sectors;
		ps_r__WallmarkTTL = data.lasts;
		Camera.fTimeGlobal = now;
#ifdef XR_USE_RUST
		set_rust_setting("ps_r__WallmarkTTL", ps_r__WallmarkTTL);
#endif
	}
	bool made_now; // a mark
	size_t add(u32 shader, u32 sector, const Fsphere& bounds, float start, float lasts, const FVF::LIT* corners, u32 count)
	{
		out.part("a mark");
		out.add(shader);
		out.add(sector);
		out.add(&bounds.P.x, 4);
		out.add(&start, 1);
		out.add(&lasts, 1);
		out.add(count);
		if (start != now) return 1;
		// All of them every time would take too long: those of the mark that was made last.
		made_now = true;
		out.part("the corners of a mark");
		for (u32 i = 0; i < count; ++i)
		{
			const FVF::LIT& v = corners[i];
			out.add(&v.p.x, 3);
			out.add(v.color);
			out.add(&v.t.x, 2);
		}
		counts.corners += count;
		counts.most = _max(counts.most, u64(count));
		return 1;
	}
	size_t state()
	{
		size_t count = 0;
		made_now = false;
#ifdef XR_USE_RUST
		struct Context { TheSide& side; size_t& count; } ctx = {*this, count};
		xr_rs_wm_list(W->All(), &ctx, [](void* ctx, const XrRsMarkListed* m)
		{
			Context& c = *(Context*)ctx;
			if (m->body) printf("DIFFERS: a mark on a model\n"), exit(1);
			c.count += c.side.add(((const Shader*)m->shader)->id, m->sector, m->bounds, m->start, m->lasts, m->corners, m->count);
		});
#else
		for (auto* slot : W->marks)
			for (auto& [sector, marks] : slot->static_items)
				for (auto* m : marks) count += add(slot->shader.p->id, sector ? u32((CSector*)sector - RImplementation.sectors) : u32(-1), m->bounds, m->m_fTimeStart, m->m_fTimeEnd, m->verts.data(), u32(m->verts.size()));
#endif
		return count;
	}
	void shoot(const Shot& s) override
	{
		enter();
		CDB::TRI* tri = level.ObjectSpace.GetStaticTris() + s.tri;
		W->AddStaticWallmark(tri, level.ObjectSpace.GetStaticVerts(), s.at, ref_shader(&g_shaders[s.texture]), s.size, s.lasts, false, s.turned);
		const size_t before = made;
		made = state();
		++(made > before ? counts.made : made_now ? counts.replaced : counts.missed);
	}
	size_t made = 0;
	void update(bool quiet) override
	{
		enter();
		const size_t before = made;
		W->UpdateWallmarks();
		if (quiet) return;
		made = state();
		counts.over += before - made;
	}
	void look(const LookData& l) override
	{
		enter();
		Camera.mProject = Camera.mView = l.xform;
		Camera.vCameraPosition = l.eye;
		Camera.vCameraDirection.set(l.eye.z + 0.3f, l.eye.x, l.eye.y + 1).normalize();
		Camera.vCameraTop.set(0, 1, 0);
		RImplementation.ViewBase.CreateFromMatrix(const_cast<Fmatrix&>(l.xform), FRUSTUM_P_ALL);
		RImplementation.GMBase.visible = l.sectors;
		r_ssaDISCARD = l.discard;
#ifdef XR_USE_RUST
		set_rust_setting("r_ssaDISCARD", r_ssaDISCARD);
#endif
		RCache.quiet = l.quiet;
		W->Render();
		if (l.quiet) return;
		out.part("the matrices afterwards");
		out.add(&Camera.mProject._11, 16), out.add(&Camera.mView._11, 16);
		out.part("the statistics");
		out.add(Camera.stats.RenderDUMP_WMS_Count);
		out.add(Camera.stats.RenderDUMP_WMD_Count);
		out.add(Camera.stats.RenderDUMP_WMT_Count);
		counts.drawn += Camera.stats.RenderDUMP_WMS_Count;
	}
	void clear() override
	{
		enter();
		W->clear();
		made = state();
	}
};
