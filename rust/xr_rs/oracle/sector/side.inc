// What the code under test needs of the renderer. Included twice, see side_*.cpp.
struct IRender_Portal { virtual ~IRender_Portal() {} };
#ifdef XR_USE_RUST
class IRender_Sector { public: const u32 number; IRender_Sector() = delete; };
#else
struct IRender_Sector { virtual ~IRender_Sector() {} };
#endif
struct vis_data { Fbox box; };
struct dxRender_Visual { u32 id; vis_data vis; };
typedef dxRender_Visual FHierrarhyVisual;
#include "r__sector.h"
#include "../chunks_excerpt.h"

struct CHOM
{
	const XrRsHom* rust() const { return g_hom; }
	BOOL visible(sPoly& P) { return xr_rs_hom_points_visible(g_hom, P.begin(), P.size()); }
	BOOL visible(Fsphere& S) { return xr_rs_hom_sphere_visible(g_hom, &S, &Device.vCameraPosition); }
};
struct CRender
{
	std::vector<dxRender_Visual*> Visuals;
#ifdef XR_USE_RUST
	dxRender_Visual* getVisual(int id) { return size_t(id) < Visuals.size() ? Visuals[id] : nullptr; }
#else
	dxRender_Visual* getVisual(int id) { return Visuals.at(id); }
#endif
	void LoadSectors(IReader* fs);
#ifdef XR_USE_RUST
	static void unload() { xr_rs_rooms_unload(); }
	static void Calculate() { xr_rs_rooms_follow_camera(); }
#else
	xr_vector<IRender_Sector*> Sectors;
	CSector *pOutdoorSector = nullptr, *pLastSector = nullptr;
	Fvector vLastCameraPos = {0, 0, 0};
	CHOM HOM;
	xr_vector<IRender_Portal*> Portals;
	CDB::MODEL* rmPortals = nullptr;
	IRender_Portal* getPortal(int id) { return Portals.at(id); }
	void unload()
	{
		pLastSector = pOutdoorSector = nullptr;
		vLastCameraPos.set(0, 0, 0);
		xr_delete(rmPortals);
		for (auto& s : Sectors) xr_delete(s);
		for (auto& p : Portals) xr_delete(p);
		Sectors.clear();
		Portals.clear();
	}
	size_t SectorsCount() { return Sectors.size(); }
	IRender_Sector* getSector(int id) { return id >= 0 && id < int(Sectors.size()) ? Sectors[id] : nullptr; }
	int translateSector(IRender_Sector* pSector);
	IRender_Sector* detectSector(const Fvector& P);
	IRender_Sector* detectSector(const Fvector& P, Fvector& D);
	IRender_Sector* detectLastSector(const Fvector& P);
	void detectSectors_sphere(CSector* sector, FixedSet<IRender_Sector*>& m_sectors, const Fvector& b_center, const Fvector& b_dim);
	void detectSectors_frustum(CSector* sector, FixedSet<IRender_Sector*>& m_sectors, CFrustum* _frustum);
	void Calculate();
#endif
};
static struct Persistent { std::vector<int> entered; void OnSectorChanged(int sector) { entered.push_back(sector); } } the_persistent, *g_pGamePersistent = &the_persistent;
static bool g_dedicated_server = false;
static CRender RImplementation;
struct GameLevel
{
	struct { CDB::MODEL Static; CDB::MODEL* GetStaticModel() { return &Static; } CDB::TRI* GetStaticTris() { return Static.get_tris(); } } ObjectSpace;
};
static GameLevel* g_pGameLevel;
static Flags32 psDeviceFlags;
enum { rsDrawPortals = 1 << 3 };
static int ps_r__portal_traverse_stats;
struct xrCriticalSection {};
struct xrCriticalSectionGuard { xrCriticalSectionGuard(xrCriticalSection*) {} };
float r_ssaDISCARD, r_ssaLOD_A, r_ssaLOD_B;

#ifndef XR_USE_RUST
// Looking through the openings, and dark ones, are not compared here.
struct CDSGraphManager
{
	enum { VQ_HOM = 1, VQ_SSA = 2, VQ_FADE = 4 };
	u32 i_options;
	Fvector i_vBase;
	CFrustum i_frustum;
	Fmatrix i_mXFORM;
	CSector* i_start = nullptr;
	xrCriticalSection P_CS;
	sPoly S, D;
	FixedMAP<CSector*, std::pair<xr_vector<CFrustum>, FixedSet<CPortal*>>> m_sector_frustums;
	void fade_portal(CPortal*, float) {}
};
#include "stats.inc"
bool PortalTraverseDbg_Enabled() { return false; }
bool PortalTraverseDbg_IsOptions(u32) { return false; }
PortalTraverseDebugStats& PortalTraverseDbg_Get() { static PortalTraverseDebugStats s; return s; }
#endif
#include "r__sector.inc"

struct TheSide : Side
{
	GameLevel level;
	FixedSet<IRender_Sector*> found;
	std::vector<std::unique_ptr<dxRender_Visual>> visuals;

