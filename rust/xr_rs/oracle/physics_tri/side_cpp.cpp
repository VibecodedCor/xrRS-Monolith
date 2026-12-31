// The C++ collider, from the history of the repository: src/xrPhysics/tri-colliderknoopc
#include "stdafx.h"
#include "../dcylinder/dCylinder.h"
#include "dTriList.cpp"
#include "dTriSphere.cpp"
#include "dTriBox.cpp"
#include "dTriCylinder.cpp"
#include "rig.h"

// The way ODE gets to the collider
static int collide(dxGeom* level, dxGeom* geom, int flags, dContactGeom* contact, int skip)
{
	return dTriListColliderFn(dGeomGetClass(geom))(level, geom, flags, contact, skip);
}
static xr_vector<flags8>& marks(dxGeom* level) { return GetData(level)->gl_cl_tries_state; }
static dxGeom* create() { return dCreateTriList(0, 0, 0); }
static bool box_may_touch(const Fvector& c, const Fvector& h, const Fvector* v) { return aabb_tri_aabb(Point(&c.x), Point(&h.x), (const Point*)v); }
static bool box_touches(const Fvector& c, const Fvector& h, const Fvector* v) { return __aabb_tri(Point(&c.x), Point(&h.x), (const Point*)v); }
const Side side_cpp = {create, collide, marks, box_may_touch, box_touches};
