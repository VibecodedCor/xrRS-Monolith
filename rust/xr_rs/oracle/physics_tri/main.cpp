// Moves random shapes over random levels, once with the C++ collider that the engine had and once
// with the one in Rust, and compares everything they leave behind after every step.
//
//     tri_rig <scenes> <seed> [first]
#include "stdafx.h"
#include "../dcylinder/dCylinder.h"
#include "../ExtendedGeom.h"
#include "../console_vars.h"
#include "../../3rd party/ode/include/ode/objects.h"
#include "../../3rd party/ode/include/ode/rotation.h"
#include "dxTriList.h"
#include "rig.h"
#include <xmmintrin.h>

// ---- stand-ins for ODE and the engine ----------------------------------------------------
struct dxBody { dVector3 vel; };
struct dxGeom
{
	int type;
	dVector3 pos;
	dMatrix3 rot;
	dVector3 size;
	void* data;
	dxBody* body;
	dxTriList list;
};
int dCylinderClassUser = 90;
static int g_classes = 100;
extern "C"
{
	int dGeomGetClass(dGeomID g) { return g->type; }
	const dReal* dGeomGetPosition(dGeomID g) { return g->pos; }
	const dReal* dGeomGetRotation(dGeomID g) { return g->rot; }
	void* dGeomGetData(dGeomID g) { return g->data; }
	void dGeomSetData(dGeomID g, void* d) { g->data = d; }
	dBodyID dGeomGetBody(dGeomID g) { return g->body; }
	const dReal* dBodyGetLinearVel(dBodyID b) { return b->vel; }
	dReal dGeomSphereGetRadius(dGeomID g) { return g->size[0]; }
	void dGeomBoxGetLengths(dGeomID g, dVector3 r) { r[0] = g->size[0]; r[1] = g->size[1]; r[2] = g->size[2]; }
	void* dGeomGetClassData(dGeomID g) { return &g->list; }
	int dCreateGeomClass(const dGeomClass*) { return g_classes++; }
	dGeomID dCreateGeom(int type) { dxGeom* g = new dxGeom(); g->type = type; return g; }
	void dInfiniteAABB(dGeomID, dReal[6]) {}
	void dSpaceAdd(dSpaceID, dGeomID) {}
}
void dGeomCylinderGetParams(dGeomID g, dReal* radius, dReal* length) { *radius = g->size[0]; *length = g->size[1]; }

CPHWorld* ph_world = new CPHWorld;
xrXRC XRC;
Materials g_materials;
float ph_console::ph_tri_query_ex_aabb_rate = 1.3f;
DeviceStub Device;

void xrXRC::box_query(const CDB::MODEL*, const Fvector& c, const Fvector& half)
{
	results.clear();
	queries++;
	const CObjectSpace& s = ph_world->space;
	for (size_t i = 0; i < s.tris.size(); ++i)
	{
		Fbox b;
		b.invalidate();
		for (u32 v : s.tris[i].verts) b.modify(s.verts[v]);
		bool apart = false;
		for (int a = 0; a < 3; ++a) apart |= b.min[a] > c[a] + half[a] || b.max[a] < c[a] - half[a];
		if (!apart) results.push_back({int(i)});
	}
}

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
	NASTY, // now and then zeros of both signs, denormals, infinities, NaN, huge and tiny numbers
	STYLES
};
static const char* style_name[] = {"smooth", "grid", "nasty"};

static float num(Style s, float size)
{
	static const float special[] = {0.f, -0.f, 1e-40f, -1e-40f, 1e-7f, -1e-5f, 1e19f, -1e19f, FLT_MAX, INFINITY, -INFINITY, NAN};
	if (s == NASTY && !below(60)) return special[below(12)];
	if (s == GRID || (s == NASTY && below(2))) return floorf(span(size) * 8) / 8;
	return span(size);
}
static Fvector vec(Style s, float size) { Fvector v; v.x = num(s, size); v.y = num(s, size); v.z = num(s, size); return v; }

static void random_rotation(Style s, dReal* r)
{
	Fvector a, b, c;
	if (s == SMOOTH || !below(3))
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
		c.crossproduct(a, b);
	}
	if (s == GRID && !below(3)) a[below(3)] += span(6e-4f); // almost parallel
	for (int i = 0; i < 3; ++i) { r[i * 4] = a[i]; r[i * 4 + 1] = b[i]; r[i * 4 + 2] = c[i]; r[i * 4 + 3] = below(2) ? 0.f : span(1); }
	if (s == NASTY && !below(4)) r[below(12)] = num(s, 1);
}

