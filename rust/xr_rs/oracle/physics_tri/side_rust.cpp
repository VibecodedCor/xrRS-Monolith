// The collider as the game has it now. What it asks of src/physics/shapes.rs, which owns the list of triangles and the
// marks there, is here.
#include "stdafx.h"
#include "../dcylinder/dCylinder.h"
#include "../ExtendedGeom.h"
#include "../console_vars.h"
#include "../../3rd party/ode/include/ode/objects.h"
#include "dxTriList.h"
#include "rig.h"

struct Calls
{
	size_t (*nearby)(void* ctx, const Fvector* look_up, const int** ids, u8** marks);
	bool (*passable)(void* ctx, u32 material);
	void (*contact)(void* ctx, CDB::TRI* tri, dContactGeom* c);
	void* ctx;
};
struct Body
{
	u32 shape;
	float size[3];
	const dReal *pos, *rot, *velocity;
	dxGeom *geom, *level;
};
struct Memory
{
	dReal* last_pos;
	bool *pushing_neg, *pushing_b_neg;
	CDB::TRI **neg_tri, **b_neg_tri;
	u16* tri_material;
	Fvector *last_aabb_pos, *last_aabb_size;
};
struct Level
{
	const CDB::TRI* tris;
	const Fvector* verts;
};
extern "C" int leaf_collide(const Calls&, const Body&, const Memory&, const Level&, float look_up_scale, int flags, dContactGeom*, int skip);
static_assert(sizeof(Body) == 56 && sizeof(Memory) == 64 && sizeof(dContactGeom) == 56, "layouts known to Rust");

static xr_vector<flags8> g_marks;
static xr_vector<flags8>& marks(dxGeom*) { return g_marks; }
static dxGeom* create() { return dCreateGeom(0); }

static size_t nearby(void* ctx, const Fvector* look_up, const int** ids, u8** marks)
{
	dxGeom* geom = (dxGeom*)ctx;
	auto& near = dGeomGetUserData(geom)->cashed_tries;
	if (look_up)
	{
		XRC.box_query(nullptr, cast_fv(dGeomGetPosition(geom)), *look_up);
		near.clear();
		for (auto& r : XRC.results) near.push_back(r.id);
	}
	g_marks.resize(near.size(), Flags8().assign(0));
	*ids = near.data(), *marks = (u8*)g_marks.data();
	return near.size();
}
static bool passable(void*, u32 material) { return GMLibrary().GetMaterialByIdx(u16(material))->Flags.test(SGameMtl::flPassable); }
static void contact(void* ctx, CDB::TRI* tri, dContactGeom* c)
{
	if (auto callback = dGeomGetUserData((dxGeom*)ctx)->callback) callback(tri, c);
}

static int collide(dxGeom* level, dxGeom* geom, int flags, dContactGeom* contacts, int skip)
{
	dxGeomUserData& d = *dGeomGetUserData(geom);
	const int type = dGeomGetClass(geom);
	const dBodyID b = dGeomGetBody(geom);
	Body body = {type == dSphereClass ? 0u : type == dBoxClass ? 1u : 2u, {}, dGeomGetPosition(geom), dGeomGetRotation(geom), b ? dBodyGetLinearVel(b) : nullptr, geom, level};
	dVector3 sides;
	dGeomBoxGetLengths(geom, sides);
	dVectorSet(body.size, sides);
	const Memory memory = {d.last_pos, &d.pushing_neg, &d.pushing_b_neg, &d.neg_tri, &d.b_neg_tri, &d.tri_material, &d.last_aabb_pos, &d.last_aabb_size};
	CObjectSpace& space = ph_world->ObjectSpace();
	return leaf_collide({nearby, passable, contact, geom}, body, memory, {space.GetStaticTris(), space.GetStaticVerts()}, ph_console::ph_tri_query_ex_aabb_rate, flags, contacts, skip);
}
extern "C" bool leaf_box_may_touch(const Fvector* center, const Fvector* half, const Fvector* corners);
extern "C" bool leaf_box_touches(const Fvector* center, const Fvector* half, const Fvector* corners);
static bool box_may_touch(const Fvector& c, const Fvector& h, const Fvector* v) { return leaf_box_may_touch(&c, &h, v); }
static bool box_touches(const Fvector& c, const Fvector& h, const Fvector* v) { return leaf_box_touches(&c, &h, v); }
const Side side_rust = {create, collide, marks, box_may_touch, box_touches};
