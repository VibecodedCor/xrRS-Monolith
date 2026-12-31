// Does the same things to shapes, spaces and bodies in ODE as it was and in what the game has now, and
// compares everything after each of them: ../physics_ode/rig.h
#include "rig.h"
#include "../../../physics_ode/stub/ode.h"
#include "../3rd party/ode/ode/src/collision_kernel.h"
#include "../3rd party/ode/ode/src/objects.h"

#define NAMES(DO) \
	DO(dxWorld*, dWorldCreate, ()) \
	DO(void, dWorldDestroy, (dxWorld*)) \
	DO(dxBody*, dBodyCreate, (dxWorld*)) \
	DO(void, dBodyDestroy, (dxBody*)) \
	DO(void, dBodySetPosition, (dxBody*, float, float, float)) \
	DO(void, dBodySetRotation, (dxBody*, const float*)) \
	DO(dxGeom*, dCreateSphere, (dxSpace*, float)) \
	DO(dxGeom*, dCreateBox, (dxSpace*, float, float, float)) \
	DO(dxGeom*, dCreateCCylinder, (dxSpace*, float, float)) \
	DO(dxGeom*, dCreateCylinder, (dxSpace*, float, float)) \
	DO(dxGeom*, dCreatePlane, (dxSpace*, float, float, float, float)) \
	DO(dxGeom*, dCreateRay, (dxSpace*, float)) \
	DO(dxGeom*, dCreateGeomTransform, (dxSpace*)) \
	DO(void, dGeomTransformSetGeom, (dxGeom*, dxGeom*)) \
	DO(void, dGeomTransformSetInfo, (dxGeom*, int)) \
	DO(void, dGeomTransformSetCleanup, (dxGeom*, int)) \
	DO(void, dGeomDestroy, (dxGeom*)) \
	DO(void, dGeomSetBody, (dxGeom*, dxBody*)) \
	DO(void, dGeomSetPosition, (dxGeom*, float, float, float)) \
	DO(void, dGeomSetRotation, (dxGeom*, const float*)) \
	DO(void, dGeomGetAABB, (dxGeom*, float*)) \
	DO(void, dGeomMoved, (dxGeom*)) \
	DO(void, dGeomSetCategoryBits, (dxGeom*, unsigned long)) \
	DO(void, dGeomSetCollideBits, (dxGeom*, unsigned long)) \
	DO(dxSpace*, dSimpleSpaceCreate, (dxSpace*)) \
	DO(void, dSpaceSetCleanup, (dxSpace*, int)) \
	DO(void, dSpaceAdd, (dxSpace*, dxGeom*)) \
	DO(void, dSpaceRemove, (dxSpace*, dxGeom*)) \
	DO(int, dSpaceGetNumGeoms, (dxSpace*)) \
	DO(void, dSpaceClean, (dxSpace*)) \
	DO(void, dSpaceDestroy, (dxSpace*)) \
	DO(void, dGeomSphereSetRadius, (dxGeom*, float)) \
	DO(float, dGeomSphereGetRadius, (dxGeom*)) \
	DO(void, dGeomBoxSetLengths, (dxGeom*, float, float, float)) \
	DO(void, dGeomBoxGetLengths, (dxGeom*, float*)) \
	DO(void, dGeomCylinderSetParams, (dxGeom*, float, float)) \
	DO(void, dGeomCylinderGetParams, (dxGeom*, float*, float*)) \
	DO(void, dGeomPlaneGetParams, (dxGeom*, float*)) \
	DO(void, dGeomRaySetLength, (dxGeom*, float)) \
	DO(float, dGeomRayGetLength, (dxGeom*)) \
	DO(void, dGeomRaySet, (dxGeom*, float, float, float, float, float, float)) \
	DO(void, dGeomRayGet, (dxGeom*, float*, float*)) \
	DO(dxGeom*, dGeomTransformGetGeom, (dxGeom*)) \
	DO(int, dGeomGetClass, (dxGeom*)) \
	DO(dxBody*, dGeomGetBody, (dxGeom*)) \
	DO(dxGeom*, dGeomGetBodyNext, (dxGeom*)) \
	DO(const float*, dGeomGetPosition, (dxGeom*)) \
	DO(const float*, dGeomGetRotation, (dxGeom*)) \
	DO(void, dGeomSetData, (dxGeom*, void*)) \
	DO(void*, dGeomGetData, (dxGeom*)) \
	DO(unsigned long, dGeomGetCollideBits, (dxGeom*)) \
	DO(int, dCollide, (dxGeom*, dxGeom*, int, dContactGeom*, int))
