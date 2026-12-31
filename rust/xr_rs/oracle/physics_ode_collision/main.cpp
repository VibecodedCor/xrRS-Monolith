// Gives random shapes to ODE's own C++ and to what the game has now, and compares: ../physics_ode/rig.h
#include "rig.h"
#include "../../../physics_ode/stub/ode.h"
#include "../3rd party/ode/ode/src/collision_kernel.h"

// The game has one function for all pairs, and so the old ones are asked through it too.
#define BOTH_SIDES(DO) \
	DO(int, dCollide, (dxGeom*, dxGeom*, int, dContactGeom*, int)) \
	DO(dxGeom*, dCreateSphere, (dxSpace*, float)) \
	DO(dxGeom*, dCreateBox, (dxSpace*, float, float, float)) \
	DO(dxGeom*, dCreateCCylinder, (dxSpace*, float, float)) \
	DO(dxGeom*, dCreatePlane, (dxSpace*, float, float, float, float)) \
	DO(dxGeom*, dCreateRay, (dxSpace*, float)) \
	DO(void, dGeomSetPosition, (dxGeom*, float, float, float)) \
	DO(void, dGeomSetRotation, (dxGeom*, const float*)) \
	DO(void, dGeomGetAABB, (dxGeom*, float*)) \
	DO(void, dGeomDestroy, (dxGeom*))
#define DECLARE(result, name, args) result name args; result then_##name args;
extern "C" { BOTH_SIDES(DECLARE) }
extern "C" void dDebug(int, const char*, ...) { abort(); }
extern "C" void dMessage(int, const char*, ...) {}

enum { SPHERE_ROUND, SPHERE_BOX, ROUND_PLANE, BOXES, BOX_PLANE, CAPSULE_BOX, CAPSULES, RAY_ROUND, RAY_FLAT, BOUNDS, TYPES };
const char* const type_name[TYPES] = {
	"round and sphere", "sphere and box", "round and plane", "boxes", "box and plane", "capsule and box", "capsules", "ray and round", "ray and flat", "bounds"
};

// ---- shapes ------------------------------------------------------------------------------
enum Shape { SPHERE, BOX, CAPSULE, PLANE, RAY };
struct Solid
{
	Shape shape;
	dVector3 pos;
	dMatrix3 rot;
	float size[4];
	dxGeom *then, *now;

	void create()
	{
		const float* s = size;
		switch (shape)
		{
		case SPHERE: then = then_dCreateSphere(0, s[0]), now = dCreateSphere(0, s[0]); break;
		case BOX: then = then_dCreateBox(0, s[0], s[1], s[2]), now = dCreateBox(0, s[0], s[1], s[2]); break;
		case CAPSULE: then = then_dCreateCCylinder(0, s[0], s[1]), now = dCreateCCylinder(0, s[0], s[1]); break;
		case PLANE: then = then_dCreatePlane(0, s[0], s[1], s[2], s[3]), now = dCreatePlane(0, s[0], s[1], s[2], s[3]); break;
		default: then = then_dCreateRay(0, s[0]), now = dCreateRay(0, s[0]);
		}
		if (shape == PLANE) return;
		then_dGeomSetPosition(then, pos[0], pos[1], pos[2]), dGeomSetPosition(now, pos[0], pos[1], pos[2]);
		then_dGeomSetRotation(then, rot), dGeomSetRotation(now, rot);
	}
	~Solid() { then_dGeomDestroy(then); dGeomDestroy(now); }
};

static void turn(dMatrix3 r)
{
	for (int i = 0; i < 12; ++i) r[i] = i % 5 ? 0.f : 1.f;
	if (g_style == NASTY && !below(4))
	{
		for (int i = 0; i < 12; ++i) r[i] = num(1);
		return;
	}
	const int kind = g_style == GRID ? below(3) : 2 + below(8);
	if (kind <= 1) // axes swapped and mirrored
	{
		const int first = below(3), step = 1 + below(2);
		for (int i = 0; i < 12; ++i) r[i] = 0.f;
		for (int i = 0; i < 3; ++i) r[i * 4 + (first + i * step) % 3] = below(2) ? 1.f : -1.f;
	}
	else if (kind == 2 || kind == 3) // about one axis, often by 45 degrees
	{
		const float angle = below(2) ? 0.78539816f : span(3.2f), c = cosf(angle), s = sinf(angle);
		const int i = below(3), j = (i + 1) % 3, k = (i + 2) % 3;
		r[j * 5] = c, r[k * 5] = c, r[j * 4 + k] = -s, r[k * 4 + j] = s;
	}
	else
	{
		float q[4], l = 0;
		for (float& a : q) a = span(1), l += a * a;
		l = 1 / sqrtf(l);
		const float w = q[0] * l, x = q[1] * l, y = q[2] * l, z = q[3] * l;
		const float m[12] = {1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y), 0, 2 * (x * y + w * z), 1 - 2 * (x * x + z * z),
			2 * (y * z - w * x), 0, 2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y), 0};
		memcpy(r, m, sizeof m);
	}
}