static Fvector g_origin; // of the scene. Real levels are hundreds of metres across.
static Fvector place(Style s) { Fvector v = vec(s, 1.5f); v.add(g_origin); return v; }

static void random_level(Style s)
{
	g_origin.set(0, 0, 0);
	if (!below(3)) g_origin.set(span(400), span(20), span(400));
	CObjectSpace& level = ph_world->space;
	level.tris.clear();
	level.verts.clear();
	auto tri = [&](u32 a, u32 b, u32 c)
	{
		CDB::TRI t;
		t.verts[0] = a; t.verts[1] = b; t.verts[2] = c;
		t.dummy = rnd();
		t.material = below(4) ? below(6) : 6 + below(2); // 6 and 7 let things through
		level.tris.push_back(t);
	};
	if (below(3)) // hills, with shared corners and edges
	{
		const int n = 5;
		const float bump = below(3) ? 0.3f : 0.f;
		for (int z = 0; z <= n; ++z)
			for (int x = 0; x <= n; ++x)
			{
				Fvector v;
				v.set((x - n / 2.f) * 0.5f, num(s, bump), (z - n / 2.f) * 0.5f);
				if (s == SMOOTH) { v.x += span(0.1f); v.z += span(0.1f); }
				v.add(g_origin);
				level.verts.push_back(v);
			}
		for (u32 z = 0; z < u32(n); ++z)
			for (u32 x = 0; x < u32(n); ++x)
			{
				const u32 a = z * (n + 1) + x, b = a + 1, c = a + n + 1, d = c + 1;
				if (below(20)) tri(a, c, b);
				if (below(20)) tri(b, c, d);
			}
	}
	const u32 first = u32(level.verts.size()), corners = 4 + below(12);
	if (!first || below(2)) // walls and splinters
	{
		for (u32 i = 0; i < corners; ++i) level.verts.push_back(place(s));
		for (u32 i = 0, n = 2 + below(20); i < n; ++i) tri(first + below(corners), first + below(corners), first + below(corners));
	}
}

// ---- the two sides -----------------------------------------------------------------------
enum { ROOM = 100 };
struct Seen { CDB::TRI* tri; dContactGeom c; int mode; };
struct World
{
	const Side& side;
	dxGeom* level;
	dxGeom geom[4];
	dxBody body[4];
	std::vector<Seen> seen; // by the contact callback
	dContact contacts[ROOM];
	int count;
	u64 queries;
};
static World* g_now;

static void on_contact(CDB::TRI* tri, dContactGeom* c)
{
	int& mode = ((dContact*)((char*)c - offsetof(dContact, geom)))->surface.mode;
	const u32 n = u32(g_now->seen.size());
	g_now->seen.push_back({tri, *c, mode});
	// Not something the game's callbacks do, but it shows whether they are called at the right moment.
	if (n % 3 == 1) { c->depth *= 0.75f; c->pos[1] += 0.25f; mode = 1000; }
}
static void on_contact_once(CDB::TRI* tri, dContactGeom* c)
{
	on_contact(tri, c);
	dGeomGetUserData(c->g2)->callback = nullptr;
}

// NaN is compared as "both NaN": its sign and payload are up to the compiler, not to the code.
static bool same(float a, float b) { return memcmp(&a, &b, 4) == 0 || (a != a && b != b); }
static bool same(const float* a, const float* b, int n) { for (int i = 0; i < n; ++i) if (!same(a[i], b[i])) return false; return true; }
static int number_of(const World& w, const dxGeom* g)
{
	if (g == w.level) return -1;
	return g >= w.geom && g < w.geom + 4 ? int(g - w.geom) : -2;
}
static bool same(const World& a, const dContactGeom& ca, const World& b, const dContactGeom& cb)
{
	return same(ca.pos, cb.pos, 3) && same(ca.normal, cb.normal, 3) && same(ca.depth, cb.depth) &&
		number_of(a, ca.g1) == number_of(b, cb.g1) && number_of(a, ca.g2) == number_of(b, cb.g2);
}