#define DECLARE(result, name, args) result name args; result then_##name args;
extern "C" { NAMES(DECLARE) }
struct Api
{
#define FIELD(result, name, args) result(*name) args;
	NAMES(FIELD)
	void (*find_bounds)(dxGeom*);
};
// computeAABB(), which was a virtual function: whatever the flags say
static void then_find_bounds(dxGeom* g)
{
	const int flags = g->gflags;
	float unused[6];
	g->gflags |= GEOM_AABB_BAD;
	then_dGeomGetAABB(g, unused);
	g->gflags = flags;
}
#define THEN(result, name, args) then_##name,
#define NOW(result, name, args) name,
static const Api then_api = {NAMES(THEN) then_find_bounds}, now_api = {NAMES(NOW) dxComputeAABB};

extern "C" void dMessage(int, const char*, ...);
void dMessage(int, const char*, ...) {}
extern "C" void dDebug(int, const char*, ...) { abort(); }

enum { CONTACTS, BOUNDS, PLACES, LISTS, MAKING, QUESTIONS, TYPES };
const char* const type_name[TYPES] = {"contacts", "bounds", "places", "lists", "making and deleting", "questions"};

enum { max_bodies = 3, max_spaces = 3, max_shapes = 10, max_seen = 24 };

// Room for contacts. Two boxes give 8 contacts even if there is room for only 7. ODE then has room for 65535 more, and
// a space in a space says that it found some -65530: the next contacts go far before the ones already there.
static dContact* middle_of_much_room()
{
	const size_t half = size_t(1) << 20;
	static dContact* const all = (dContact*)calloc(2 * half, sizeof(dContact)); // the system gives only what is used
	if (!all) abort();
	return all + half;
}

typedef dxGeomTransform Transform;

// It was the first kind that the game made, and now it has a number of its own.
enum { then_cylinder = dTriListClass };
static float kind(int type) { return float(type == then_cylinder ? int(dCylinderClassUser) : type); }

// ---- What is gone stays in the lists as 0.
struct Scene
{
	const Api& api;
	dxWorld* world;
	dxBody* bodies[max_bodies];
	dxSpace* spaces[max_spaces];
	dxGeom* shapes[max_shapes] = {};
	dContact contacts[max_seen] = {};
	int n = 0;
	float bounds[6] = {}, answers[16] = {};

	explicit Scene(const Api& api) : api(api)
	{
		world = api.dWorldCreate();
		for (dxBody*& b : bodies) b = api.dBodyCreate(world);
		for (dxSpace*& s : spaces) s = make_space();
	}
	Scene(const Scene&) = delete;
	dxSpace* make_space() const { return api.dSimpleSpaceCreate(0); }
	~Scene()
	{
		for (dxGeom*& g : shapes) if (g) destroy(g);
		for (int i = max_spaces - 1; i >= 0; --i) api.dGeomDestroy(spaces[i]);
		for (dxBody* b : bodies) api.dBodyDestroy(b);
		api.dWorldDestroy(world);
	}