static void some(Solid& s, Shape shape)
{
	s.shape = shape;
	for (float& a : s.pos) a = num(4);
	if (!below(4)) for (float& a : s.pos) a *= 64; // as far from the middle of the level as in the game
	turn(s.rot);
	for (float& a : s.size) a = above_zero(shape == RAY ? 8 : 2);
	if (shape == PLANE)
	{
		for (int i = 0; i < 3; ++i) s.size[i] = g_style == GRID && below(2) ? 0.f : num(1);
		s.size[3] = 0;
	}
}

// How far a shape goes from its middle, roughly
static float reach(const Solid& s)
{
	if (s.shape == BOX) return 0.5f * (s.size[0] + s.size[1] + s.size[2]) * 0.7f;
	if (s.shape == CAPSULE) return s.size[0] + 0.5f * s.size[1];
	return s.shape == SPHERE ? s.size[0] : 0.f;
}

// Moves b to where the two may touch.
static void meet(Solid& a, Solid& b)
{
	const float far = reach(a) + reach(b);
	if (below(3) == 0) // turned the same way, exactly or almost
	{
		static const float offs[] = {0.f, 0.f, 0.f, 1e-5f, 1e-3f, 1e-2f};
		const float off = offs[below(6)];
		for (int i = 0; i < 12; ++i) b.rot[i] = a.rot[i] + (off ? span(off) : 0.f);
		if (!below(4)) for (int i = 0; i < 12; ++i) if (i % 4) b.rot[i] = -b.rot[i];
	}
	if (b.shape == PLANE)
	{
		float l = 0, d = 0;
		if (!below(3)) for (int i = 0, k = below(3); i < 3; ++i) b.size[i] = a.rot[i * 4 + k]; // along an axis
		for (int i = 0; i < 3; ++i) l += b.size[i] * b.size[i];
		l = sqrtf(l);
		const float shift = a.shape == RAY ? span(a.size[0]) : span(far);
		for (int i = 0; i < 3; ++i) d += b.size[i] * (a.pos[i] + (a.shape == RAY ? a.rot[i * 4 + 2] * shift : 0));
		b.size[3] = d + (a.shape == RAY ? 0 : l * shift);
		return;
	}
	if (a.shape == RAY)
	{
		// It starts inside or some way off, and goes for a point near b's middle.
		float at[3];
		const float near_by = reach(b) * (below(2) ? 0.5f : 1.1f);
		for (float& x : at) x = span(near_by);
		if (below(4))
		{
			const float back = below(4) ? unit() * 6 : 0;
			for (int i = 0; i < 3; ++i) a.pos[i] = b.pos[i] + at[i] - a.rot[i * 4 + 2] * back;
		}
		else if (below(2))
		{
			// Along the axis of a capsule, or almost
			for (int i = 0; i < 3; ++i) a.rot[i * 4 + 2] = b.rot[i * 4 + 2], a.pos[i] = b.pos[i] + at[i] * (below(2) ? 1 : 0) - b.rot[i * 4 + 2] * span(4);
		}
		return;
	}
	if (below(2)) // side by side along an axis of a
	{
		const int k = below(3);
		const float half_a = a.shape == BOX ? a.size[k] / 2 : reach(a), half_b = b.shape == BOX ? b.size[k] / 2 : reach(b);
		const float along = (half_a + half_b) * (g_style == GRID && below(2) ? 1.f : 0.7f + 0.31f * unit()) * (below(2) ? 1.f : -1.f);
		const float s1 = span(0.6f * far), s2 = span(0.6f * far);
		for (int i = 0; i < 3; ++i)
			b.pos[i] = a.pos[i] + a.rot[i * 4 + k] * along + a.rot[i * 4 + (k + 1) % 3] * s1 + a.rot[i * 4 + (k + 2) % 3] * s2;
	}
	else
		for (int i = 0; i < 3; ++i) b.pos[i] = a.pos[i] + num(far * 0.75f);
	if (!below(40)) for (int i = 0; i < 3; ++i) b.pos[i] = a.pos[i];

	if (g_style != GRID || below(3)) return;
	if (a.shape == CAPSULE)
	{
		// Slanted, with ends whose coordinates are still exact: some are level with a side of the box.
		for (int i = 0; i < 3; ++i) a.rot[i * 4 + 2] = span(1.5f) > 0 ? 0.5f : -1.f, a.pos[i] = floorf(a.pos[i]), b.pos[i] = a.pos[i] + num(1);
		a.size[1] = float(1 + below(3));
		if (below(2)) for (int i = 0; i < 12; ++i) b.rot[i] = i % 5 ? 0.f : 1.f;
	}
	else if (a.shape == BOX)
	{
		// One lies on the other, turned by 45 degrees and with a corner over the middle of an edge: points
		// that are equally good choices
		const int up = below(3), j = (up + 1) % 3, k = (up + 2) % 3;
		for (int i = 0; i < 12; ++i) a.rot[i] = b.rot[i] = i % 5 ? 0.f : 1.f;
		b.rot[j * 5] = b.rot[k * 5] = b.rot[k * 4 + j] = 0.70710677f, b.rot[j * 4 + k] = -0.70710677f;
		b.size[j] = b.size[k];
		for (int i = 0; i < 3; ++i) a.pos[i] = b.pos[i] = 0.f;
		b.pos[up] = (a.size[up] + b.size[up]) * (below(2) ? 0.4375f : -0.4375f);
		b.pos[below(2) ? j : k] = num(a.size[j] + b.size[j]);
	}
}