static const char* difference(World& a, World& b, int shape)
{
	if (a.count != b.count) return "number of contacts";
	for (int i = 0; i < a.count; ++i)
		if (!same(a, a.contacts[i].geom, b, b.contacts[i].geom) || a.contacts[i].surface.mode != b.contacts[i].surface.mode) return "contact";
	for (int i = a.count; i < ROOM; ++i) // written, but not counted
		if (!same(a, a.contacts[i].geom, b, b.contacts[i].geom) || a.contacts[i].surface.mode != b.contacts[i].surface.mode) return "rest of the contacts";
	const dxGeomUserData &d = *dGeomGetUserData(&a.geom[shape]), &e = *dGeomGetUserData(&b.geom[shape]);
	if (!same(d.last_pos, e.last_pos, 3)) return "last position";
	if (d.pushing_neg != e.pushing_neg || d.pushing_b_neg != e.pushing_b_neg) return "pushing";
	if (d.neg_tri != e.neg_tri || d.b_neg_tri != e.b_neg_tri) return "triangle to push out of";
	if (d.tri_material != e.tri_material) return "material";
	if (d.callback != e.callback) return "callback";
	if (!same(&d.last_aabb_pos.x, &e.last_aabb_pos.x, 3) || !same(&d.last_aabb_size.x, &e.last_aabb_size.x, 3) || d.cashed_tries != e.cashed_tries) return "look-up";
	const auto &m = a.side.marks(a.level), &n = b.side.marks(b.level);
	if (m.size() != n.size() || (m.size() && memcmp(m.data(), n.data(), m.size()))) return "marks";
	if (a.seen.size() != b.seen.size()) return "number of callbacks";
	for (size_t i = 0; i < a.seen.size(); ++i)
		if (a.seen[i].tri != b.seen[i].tri || !same(a, a.seen[i].c, b, b.seen[i].c) || a.seen[i].mode != b.seen[i].mode) return "callback's contact";
	return nullptr;
}

// The two box tests by themselves: the last digit of an edge decides too rarely in a whole step.
static u64 boxes(u64 count, u64 seed)
{
	u64 touching = 0, differ = 0;
	g_state = seed * 77777;
	for (u64 i = 0; i < count; ++i)
	{
		const Style s = Style(below(STYLES));
		if (i % 64 == 0) g_origin.set(span(400), span(20), span(400));
		const Fvector v[3] = {place(s), place(s), place(s)}, c = place(s);
		Fvector h;
		for (int k = 0; k < 3; ++k) h[k] = _abs(num(s, 1.5f));
		const bool may = side_cpp.box_may_touch(c, h, v), does = side_cpp.box_touches(c, h, v);
		touching += does;
		differ += may != side_rust.box_may_touch(c, h, v) || does != side_rust.box_touches(c, h, v);
		if (!does || s == NASTY || i % 8) continue;
		// The size at which the box just touches, and those next to it: there every digit counts.
		float apart = 0, touch = 1;
		for (int k = 0; k < 26; ++k)
		{
			const float middle = (apart + touch) / 2;
			(side_cpp.box_touches(c, Fvector().mul(h, middle), v) ? touch : apart) = middle;
		}
		for (int k = -4; k < 4; ++k)
		{
			const Fvector near_h = Fvector().mul(h, touch + k * 3e-8f);
			differ += side_cpp.box_touches(c, near_h, v) != side_rust.box_touches(c, near_h, v);
		}
	}
	printf("box tests: %llu, touching %llu, different %llu\n", (unsigned long long)count, (unsigned long long)touching, (unsigned long long)differ);
	return differ;
}