	// All that can be asked of a shape
	void ask(dxGeom* g)
	{
		Out to = answers;
		int mark = 0;
		api.dGeomSetData(g, &mark);
		*to++ = float(api.dGeomGetData(g) == &mark), *to++ = kind(api.dGeomGetClass(g)), *to++ = id(api.dGeomGetBody(g)), *to++ = id(api.dGeomGetBodyNext(g));
		*to++ = float(api.dGeomGetCollideBits(g) & 0xffff);
		if (g->pos) *to++ = api.dGeomGetPosition(g)[1], *to++ = api.dGeomGetRotation(g)[6];
		switch (g->type)
		{
		case dSphereClass: *to++ = api.dGeomSphereGetRadius(g); break;
		case dBoxClass: api.dGeomBoxGetLengths(g, to); break;
		case dPlaneClass: api.dGeomPlaneGetParams(g, to); break;
		case dRayClass: *to++ = api.dGeomRayGetLength(g), api.dGeomRayGet(g, to, to + 3); break;
		case dGeomTransformClass: *to++ = id(api.dGeomTransformGetGeom(g)); break;
		case dCCylinderClass: break;
		case then_cylinder:
		case dCylinderClassUser: api.dGeomCylinderGetParams(g, to, to + 1);
		}
	}

	Transform* owner(const dxGeom* g) const
	{
		for (dxGeom* s : shapes) if (s && s->type == dGeomTransformClass && ((Transform*)s)->obj == g) return (Transform*)s;
		return 0;
	}
	void destroy(dxGeom*& g)
	{
		dxGeom* const old = g;
		if (Transform* t = owner(old)) api.dGeomTransformSetCleanup(t, 0), api.dGeomTransformSetGeom(t, 0);
		if (old->type == dGeomTransformClass && ((Transform*)old)->cleanup) // takes the shape in it along
			for (dxGeom*& s : shapes) if (s && s == ((Transform*)old)->obj) s = 0;
		api.dGeomDestroy(old);
		g = 0;
	}

	// Pointers as numbers
	float id(const void* p) const
	{
		if (!p) return 0;
		for (int i = 0; i < max_bodies; ++i) if (p == bodies[i]) return float(100 + i);
		for (int i = 0; i < max_spaces; ++i) if (p == spaces[i]) return float(200 + i);
		for (int i = 0; i < max_shapes; ++i) if (p == shapes[i]) return float(300 + i);
		return -1;
	}
	float tome(dxGeom** p) const // what it leads to
	{
		if (!p) return 0;
		for (int i = 0; i < max_spaces; ++i) if (p == &spaces[i]->first) return float(400 + i);
		return id((char*)p - offsetof(dxGeom, next));
	}
	float place(const float* pos, const dxGeom* own) const // whose place it uses
	{
		if (!pos) return 0;
		for (int i = 0; i < max_bodies; ++i) if (pos == bodies[i]->pos) return float(100 + i);
		for (dxGeom* s : shapes) if (s && s->type == dGeomTransformClass && pos == ((Transform*)s)->final_pos) return id(s);
		return 1;
	}

	enum { geom_numbers = 36, space_numbers = 6, more = 20, count = max_bodies * 17 + max_spaces * (geom_numbers + space_numbers) + max_shapes * (geom_numbers + more) + 7 + 16 + max_seen * 11 };
	Out geom(Out to, const dxGeom* g) const
	{
		*to++ = kind(g->type), *to++ = float(g->gflags), *to++ = id(g->body), *to++ = id(g->body_next), *to++ = place(g->pos, g);
		*to++ = id(g->next), *to++ = tome(g->tome), *to++ = id(g->parent_space), *to++ = float(g->category_bits & 0xffff), *to++ = float(g->collide_bits & 0xffff);
		for (float a : g->aabb) *to++ = a;
		for (int i = 0; i < 4; ++i) *to++ = g->pos ? g->pos[i] : 0;
		for (int i = 0; i < 12; ++i) *to++ = g->R ? g->R[i] : 0;
		return to + 4;
	}
	void write(Out to) const
	{
		Out const start = to;
		std::fill(to, to + count, 0.f);
		for (dxBody* b : bodies)
		{
			*to++ = id(b->geom);
			memcpy(to, b->pos, 16), memcpy(to + 4, b->R, 48), to += 16;
		}
		for (dxSpace* s : spaces)
		{
			to = geom(to, s);
			*to++ = float(s->count), *to++ = id(s->first), *to++ = float(s->cleanup), *to++ = float(s->current_index), *to++ = id(s->current_geom), *to++ = float(s->lock_count);
		}
		for (dxGeom* g : shapes)
		{
			if (!g) { to += geom_numbers + more; continue; }
			to = geom(to, g);
			if (g->type == dGeomTransformClass)
			{
				Transform* const t = (Transform*)g;
				to[0] = id(t->obj), to[1] = float(t->cleanup), to[2] = float(t->infomode);
				memcpy(to + 3, t->final_pos, 16), memcpy(to + 7, t->final_R, 48);
			}
			to += more;
		}
		*to++ = float(n);
		for (float a : bounds) *to++ = a;
		for (float a : answers) *to++ = a;
		for (const dContact& c : contacts)
		{
			for (int k = 0; k < 3; ++k) *to++ = c.geom.pos[k], *to++ = c.geom.normal[k];
			*to++ = c.geom.depth, *to++ = id(c.geom.g1), *to++ = id(c.geom.g2), *to++ = float(c.surface.mode), ++to;
		}
		if (to != start + count) abort();
	}
};

