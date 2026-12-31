// Puts random cylinders next to random shapes, asks the C++ colliders that the engine had and the
// ones in Rust, and compares the contacts.
//
//     cylinder_rig <millions> <seed> [first]
#include "dCylinder.cpp"
#include <xmmintrin.h>

// ---- stand-ins for ODE and the engine ----------------------------------------------------
struct dxGeom
{
	int type;
	dVector3 pos;
	dMatrix3 rot;
	dReal size[4]; // for a cylinder the start of it is its dxCylinder
	dVector3 dir;
};
extern "C"
{
	int dGeomGetClass(dGeomID g) { return g->type; }
	const dReal* dGeomGetPosition(dGeomID g) { return g->pos; }
	const dReal* dGeomGetRotation(dGeomID g) { return g->rot; }
	dReal dGeomSphereGetRadius(dGeomID g) { return g->size[0]; }
	void dGeomBoxGetLengths(dGeomID g, dVector3 r) { for (int i = 0; i < 3; ++i) r[i] = g->size[i]; }
	void dGeomPlaneGetParams(dGeomID g, dVector4 r) { for (int i = 0; i < 4; ++i) r[i] = g->size[i]; }
	void dGeomRayGet(dGeomID g, dVector3 s, dVector3 d) { for (int i = 0; i < 3; ++i) s[i] = g->pos[i], d[i] = g->dir[i]; }
	dReal dGeomRayGetLength(dGeomID g) { return g->size[0]; }
	void* dGeomGetClassData(dGeomID g) { return g->size; }
	int dCreateGeomClass(const dGeomClass*) { return 90; }
	dGeomID dCreateGeom(int type) { dxGeom* g = new dxGeom(); g->type = type; return g; }
	void dSpaceAdd(dSpaceID, dGeomID) {}
	void dDebug(int, const char*, ...) { abort(); }
}

// ---- the other side ------------------------------------------------------------------------
enum { Sphere, Box, Cylinder, Plane, Ray, Bounds, Types, Room = 4 }; // as in cylinder.rs, with room for as many contacts as it needs
struct Solid
{
	const dReal *pos, *rot;
	float size[4];
	dxGeom* geom;

	Solid(int shape, dxGeom* g) : pos(g->pos), rot(shape == Ray ? g->dir : g->rot), geom(g) { memcpy(size, g->size, sizeof size); }
};
extern "C" int leaf_cylinder_collide(u32 with, const Solid& cylinder, const Solid& other, dContactGeom* contact, int skip);
extern "C" void leaf_cylinder_bounds(const Solid& cylinder, dReal* aabb);
static_assert(sizeof(dContactGeom) == 56 && sizeof(Solid) == 40, "layouts known to Rust");

// ---- random input ------------------------------------------------------------------------
static u64 g_state;
static u32 rnd()
{
	g_state += 0x9E3779B97F4A7C15ull;
	u64 z = g_state;
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return u32((z ^ (z >> 31)) >> 32);
}
static u32 below(u32 n) { return rnd() % n; }
static float unit() { return float(rnd() >> 8) / 16777216.f; }
static float span(float a) { return (unit() * 2 - 1) * a; }

enum Style
{
	SMOOTH, // ordinary numbers
	GRID, // multiples of 1/8 and turns of 90 degrees: exact ties, touching and parallel faces
	NEARLY, // the same, turned or moved by very little
	NASTY, // now and then zeros of both signs, denormals, infinities, NaN, huge and tiny numbers
	STYLES
};
static const char* style_name[] = {"smooth", "grid", "nearly", "nasty"};

static float num(Style s, float size)
{
	static const float special[] = {0.f, -0.f, 1e-40f, -1e-40f, 1e-7f, -1e-5f, 1e19f, -1e19f, FLT_MAX, INFINITY, -INFINITY, NAN};
	if (s == NASTY && !below(40)) return special[below(12)];
	float v = s == SMOOTH || (s == NASTY && below(2)) ? span(size) : floorf(span(size) * 8) / 8;
	if (s == NEARLY && !below(3)) v += span(1e-3f);
	return v;
}
static void vec(Style s, float size, dReal* v) { for (int i = 0; i < 3; ++i) v[i] = num(s, size); }

