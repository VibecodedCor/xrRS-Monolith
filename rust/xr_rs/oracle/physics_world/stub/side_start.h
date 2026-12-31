// One side of the comparison: the physics world of its time, with what the engine has for it and random numbers. ../physics_objects uses it too.
#include "stdafx.h"
#include "PHObject.cpp"
#ifdef THEN
#include "dRayMotions.cpp"
#include "tri-colliderknoopc/dTriList.h"
#include "PHWorld.h"
#include "GeometryBits.cpp"
#include "Geometry.cpp"
#include "PHMoveStorage.cpp"
#else
#include "PHMoveStorage.h"
#endif
#include "Physics.cpp"
#include "PHWorld.cpp"
#include "PHGeometryOwner.cpp"
#ifdef THEN
const dReal phInfinity = dInfinity;
extern "C" void dWorldSetAutoEnableDepthSF1(dWorldID, int) {} // of a stepper that nobody used
#include "PHIsland.cpp"
#include "PHCollideValidator.cpp"
#include "PHContactBodyEffector.cpp"
#include "ph_rules.cpp"
#endif
#include "physics_scripted.cpp"
#include "side.h"

// ---- what the engine has ----

ISpatial_DB g_objects, *g_SpatialSpace = &g_objects, *g_SpatialSpacePhysic = &g_objects;
CGameMtlLibrary g_materials, *PGMLib = &g_materials;
#ifndef REAL_OBJECTS
SAllDDWParams worldDisablingParams;
#endif
u32 g_dead_body_collision;
#ifndef THEN
int phIterations = 18; // The game has it from Rust, which only gives it that name on Windows.
#endif
int ph_console::ph_tri_clear_disable_count = 10;
float ph_console::ph_step_time = 0.01f;
BOOL ph_console::g_bDebugDumpPhysicsStep = 0;
#ifndef REAL_OBJECTS
float ph_console::phRigidBreakWeaponFactor = 1, ph_console::phBreakCommonFactor = 0.01f;
#endif
float ph_console::ph_tri_query_ex_aabb_rate = 1.3f;
xrXRC XRC;

// ---- random numbers and notes, the same for both sides as long as they do the same ----

static u64 g_state;
static int g_style;
static u32 below(u32 n)
{
	g_state += 0x9E3779B97F4A7C15ull;
	u64 z = g_state;
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return u32((z ^ (z >> 31)) >> 32) % n;
}
u32 any_below(u32 n) { return below(n); }
static float unit() { return float(below(1 << 24)) / (1 << 24); }
static float span(float a) { const float x = (unit() * 2 - 1) * a; return g_style == 1 ? floorf(x * 8) / 8 : x; }

static Numbers* g_out;
#ifdef WHO // build with SAN=-DWHO=705: tells from where number 705 is written, for addr2line
__attribute__((noinline)) static void put(float v)
{
	if (g_out->count == WHO) printf("WHO %p\n", __builtin_return_address(0));
	if (g_out->count < g_out->room) g_out->v[g_out->count++] = v;
}
#else
static void put(float v) { if (g_out->count < g_out->room) g_out->v[g_out->count++] = v; }
#endif
void note(int what, std::initializer_list<float> numbers)
{
	put(float(what));
	for (float v : numbers) put(v);
}
static inline __attribute__((always_inline)) void put(const dReal* v, int count) { for (int i = 0; i < count; ++i) put(v[i]); }

static Fmatrix any_pose(float far)
{
	Fmatrix m;
	m.setHPB(span(3), span(1.5f), span(3));
	m.c.set(span(far), span(far), span(far));
	return m;
}
static SBoneShape any_shape()
{
	SBoneShape s;
	const Fmatrix turned = any_pose(0.4f);
	s.type = u16(1 + below(3));
	s.flags.assign(u16(below(16)));
	s.box.m_rotate.set(turned);
	s.box.m_translate = s.sphere.P = s.cylinder.m_center = turned.c;
	const auto side = [] { return below(8) ? 0.05f + unit() * 0.4f : unit() * 0.01f; }; // the engine makes thin boxes thicker
	s.box.m_halfsize.set(side(), side(), side());
	s.sphere.R = 0.1f + unit() * 0.4f;
	s.cylinder.m_direction = turned.j, s.cylinder.m_radius = 0.1f + unit() * 0.4f, s.cylinder.m_height = 0.2f + unit();
	return s;
}