static void random_turn(float* R)
{
	float q[4] = {num(1), num(1), num(1), num(1)};
	const float l = 1 / sqrtf(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]);
	for (float& k : q) k *= l;
	const float a = q[0], i = q[1], m = q[2], n = q[3];
	const float r[12] = {1 - 2 * (m * m + n * n), 2 * (i * m - a * n), 2 * (i * n + a * m), 0, 2 * (i * m + a * n), 1 - 2 * (i * i + n * n), 2 * (m * n - a * i), 0,
		2 * (i * n - a * m), 2 * (m * n + a * i), 1 - 2 * (i * i + m * m), 0};
	for (int k = 0; k < 12; ++k) R[k] = below(20) ? r[k] : num(1);
}

// ---- the same random act on both
static int act(Scene& s)
{
	const Api& api = s.api;
	dxGeom*& g = s.shapes[below(max_shapes)];
	dxGeom*& other = s.shapes[below(max_shapes)];
	const int which = below(max_spaces), which2 = below(max_spaces);
	dxSpace*& space = s.spaces[which];
	dxBody* const body = s.bodies[below(max_bodies)];
	const float x = num(4), y = num(4), z = num(4), size = above_zero(2), size2 = above_zero(2), size3 = above_zero(2);
	const int what = below(46), kind = below(9);
	float R[12];
	random_turn(R);
	s.n = 0;
	std::fill(s.bounds, s.bounds + 6, 0.f), std::fill(s.answers, s.answers + 16, 0.f);
	memset((void*)s.contacts, 0, sizeof s.contacts);
	if (!g)
	{
		dxSpace* const in = below(2) ? space : 0;
		switch (kind)
		{
		case 0: g = api.dCreateSphere(in, size); break;
		case 1:
		case 2: g = api.dCreateBox(in, size, size2, size3); break;
		case 3: g = api.dCreateCCylinder(in, size, size2); break;
		case 4: g = api.dCreatePlane(in, 0, 0, 1, z); break;
		case 5: g = api.dCreateRay(in, size * 4); break;
		case 6: g = api.dCreateCylinder(in, size, size2); break;
		default: g = api.dCreateGeomTransform(in); api.dGeomTransformSetInfo(g, below(2));
		}
		if (g->pos) api.dGeomSetPosition(g, x, y, z);
		return MAKING;
	}
	const Transform* const owner = s.owner(g);
	if (what < 3)
	{
		if (what == 0 && below(2)) return api.dBodySetPosition(body, x, y, z), PLACES;
		if (what == 0) return api.dBodySetRotation(body, R), PLACES;
		return g->pos ? api.dGeomSetPosition(g, x, y, z) : api.dGeomMoved(g), PLACES;
	}
	if (what < 5) return g->R ? api.dGeomSetRotation(g, R) : api.dGeomMoved(space), PLACES;
	if (what < 9) return g->pos && !owner ? api.dGeomSetBody(g, below(3) ? body : 0) : (void)0, PLACES;
	if (what < 13)
	{
		if (g->parent_space) return api.dSpaceRemove(g->parent_space, g), LISTS;
		return owner ? (void)0 : api.dSpaceAdd(space, g), LISTS;
	}
	if (what == 13)
	{
		// A space only goes into one before it, so that none is in itself.
		if (space->parent_space) return api.dSpaceRemove(space->parent_space, space), LISTS;
		return which2 < which ? api.dSpaceAdd(s.spaces[which2], space) : (void)0, LISTS;
	}
	if (what < 17)
	{
		if (g->type != dGeomTransformClass) return PLACES;
		Transform* const t = (Transform*)g;
		api.dGeomTransformSetCleanup(t, 0);
		const bool fits = other && other != g && other->pos && other->type != dGeomTransformClass && !other->parent_space && !other->body && !s.owner(other);
		api.dGeomTransformSetGeom(t, fits ? other : 0);
		api.dGeomTransformSetCleanup(t, below(2));
		return PLACES;
	}
	switch (what)
	{
	case 17: return api.dGeomSetCategoryBits(g, below(4) ? ~0ul : 1 + below(3)), LISTS;
	case 18: return api.dGeomSetCollideBits(g, below(4) ? ~0ul : 1 + below(3)), LISTS;
	case 19: return (void)(g->gflags = below(3) ? g->gflags | GEOM_ENABLED : g->gflags & ~GEOM_ENABLED), LISTS;
	case 20:
		if (!below(3)) s.destroy(g);
		return MAKING;
	case 21:
		if (below(4)) break;
		api.dSpaceSetCleanup(space, 0);
		below(2) ? api.dGeomDestroy(space) : api.dSpaceDestroy(space);
		space = s.make_space();
		return MAKING;
	case 22:
		if (below(2)) return api.dSpaceClean(space), BOUNDS;
		s.answers[0] = float(api.dSpaceGetNumGeoms(space));
		return QUESTIONS;
	case 23:
	case 24:
	case 25:
		return api.dGeomGetAABB(below(2) ? g : space, s.bounds), BOUNDS;
	case 26: return g->type == dGeomTransformClass ? api.dGeomTransformSetInfo(g, below(2)) : (void)0, PLACES;
	case 27:
	case 28:
		switch (g->type)
		{
		case dSphereClass: return api.dGeomSphereSetRadius(g, size), PLACES;
		case dBoxClass: return api.dGeomBoxSetLengths(g, size, size2, size3), PLACES;
		case dRayClass: return below(2) ? api.dGeomRaySetLength(g, size * 4) : api.dGeomRaySet(g, x, y, z, R[0], R[1], R[2]), PLACES;
		case then_cylinder:
		case dCylinderClassUser: return api.dGeomCylinderSetParams(g, size, size2), PLACES;
		}
		break;
	case 29: return api.find_bounds(below(2) ? g : space), BOUNDS;
	case 30:
	case 31:
	case 32: return s.ask(g), QUESTIONS;
	}
	// All other cases
	dxGeom* const a = below(3) ? g : space;
	dxGeom* const b = other && below(2) ? other : s.spaces[which2];
	const int most = below(3) ? 1 + below(12) : (below(4) ? 700 : 0) | (below(2) ? 0x30000 : 0); // the high bits are for others
	dContact* const found = middle_of_much_room();
	memset((void*)found, 0, 200 * sizeof(dContact));
	s.n = api.dCollide(a, b, most, &found[0].geom, sizeof(dContact));
	for (int i = 0; i < std::min<int>(s.n, max_seen); ++i) s.contacts[i] = found[i];
	return CONTACTS;
}

void one_run()
{
	Scene a(then_api), b(now_api);
	const int acts = 30 + below(150);
	std::vector<float> before(Scene::count), ra(Scene::count), rb(Scene::count);
	for (int i = 0; i < acts; ++i)
	{
		const u64 state = g_state;
		a.write(before.data());
		const int type = act(a); // done before it is known what it is
		a.write(ra.data());
		g_state = state;
		if (act(b) != type) abort();
		b.write(rb.data());
		const u64 found = g_differ;
		compare(type, type_name[type], before.data(), Scene::count, [&](Out r) { memcpy(r, ra.data(), Scene::count * 4); },
		        [&](Out r) { memcpy(r, rb.data(), Scene::count * 4); });
		if (g_differ != found) return;
	}
}
#include "rig_main.h"
