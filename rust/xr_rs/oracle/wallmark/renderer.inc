// What CWallmarksEngine needs of the renderer. Included once in each side.
#ifndef RIG_BONED // ../common/boned.h has locks
struct xrCriticalSection { void Enter() {} void Leave() {} };
struct xrCriticalSectionGuard { xrCriticalSectionGuard(xrCriticalSection&) {} };
#endif
// Of xr_unordered_map no order is promised. This one has that of the Rust: what came first is first.
template <class K, class V> struct xr_unordered_map : std::vector<std::pair<K, V>>
{
	V& operator[](const K& k)
	{
		for (auto& p : *this) if (p.first == k) return p.second;
		this->push_back({k, V()});
		return this->back().second;
	}
};
class IRender_Sector {};
class CSector : public IRender_Sector {};
struct Shader
{
	u32 id;
	int refs;
};
static Shader g_shaders[3] = {{0}, {1}, {2}};
struct ref_shader
{
	Shader* p;
	ref_shader(Shader* s = nullptr) : p(s) { if (p) ++p->refs; }
	ref_shader(const ref_shader& r) : ref_shader(r.p) {}
	ref_shader& operator=(const ref_shader& r)
	{
		if (r.p) ++r.p->refs;
		if (p) --p->refs;
		p = r.p;
		return *this;
	}
	~ref_shader() { if (p) --p->refs; }
	bool operator==(const ref_shader& r) const { return p == r.p; }
};
static u32 shaders_held() { return g_shaders[0].refs + g_shaders[1].refs + g_shaders[2].refs; }
struct GeomStub { u32 vb_stride = sizeof(FVF::LIT); };
struct ref_geom
{
	GeomStub g;
	void create(u32, int, void*) {}
	void destroy() {}
	GeomStub* operator->() { return &g; }
};
struct TimerStub { void Begin() {} void End() {} };
struct StatisticStub { TimerStub RenderDUMP_WM; u32 RenderDUMP_WMS_Count, RenderDUMP_WMD_Count, RenderDUMP_WMT_Count; };
struct RenderDevice
{
	Fmatrix mProject, mView;
	Fvector vCameraPosition, vCameraDirection, vCameraTop;
	float fTimeGlobal;
	u32 dwFrame;
	StatisticStub stats, *Statistic = &stats;
};
static RenderDevice Camera;
#define Device Camera
#undef RDEVICE
#define RDEVICE Camera

static Answer* g_out;
enum { D3DPT_TRIANGLELIST = 4, CULL_NONE = 1, CULL_CCW = 3 };
// Notes what is drawn.
struct BackendStub
{
	bool quiet = false;
	struct
	{
		BackendStub* backend;
		std::vector<FVF::LIT> memory;
		int Buffer() { return 0; }
		void* Lock(u32 count, u32, u32& offset)
		{
			offset = 0;
			memory.resize(count);
			return memory.data();
		}
		void Unlock(u32 count, u32)
		{
			if (!count || backend->quiet) return; // the C++ locked it before it knew whether there is anything to draw
			g_out->part("the corners drawn");
			g_out->add(count);
			for (u32 i = 0; i < count; ++i)
			{
				g_out->add(&memory[i].p.x, 3);
				g_out->add(memory[i].color);
				g_out->add(&memory[i].t.x, 2);
			}
		}
	} Vertex = {this};
	void set_Shader(const ref_shader& s) { set_Shader(s.p); }
	void set_Shader(Shader* s) { if (quiet) return; g_out->part("the calls to draw"); g_out->add(s->id); }
	void set_Geometry(const ref_geom&) {}
	void set_CullMode(int m) { if (!quiet) g_out->add(m); }
	void Render(int, u32 offset, u32 count) { if (quiet) return; g_out->add(offset); g_out->add(count); }
	void xform(const char* which, const Fmatrix& m) { if (!quiet) g_out->part(which), g_out->add(&m._11, 16); }
	void set_xform_world(const Fmatrix& m) { xform("the matrix of the world", m); }
	void set_xform_view(const Fmatrix& m) { xform("the matrix of the camera", m); }
	void set_xform_project(const Fmatrix& m) { xform("the matrix of the projection", m); }
};
static BackendStub RCache;
class CWallmarksEngine;
enum class XrRsSceneStep { Marks };
struct CRender
{
	CWallmarksEngine* Wallmarks = nullptr;
	CFrustum ViewBase;
#ifdef RENDERER_EXTRA
	RENDERER_EXTRA
#endif
	CSector sectors[4];
	u32 seed;
	struct
	{
		CSector* first;
		u32 visible;
		bool is_sector_visible(CSector* s) { return !s || visible >> (s - first) & 1; }
		void r_dsgraph_render_wmarks()
		{
			if (RCache.quiet) return;
			g_out->part("the parts of the level that are marks");
			g_out->add(&Camera.mProject._11, 16), g_out->add(&Camera.mView._11, 16);
		}
		void draw(XrRsSceneStep) { r_dsgraph_render_wmarks(); }
	} GMBase;
	IRender_Sector* detectLastSector(const Fvector& P)
	{
		const int cell[3] = {iFloor(P.x / 4), iFloor(P.y / 4), iFloor(P.z / 4)};
		const u32 i = hash_of(cell, 12, seed) % 5;
		return i < 4 ? &sectors[i] : nullptr;
	}
};
static CRender RImplementation;
static CRender* const Render = &RImplementation;
struct GameLevel
{
	struct Space
	{
		CDB::MODEL Static;
		CDB::MODEL* GetStaticModel() { return &Static; }
		CDB::TRI* GetStaticTris() { return Static.get_tris(); }
		Fvector* GetStaticVerts() { return Static.get_verts(); }
	} ObjectSpace;
};
static GameLevel* g_pGameLevel;
static float ps_r__WallmarkTTL, ps_r__WallmarkSHIFT = 0.0001f, ps_r__WallmarkSHIFT_V = 0.0001f;
static float r_ssaDISCARD;