// ---- comparing ---------------------------------------------------------------------------
enum { ROOM = 8, MOST_SKIP = 128 };
template <typename F>
static void contacts(Out out, F collider, dxGeom* a, dxGeom* b, int flags, int skip)
{
	alignas(8) char list[(ROOM + 1) * MOST_SKIP];
	memset(list, 0x55, sizeof list);
	const int count = collider(a, b, flags, (dContactGeom*)list, skip);
	*out++ = float(count);
	for (int i = 0; i < count; ++i)
	{
		const dContactGeom& c = *(dContactGeom*)(list + i * skip);
		for (int k = 0; k < 3; ++k) *out++ = c.pos[k];
		for (int k = 0; k < 3; ++k) *out++ = c.normal[k];
		*out++ = c.depth;
		*out++ = c.g1 == a && c.g2 == b ? 1.f : 0.f;
	}
	// Nothing between the contacts or behind the last one may change.
	for (int i = 0; i <= ROOM; ++i)
		for (int k = i < ROOM ? sizeof(dContactGeom) : 0; k < skip; ++k)
			if (list[i * skip + k] != 0x55) *out = 9.f;
}

#define PAIR(type, first, second, name) \
	{ \
		Solid a, b; \
		some(a, first), some(b, second); \
		meet(a, b); \
		a.create(), b.create(); \
		const int flags = (below(6) ? below(9) : below(2) ? 0xffff : below(40)) | (below(4) ? 0 : below(8) << 16); \
		const int skip = sizeof(dContactGeom) + 8 * below(10); \
		static const float start[1 + ROOM * 8 + 1] = {}; \
		compare(type, #name, start, 1 + ROOM * 8 + 1, [&](Out r) { contacts(r, then_dCollide, a.then, b.then, flags, skip); }, \
		        [&](Out r) { contacts(r, dCollide, a.now, b.now, flags, skip); }); \
	}

static void bounds(Shape shape)
{
	Solid s;
	some(s, shape);
	s.create();
	const float start[6] = {};
	compare(BOUNDS, "computeAABB", start, 6, [&](Out r) { then_dGeomGetAABB(s.then, r); }, [&](Out r) { dGeomGetAABB(s.now, r); });
}

void one_run()
{
	PAIR(SPHERE_ROUND, SPHERE, SPHERE, dCollideSphereSphere)
	PAIR(SPHERE_BOX, SPHERE, BOX, dCollideSphereBox)
	PAIR(ROUND_PLANE, SPHERE, PLANE, dCollideSpherePlane)
	for (int i = 0; i < 4; ++i) PAIR(BOXES, BOX, BOX, dCollideBoxBox)
	PAIR(BOX_PLANE, BOX, PLANE, dCollideBoxPlane)
	PAIR(SPHERE_ROUND, CAPSULE, SPHERE, dCollideCCylinderSphere)
	for (int i = 0; i < 2; ++i) PAIR(CAPSULE_BOX, CAPSULE, BOX, dCollideCCylinderBox)
	for (int i = 0; i < 2; ++i) PAIR(CAPSULES, CAPSULE, CAPSULE, dCollideCCylinderCCylinder)
	PAIR(ROUND_PLANE, CAPSULE, PLANE, dCollideCCylinderPlane)
	PAIR(RAY_ROUND, RAY, SPHERE, dCollideRaySphere)
	PAIR(RAY_FLAT, RAY, BOX, dCollideRayBox)
	for (int i = 0; i < 2; ++i) PAIR(RAY_ROUND, RAY, CAPSULE, dCollideRayCCylinder)
	PAIR(RAY_FLAT, RAY, PLANE, dCollideRayPlane)
	bounds(Shape(below(5)));
}
#include "rig_main.h"