static CObjectSpace g_level;
static void make_level()
{
	enum { SIDE = 16 };
	const int kind = below(3);
	std::vector<Fvector> verts;
	std::vector<CDB::TRI> tris;
	for (int x = 0; x <= SIDE; ++x)
		for (int z = 0; z <= SIDE; ++z)
			verts.push_back(Fvector().set((x - SIDE / 2) * 1.5f, kind == 0 ? 0 : kind == 1 ? unit() : float(!below(5)), (z - SIDE / 2) * 1.5f));
	for (u32 x = 0; x < SIDE; ++x)
		for (u32 z = 0; z < SIDE; ++z)
			for (int half = 0; half < 2; ++half)
			{
				const u32 a = x * (SIDE + 1) + z, b = a + 1, c = a + SIDE + 1, d = c + 1;
				CDB::TRI t = {};
				if (half) t.verts[0] = b, t.verts[1] = d, t.verts[2] = c;
				else t.verts[0] = a, t.verts[1] = b, t.verts[2] = c;
				t.material = below(8), t.suppress = below(4), t.sector = below(100);
				tris.push_back(t);
			}
	CDB::MODEL& m = g_level.model;
	m.rust = xr_rs_cdb_model_new(verts.data(), u32(verts.size()), tris.data(), u32(tris.size()), &m.verts, &m.tris);
	xr_rs_cdb_model_build_tree(m.rust);
	g_level.volume.set(-100, -10, -100, 100, 100, 100);
}

#ifdef THEN
// Empty memory for the old ODE, so that numbers that nobody sets are the same on both sides. Rust gives empty memory.
extern "C" void dSetAllocHandler(void* (*)(size_t));
static void* zeroed(size_t size) { return calloc(1, size); }
static u16 count_down() { return ph_world->disable_count; }
static float time_left() { return ph_world->m_frame_time; }
#else
static u16 count_down() { return ph_world->DisableCount(); }
static float time_left() { return ph_world->FrameTime(); }
#endif


static CRenderDeviceBase g_device;

// Random numbers for everything the world is told from outside
static void begin_side(unsigned seed, int style)
{
#ifdef THEN
	dSetAllocHandler(zeroed);
#endif
	g_state = seed, g_style = style;
	static float unused[8];
	static Numbers nowhere;
	nowhere = {unused, 0, 8};
	g_out = &nowhere;
	for (int i = 0; i < 8; ++i)
	{
		SGameMtl& m = g_materials.all[i];
		m.ID = i;
		m.Flags.flags = 0;
		if (below(2)) m.Flags.flags |= SGameMtl::flBounceable;
		if (i && !below(4)) m.Flags.flags |= SGameMtl::flPassable;
		if (!below(3)) m.Flags.flags |= SGameMtl::flLiquid;
		if (!below(2)) m.Flags.flags |= u32(SGameMtl::flSlowDown);
		const auto factor = [] { return below(3) ? 1.f : g_style == 2 && !below(6) ? 0.f : unit() * 3; };
		m.fPHFriction = factor(), m.fPHDamping = factor(), m.fPHSpring = factor() + 0.01f, m.fPHBounceStartVelocity = factor(), m.fPHBouncing = unit();
		m.fFlotationFactor = unit();
	}
	worldDisablingParams.objects_params.L2frames = u16(1 + below(6));
	ph_console::ph_tri_clear_disable_count = int(below(4));
	ph_console::ph_step_time = below(3) ? 0.01f : 0.02f;
	g_dead_body_collision = below(3);
	phTimefactor = below(3) ? 1.f : 0.5f;
	phIterations = 5 + below(15);
	g_device.fTimeDelta = unit() * 0.05f;
	ph_console::ph_tri_query_ex_aabb_rate = 1 + unit();
	make_level();
}