static void random_rotation(Style s, dReal* r)
{
	Fvector a, b, c;
	if (s == SMOOTH || !below(4))
	{
		do { a.set(span(1), span(1), span(1)); } while (a.magnitude() < 0.1f);
		a.normalize();
		do { b.set(span(1), span(1), span(1)); c.crossproduct(a, b); } while (c.magnitude() < 0.1f);
		c.normalize();
		b.crossproduct(c, a);
	}
	else
	{
		const int i = below(3), j = (i + 1 + below(2)) % 3;
		a.set(0, 0, 0); b.set(0, 0, 0);
		a[i] = below(2) ? 1.f : -1.f;
		b[j] = below(2) ? 1.f : -1.f;
		if (s == NEARLY)
		{
			const float by = below(2) ? 1e-3f : 0.1f;
			for (int k = 0; k < 3; ++k) a[k] += span(by), b[k] += span(by);
			a.normalize();
			c.crossproduct(a, b).normalize();
			b.crossproduct(c, a);
		}
		c.crossproduct(a, b);
	}
	for (int i = 0; i < 3; ++i) { r[i * 4] = a[i]; r[i * 4 + 1] = b[i]; r[i * 4 + 2] = c[i]; r[i * 4 + 3] = below(2) ? 0.f : span(1); }
	if (s == NASTY && !below(4)) r[below(12)] = num(s, 1);
}
static float size_of(Style s) { return s == SMOOTH ? 0.05f + unit() * (below(3) ? 0.6f : 2.f) : _abs(num(s, 1)) + (s == NASTY ? 0.f : 0.125f); }

// ---- comparing ---------------------------------------------------------------------------
enum { ROOM = 6 };
// NaN is compared as "both NaN": its sign and payload are up to the compiler, not to the code.
static bool same(const float* a, const float* b, int n)
{
	for (int i = 0; i < n; ++i)
		if (memcmp(a + i, b + i, 4) && (a[i] == a[i] || b[i] == b[i])) return false;
	return true;
}