int main(int argc, char** argv)
{
	const u64 scenes = argc > 1 ? strtoull(argv[1], 0, 10) : 1000, seed = argc > 2 ? strtoull(argv[2], 0, 10) : 1;
	const bool first = argc > 3;
	if (boxes(scenes * 20, seed))
	{
		puts("  DIFFERS: box tests\nDIFFERENT");
		return 1;
	}
	for (int i = 6; i < 8; ++i) g_materials.list[i].Flags.set(SGameMtl::flPassable, TRUE);

	static World a = {side_cpp, side_cpp.create()}, b = {side_rust, side_rust.create()};
	World* const worlds[] = {&a, &b};
	const char* shape_name[] = {"sphere", "box", "cylinder"};
	u64 runs[STYLES][3] = {}, hits[STYLES][3] = {}, contacts[STYLES][3] = {}, pushed[STYLES][3] = {}, differ = 0;
	const u32 mxcsr = _mm_getcsr();

	for (u64 scene = 0; scene < scenes; ++scene)
	{
		g_state = seed * 1000003 + scene * 7919;
		const Style style = Style(scene % 5 < 3 ? SMOOTH : scene % 5 == 3 ? GRID : NASTY);
		// The engine's own threads flush denormals to zero, others do not.
		_mm_setcsr(scene & 1 ? mxcsr | 0x8040 : mxcsr);
		random_level(style);
		int shapes[4];
		for (int i = 0; i < 4; ++i)
		{
			dxGeom g = {};
			shapes[i] = below(3);
			g.type = shapes[i] == 0 ? int(dSphereClass) : shapes[i] == 1 ? int(dBoxClass) : dCylinderClassUser;
			for (int k = 0; k < 3; ++k) g.size[k] = style == GRID ? 0.25f * (1 + below(4)) : 0.05f + unit() * (below(3) ? 0.5f : 1.5f);
			random_rotation(style, g.rot);
			const Fvector p = place(style);
			dVectorSet(g.pos, &p.x);
			dReal vel[3];
			for (float& v : vel) v = num(style, 4);
			const int callback = below(6);
			const bool still = shapes[i] == 1 && !below(5);
			for (World* w : worlds)
			{
				if (w->geom[i].data) dGeomDestroyUserData(&w->geom[i]);
				w->geom[i] = g;
				dVectorSet(w->body[i].vel, vel);
				w->geom[i].body = still ? nullptr : &w->body[i];
				dGeomSetData(&w->geom[i], nullptr);
				dGeomCreateUserData(&w->geom[i]);
				dxGeomUserData* d = dGeomGetUserData(&w->geom[i]);
				d->last_aabb_pos.set(0, 0, 0);
				d->neg_tri = d->b_neg_tri = nullptr;
				d->callback = callback == 0 ? nullptr : callback == 1 ? on_contact_once : on_contact;
			}
		}
		const int steps = 12;
		for (int step = 0; step < steps; ++step)
			for (int i = 0; i < 4; ++i)
			{
				// Moves on, sometimes jumps, sometimes forgets where it was
				Fvector p = cast_fv(a.geom[i].pos);
				const int move = below(12);
				if (move == 0) p = place(style);
				else if (move < 9) p.mad(cast_fv(a.body[i].vel), 0.02f * below(5));
				else if (move == 9) p.y = g_origin.y + num(style, 0.4f);
				const bool forget = !below(15), turn = !below(4), other_way = !below(4);
				dMatrix3 rot;
				if (turn) random_rotation(style, rot);
				dReal vel[3];
				for (float& v : vel) v = num(style, 4);
				static const int flag_choice[] = {60, 60, 60, 60, 14, 11, 10, 2};
				const int flags = flag_choice[below(8)];
				for (World* w : worlds)
				{
					dVectorSet(w->geom[i].pos, &p.x);
					if (turn) memcpy(w->geom[i].rot, rot, sizeof(rot));
					if (other_way) dVectorSet(w->body[i].vel, vel);
					if (forget) dGeomUserDataResetLastPos(&w->geom[i]);
					memset(w->contacts, 0x3c, sizeof(w->contacts));
					w->seen.clear();
					g_now = w;
					XRC.queries = 0;
					w->count = w->side.collide(w->level, &w->geom[i], flags, &w->contacts[0].geom, sizeof(dContact));
					w->queries = XRC.queries;
				}
				const int s = shapes[i];
				runs[style][s]++;
				hits[style][s] += a.count != 0;
				contacts[style][s] += a.count;
				pushed[style][s] += dGeomGetUserData(&a.geom[i])->pushing_neg;
				const char* what = difference(a, b, i);
				if (!what && a.queries != b.queries) what = "number of look-ups";
				if (what)
				{
					if (differ++ < 5)
						printf("  DIFFERS: %s, %s, %s, scene %llu step %d\n", what, shape_name[s], style_name[style], (unsigned long long)scene, step);
					if (first) return 1;
					goto next_scene; // the two go different ways from here
				}
			}
	next_scene:;
	}
	_mm_setcsr(mxcsr);

	printf("%-8s%-10s%12s%12s%12s%14s\n", "input", "shape", "runs", "touching", "contacts", "pushed out");
	for (int s = 0; s < STYLES; ++s)
		for (int k = 0; k < 3; ++k)
			printf("%-8s%-10s%12llu%12llu%12llu%14llu\n", style_name[s], shape_name[k], (unsigned long long)runs[s][k], (unsigned long long)hits[s][k],
			       (unsigned long long)contacts[s][k], (unsigned long long)pushed[s][k]);
	puts(differ ? "DIFFERENT" : "identical");
	return differ != 0;
}