	// The same questions for both: the original has its class, the engine the functions of Rust
#ifdef XR_USE_RUST
	static const XrRsRooms* rooms() { return xr_rs_rooms_game(); }
	static int count() { return int(xr_rs_rooms_count(rooms())); }
	static IRender_Sector* sector(int i) { return xr_rs_rooms_sector(rooms(), u32(i)); }
	static IRender_Sector* outdoors() { return xr_rs_sector_outdoors(); }
	static IRender_Sector* of_camera() { return xr_rs_sector_of_camera(); }
	static int number(IRender_Sector* S) { return S ? int(S->number) : -1; }
	static IRender_Sector* at(const Fvector& P) { return xr_rs_sector_at(&P); }
	IRender_Sector* towards(const Fvector& P, const Fvector& dir) { return sector(int(xr_rs_rooms_detect_dir(rooms(), level.ObjectSpace.Static.handle(), &P, &dir))); }
	static IRender_Sector* at_camera(const Fvector& P) { return xr_rs_sector_at_camera(&P); }
	static void add_found(void* to, u32 number) { ((FixedSet<IRender_Sector*>*)to)->insert(sector(int(number))); }
	void start(IRender_Sector* S) { found.clear(), found.insert(S); }
	void around(IRender_Sector* S, const Fvector& P, const Fvector& half) { start(S), xr_rs_rooms_around(rooms(), &P, &half, add_found, &found); }
	void within(IRender_Sector* S, CFrustum& F) { start(S), xr_rs_rooms_within(rooms(), &F, add_found, &found); }
#else
	static int count() { return int(RImplementation.SectorsCount()); }
	static IRender_Sector* sector(int i) { return RImplementation.getSector(i); }
	static IRender_Sector* outdoors() { return RImplementation.pOutdoorSector; }
	static IRender_Sector* of_camera() { return RImplementation.pLastSector; }
	static int number(IRender_Sector* S) { return RImplementation.translateSector(S); }
	static IRender_Sector* at(const Fvector& P) { return RImplementation.detectSector(P); }
	static IRender_Sector* towards(const Fvector& P, Fvector dir) { return RImplementation.detectSector(P, dir); }
	static IRender_Sector* at_camera(const Fvector& P) { return RImplementation.detectLastSector(P); }
	void around(IRender_Sector* S, const Fvector& P, const Fvector& half) { RImplementation.detectSectors_sphere((CSector*)S, found, P, half); }
	void within(IRender_Sector* S, CFrustum& F) { RImplementation.detectSectors_frustum((CSector*)S, found, &F); }
#endif

	void add(IRender_Sector* S)
	{
		int i = 0;
		while (i < count() && sector(i) != S) ++i;
		out.add(i < count() ? u32(i) : S ? 0xBAD : u32(-1));
	}
	int load(const LevelData& data) override
	{
		level.ObjectSpace.Static.set(data.verts, data.tris);
		g_pGameLevel = &level;
		for (const Fbox& box : data.boxes) visuals.emplace_back(new dxRender_Visual{u32(visuals.size()), {box}});
		// In the file the geometry is in the other order.
		for (size_t i = visuals.size(); i--;) RImplementation.Visuals.push_back(visuals[i].get());
		g_file_begin = data.file.data(), g_file_end = g_file_begin + data.file.size();
		IReader fs((void*)data.file.data(), int(data.file.size()));
		try { RImplementation.LoadSectors(&fs); }
		catch (const Fatal&) { return -1; }
		catch (const std::out_of_range&) { return -1; } // a number of a model or an opening that there is not
		for (int i = 0; i < count(); ++i) out.add(((CSector*)sector(i))->root()->id);
		add(outdoors()), add(of_camera());
		return count();
	}
	void unload() override
	{
		RImplementation.unload();
		RImplementation.Visuals.clear();
		visuals.clear();
	}
	void look(const Fvector& P) override
	{
		Device.vCameraPosition = P;
		g_pGamePersistent->entered.clear();
		RImplementation.Calculate();
		out.add(u32(g_pGamePersistent->entered.size()));
		for (int i : g_pGamePersistent->entered) out.add(u32(i));
		add(of_camera());
	}

	int detect(int what, const Fvector& P, const Fvector& dir, float range, int from) override
	{
		Fvector half;
		IRender_Sector* S = sector(from);
		switch (what)
		{
		case 0: S = at(P); break;
		case 1: S = towards(P, dir); break;
		case 2: S = at_camera(P); break;
		case 3:
			around(S, P, half.set(_abs(dir.x) * range, _abs(dir.y) * range, _abs(dir.z) * range));
			for (auto& node : found) add(node.key);
			return int(found.size());
		case 4:
			{
				CFrustum F;
				F.p_count = 1;
				F.planes[0].build(P, dir);
				F.planes[0].cache();
				within(S, F);
				for (auto& node : found) add(node.key);
				return int(found.size());
			}
		}
		out.add(u32(number(S)));
		add(S);
		return S != nullptr;
	}
};