int main(int argc, char** argv)
{
	const u64 runs = u64((argc > 1 ? atof(argv[1]) : 1) * 1e6), seed = argc > 2 ? strtoull(argv[2], 0, 10) : 1;
	const bool first = argc > 3;
	static const char* const shape_name[] = {"sphere", "box", "cylinder", "plane", "ray", "bounds"};
	dColliderFn* const cpp[] = {dCollideCylS, dCollideCylB, dCollideCylCyl, dCollideCylPlane, dCollideCylRay};
	dxGeom& cyl = *dCreateCylinder(0, 1, 1);
	dxGeom& other = *dCreateGeom(0);
	const int type[] = {dSphereClass, dBoxClass, dCylinderClassUser, dPlaneClass, dRayClass};
	u64 count[STYLES][Types] = {}, touching[STYLES][Types] = {}, several[STYLES][Types] = {}, differ = 0;
	u64 codes[2][11] = {};
	const u32 mxcsr = _mm_getcsr();

	for (u64 run = 0; run < runs; ++run)
	{
		g_state = seed * 1000003 + run * 7919;
		const Style s = Style(run % 8 < 4 ? SMOOTH : run % 8 < 6 ? NEARLY : run % 8 == 6 ? GRID : NASTY);
		// The engine's own threads flush denormals to zero, others do not.
		_mm_setcsr(run / 8 & 1 ? mxcsr | 0x8040 : mxcsr);
		// Boxes and cylinders have the most cases.
		static const int often[] = {Box, Box, Box, Box, Cylinder, Cylinder, Cylinder, Cylinder, Sphere, Plane, Ray, Bounds};
		const int shape = often[below(12)];
		vec(s, 1, cyl.pos);
		random_rotation(s, cyl.rot);
		cyl.size[0] = size_of(s);
		cyl.size[1] = size_of(s) * 2;
		const bool far = !below(3); // real levels are hundreds of metres across
		dVector3 origin = {far ? floorf(span(400)) : 0, far ? floorf(span(20)) : 0, far ? floorf(span(400)) : 0};
		for (int i = 0; i < 3; ++i) cyl.pos[i] += origin[i];

		dReal aabb[2][6];
		if (shape == Bounds)
		{
			dCylinderAABB(&cyl, aabb[0]);
			leaf_cylinder_bounds(Solid(Cylinder, &cyl), aabb[1]);
			count[s][shape]++;
			if (!same(aabb[0], aabb[1], 6))
			{
				if (differ++ < 5) printf("  DIFFERS: %s, %s, run %llu\n", shape_name[shape], style_name[s], (unsigned long long)run);
				if (first) return 1;
			}
			continue;
		}
		other.type = type[shape];
		vec(s, 1, other.pos);
		for (int i = 0; i < 3; ++i) other.pos[i] += origin[i];
		random_rotation(s, other.rot);
		for (float& v : other.size) v = size_of(s);
		if (shape == Plane)
		{
			for (int i = 0; i < 3; ++i) other.size[i] = other.rot[i * 4 + 1];
			other.size[3] = dDOT(other.size, cyl.pos) + num(s, 1);
		}
		if (shape == Ray)
		{
			other.size[0] *= 2;
			for (int i = 0; i < 3; ++i) other.dir[i] = other.rot[i * 4];
			if (below(2)) for (int i = 0; i < 3; ++i) other.dir[i] = cyl.rot[i * 4 + below(3)];
		}

		dContact contacts[2][ROOM];
		memset(contacts, 0x3c, sizeof(contacts));
		const int n = cpp[shape](&cyl, &other, ROOM, &contacts[0][0].geom, sizeof(dContact));
		const int m = leaf_cylinder_collide(shape, Solid(Cylinder, &cyl), Solid(shape, &other), &contacts[1][0].geom, sizeof(dContact));
		count[s][shape]++;
		touching[s][shape] += n > 0;
		several[s][shape] += n > 1;
		if (shape == Box || shape == Cylinder)
		{
			dVector3 normal; dReal depth; int code; dContact extra[ROOM];
			const int k = shape == Box ? dCylBox(cyl.pos, cyl.rot, cyl.size[0], cyl.size[1], other.pos, other.rot, other.size, normal, &depth, &code, ROOM, &extra[0].geom, sizeof(dContact))
				: dCylCyl(cyl.pos, cyl.rot, cyl.size[0], cyl.size[1], other.pos, other.rot, other.size[0], other.size[1], normal, &depth, &code, ROOM, &extra[0].geom, sizeof(dContact));
			if (k) codes[shape == Cylinder][code]++;
		}
		const char* what = n != m ? "number of contacts" : nullptr;
		for (int i = 0; i < n && !what; ++i)
		{
			const dContactGeom &a = contacts[0][i].geom, &b = contacts[1][i].geom;
			if (!same(a.pos, b.pos, 3)) what = "position";
			else if (!same(a.normal, b.normal, 3)) what = "normal";
			else if (!same(&a.depth, &b.depth, 1)) what = "depth";
			else if (a.g1 != b.g1 || a.g2 != b.g2) what = "shapes of the contact";
		}
		// Nothing but contacts may be written, and none after the fourth
		for (int i = 0; i < ROOM && !what; ++i)
			if (memcmp(&contacts[0][i].surface, &contacts[1][i].surface, sizeof(dSurfaceParameters)) || (i >= Room && memcmp(&contacts[0][i], &contacts[1][i], sizeof(dContact))))
				what = "something next to the contacts";
		if (what)
		{
			if (differ++ < 5) printf("  DIFFERS: %s, %s, %s, run %llu\n", what, shape_name[shape], style_name[s], (unsigned long long)run);
			if (first) return 1;
		}
	}
	_mm_setcsr(mxcsr);

	for (int s = 0; s < STYLES; ++s)
		for (int k = 0; k < Types; ++k)
			printf("%-8s%-10s%12llu%12llu%12llu\n", style_name[s], shape_name[k], (unsigned long long)count[s][k], (unsigned long long)touching[s][k], (unsigned long long)several[s][k]);
	for (int k = 0; k < 2; ++k)
	{
		printf("directions %-8s", k ? "cylinder" : "box");
		for (u64 c : codes[k]) printf(" %llu", (unsigned long long)c);
		puts("");
	}
	puts(differ ? "DIFFERENT" : "identical");
	return differ != 0;
}
