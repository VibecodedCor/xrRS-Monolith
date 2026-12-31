// boxes.rs, plane.rs, sphere.rs, obb.rs, cylinder.rs, rect.rs
#include "rig.h"

#define MADE(T, call) ([&] { T r = a; r.call; return r; }())
#define NEW(T, call) ([&] { T r; memset((void*)&r, 0xCD, sizeof r); r.call; return r; }())
typedef Fbox B;
typedef Fbox2 B2;

OP("box3 make", "vv", V a = in, b = in; out(NEW(B, setb(a, b)), NEW(B, null()), NEW(B, identity()), NEW(B, invalidate())); out.all(NEW(B, set(a, b)), NEW(B, set(a.x, a.y, a.z, b.x, b.y, b.z))))
OP("box3 grow", "bvf", B a = in; V v = in; float s = in; out(MADE(B, shrink(s)), MADE(B, shrink(v)), MADE(B, grow(s)), MADE(B, grow(v)), a.is_valid()))
OP("box3 shift", "bv", B a = in; V v = in; out.all(MADE(B, add(v)), MADE(B, offset(v)), NEW(B, add(a, v))); out(MADE(B, sub(v))))
OP("box3 contains", "bvb", B a = in; V v = in; B b = in; out.all(a.contains(v), a.contains(v.x, v.y, v.z)); out(a.contains(b), a.contains(a)))
OP("box3 similar", "bn", B a = in, b = in; out(a.similar(b)))
OP("box3 merge", "bbv", B a = in, b = in; V v = in; out.all(MADE(B, modify(v)), MADE(B, modify(v.x, v.y, v.z))); out(MADE(B, merge(b)), NEW(B, merge(a, b))))
OP("box3 xform", "bmb", B a = in; M m = in; B b = in; out.all(MADE(B, xform(m)), NEW(B, xform(a, m))); out(MADE(B, modify(b, m))))
OP("box3 measure", "bf", B a = in; float s = in; V v, w; float r; a.getsize(v); out(v); a.getradius(v); out(v, a.getradius(), a.getvolume()); a.getcenter(v); out(v); a.get_CD(v, w); out(v, w); a.getsphere(v, r); out(v, r, MADE(B, scale(s))))
OP("box3 intersect", "bb", B a = in, b = in; out(a.intersect(b)))
// Pick2 asks for the sign of a number that is NaN if the direction has NaN in it, and the sign of NaN
// is up to the compiler.
static bool clean(V d) { return !(d.x != d.x || d.y != d.y || d.z != d.z); }
static void pick(B a, V s, V d, Out& out) { out(a.Pick(s, d)); if (clean(d)) { V p = s; int r = a.Pick2(s, d, p); out(r); if (r) out(p); } }
OP("box3 pick", "bvd", B a = in; V s = in, d = in; pick(a, s, d, out))
OP("box3 pick at it", "bvv", B a = in; V s = in, d = in; V c; a.getcenter(c); d.mul(0.25f); c.add(d); d.sub(c, s); pick(a, s, d, out))
OP("box3 corners", "bu", B a = in; u32 n = in; V p[8]; a.getpoints(p); for (V& v : p) out(v); a.getpoint(n % 11, p[0]); out(p[0]))

OP("box2 make", "22", V2 a = in, b = in; out.all(NEW(B2, set(a, b)), NEW(B2, set(a.x, a.y, b.x, b.y))); out(NEW(B2, invalidate()), NEW(B2, null())))
OP("box2 grow", "B2f", B2 a = in; V2 v = in; float s = in; out(MADE(B2, shrink(s)), MADE(B2, shrink(v)), MADE(B2, grow(s)), MADE(B2, grow(v))); out.all(MADE(B2, add(v)), MADE(B2, offset(v)), NEW(B2, add(a, v))))
OP("box2 contains", "B2B", B2 a = in; V2 v = in; B2 b = in; out.all(bool(a.contains(v)), bool(a.contains(v.x, v.y))); out(bool(a.contains(b)), bool(a.contains(a))))
OP("box2 similar", "Bn", B2 a = in, b = in; out(bool(a.similar(b)), bool(_valid(a))))
OP("box2 merge", "BB2", B2 a = in, b = in; V2 v = in; out(MADE(B2, modify(v)), MADE(B2, merge(b)), NEW(B2, merge(a, b))))
OP("box2 measure", "B", B2 a = in; V2 v; float r; a.getsize(v); out(v); a.getradius(v); out(v, a.getradius()); a.getcenter(v); out(v); a.getsphere(v, r); out(v, r))
OP("box2 intersect", "BB", B2 a = in, b = in; out(bool(a.intersect(b))))
OP("box2 sort", "22", V2 a = in, b = in; B2 r; r.set(a, b); r.sort(); out(r))
static void pick(B2 a, V2 s, V2 d, Out& out) { out(bool(a.Pick(s, d)), bool(a.pick_exact(s, d))); if (d.x == d.x && d.y == d.y) { V2 p = s; bool r = a.Pick2(s, d, p); out(r); if (r) out(p); } }
OP("box2 pick", "Bd2", B2 a = in; V d = in; V2 s = in; V2 e; e.set(d.x, d.y); pick(a, s, e, out))
OP("box2 pick at it", "B2u", B2 a = in; V2 s = in; u32 n = in; V2 d; d.set(n & 1 ? a.min.x : a.max.x, n & 2 ? a.min.y : a.max.y); d.sub(s); if (n & 4) d.x += 2e-5f; if (n & 8) d.y -= 9e-6f; pick(a, s, d, out))

typedef Fplane P;
typedef Fplane2 P2;
OP("plane build", "vvv", V a = in, b = in, c = in; out(NEW(P, build(a, b, c)), NEW(P, build_precise(a, b, c)), NEW(P, build(a, b)), NEW(P, build_unit_normal(a, b))))
OP("plane build small", "vvvu", V a = in, b = in, c = in; u32 n = in; float s = n & 1 ? 1e-3f : 1e-12f; a.mul(s); b.mul(s); c.mul(s); out(NEW(P, build(a, b, c)), NEW(P, build_precise(a, b, c))))
OP("plane similar", "pnff", P a = in, b = in; float e = in, f = in; out(bool(a.similar(b)), bool(a.similar(b, e, f)), bool(_valid(a))))
OP("plane project", "pv", P a = in; V v = in; V r, t; a.project(r, v); ((const P&)a).project(t, v); out.all(r, t); out(a.classify(v), a.distance(v), MADE(P, normalize())))
template <class T, class W> static void plane(T a, W u, W v, Out& out)
{
	float t; W p; bool r;
	r = a.intersectRayDist(u, v, t); out(r); if (r) out(t);
	r = a.intersectRayPoint(u, v, p); out(r); if (r) out(p);
	r = a.intersect(u, v, p); out(r); if (r) out(p);
	r = a.intersect_2(u, v, p); out(r); if (r) out(p);
}
OP("plane intersect", "pvv", P a = in; V u = in, v = in; plane(a, u, v, out))
OP("plane intersect at it", "vvt", V u = in, v = in; float t = in; V n; n.sub(v, u); V p; p.lerp(u, v, t); P a; a.build(p, n); plane(a, u, v, out))
OP("plane transform", "pm", P a = in; M m = in; out(MADE(P, transform(m))))
OP("plane2 build", "22", V2 a = in, b = in; out(NEW(P2, build(a, b))))
OP("plane2 similar", "Pnff", P2 a = in, b = in; float e = in, f = in; out(bool(a.similar(b)), bool(a.similar(b, e, f)), bool(_valid(a))))
OP("plane2 project", "P2", P2 a = in; V2 v = in; V2 r; a.project(r, v); out(r, a.classify(v), a.distance(v), MADE(P2, normalize())))
OP("plane2 intersect", "P22", P2 a = in; V2 u = in, v = in; plane(a, u, v, out))
OP("plane2 intersect at it", "22t", V2 u = in, v = in; float t = in; V2 n; n.sub(v, u); V2 p; p.mad(u, n, t); P2 a; a.build(p, n); plane(a, u, v, out))

typedef Fsphere S;
static void ray(S a, V s, V d, float l, Out& out)
{
	int q; float t[2] = {0, 0};
	int r = a.intersect(s, d, l, q, t); out(r); if (r) { out(q, t[0]); if (q > 1 || r == 1) out(t[1]); }
	float f = l; out(int(a.intersect_full(s, d, f)), f);
	f = l; out(int(a.intersect(s, d, f)), f);
	f = l; out(int(a.intersect2(s, d, f)), f);
	out(bool(a.intersect(s, d)));
}
OP("sphere ray", "svd+", S a = in; V s = in, d = in; float l = in; ray(a, s, d, l, out))
OP("sphere ray at it", "svv+", S a = in; V s = in, d = in; float l = in; d.normalize_safe(); d.mad(a.P, d, a.R); d.sub(s); d.normalize(); ray(a, s, d, l, out))
OP("sphere contains", "ssv", S a = in, b = in; V v = in; out(a.intersect(b), bool(a.contains(v)), bool(a.contains(b)), a.volume(), bool(_valid(a))); S u; u.identity(); out(u))
OP("sphere contains near", "sn", S a = in, b = in; V v = b.P; v.x += b.R; out(a.intersect(b), bool(a.contains(v)), bool(a.contains(b))))
// Without NaN and infinity: with them C++ looks at spheres nobody set.
OP("sphere around", "l", u32 n = in; V p[64]; bool ok = true; for (u32 i = 0; i < n; i++) { p[i] = in; ok &= p[i].square_magnitude() < 1e12f; } out(ok); if (ok) { S s; Fsphere_compute(s, p, n); out(s); })

typedef Fobb O;
OP("obb make", "omf", O a = in; M m = in; float f = in; M r; a.xform_get(r); out(r, MADE(O, xform_set(m))); a.xform_full(r); out(r, NEW(O, transform(a, m)), NEW(O, invalidate()), NEW(O, identity())))
OP("obb ray", "ovd+", O a = in; V s = in, d = in; float l = in; bool r = a.intersect(s, d, l); out(r, l))
OP("obb ray at it", "ovv+", O a = in; V s = in, d = in; float l = in; d.mul(0.25f); d.add(a.m_translate); d.sub(s); bool r = a.intersect(s, d, l); out(r, l, a.contains(s)))
OP("obb point", "ov", O a = in; V v = in; out(a.contains(v)); a.ClampPointOBB(v); out(v))
OP("obb point near", "ovu", O a = in; V v = in; u32 n = in; V p; p.mul(a.m_halfsize, v); if (n & 1) p.x = a.m_halfsize.x; if (n & 2) p.y = a.m_halfsize.y; if (n & 4) p.z = 0;
	v = a.m_translate; v.mad(a.m_rotate.i, p.x); v.mad(a.m_rotate.j, p.y); v.mad(a.m_rotate.k, p.z); out(a.contains(v)); a.ClampPointOBB(v); out(v))
OP("obb box", "ob", O a = in; B b = in; V c, d; b.get_CD(c, d); out.all(a.intersectAABB(b), a.intersectAABB(c, d)))
OP("obb triangle", "ovvv", O a = in; V p[3] = {in, in, in}; out(a.intersectTri(p, false), a.intersectTri(p, true)))
static void contact(const V& p, void* o) { (*(Out*)o)(p); }
OP("obb contacts", "ovvv", O a = in; V p[3] = {in, in, in}; a.FindContactsClipping(p, contact, &out); out(out.count / 3))
OP("obb obb", "oo", O a = in, b = in; out.all(a.intersect(b), O().intersect(a, b)))
OP("obb obb close", "oovv", O a = in, b = in; V d = in, e = in; b.m_translate.mad(a.m_translate, d, 0.5f); out(a.intersect(b)); b.m_translate.mad(a.m_translate, e, 0.25f); out(a.intersect(b)))

typedef Fcylinder Y;
static void cylinder(Y a, V s, V d, float l, Out& out)
{
	float t[2]; Y::ecode c[2];
	int n = a.intersect(s, d, t, c); out(n); for (int i = 0; i < n; i++) out(t[i], int(c[i]));
	int r = a.intersect(s, d, l); out(r, l);
}
OP("cylinder ray", "yvd+", Y a = in; V s = in, d = in; float l = in; cylinder(a, s, d, l, out); out(bool(_valid(a))))
OP("cylinder ray at it", "yvv+u", Y a = in; V s = in, d = in; float l = in; u32 n = in; d.mul(0.25f); d.add(a.m_center); d.sub(s);
	if (n % 8 == 0) d = a.m_direction; if (n % 8 == 1) { V u, v; V::generate_orthonormal_basis(a.m_direction, u, v); d = n & 8 ? u : v; } cylinder(a, s, d, l, out))

typedef Frect R;
OP("rect make", "22", V2 a = in, b = in; R r; r.set(a, b); out.all(r, NEW(R, set(a.x, a.y, b.x, b.y))); out(r.lt, r.rb, NEW(R, null())); out.all(NEW(R, invalidate()), NEW(R, set_empty())))
OP("rect arithmetic", "r2", R a = in; V2 v = in; float x = v.x, y = v.y; out.all(MADE(R, add(x, y)), NEW(R, add(a, x, y))); out.all(MADE(R, sub(x, y)), NEW(R, sub(a, x, y)));
	out.all(MADE(R, mul(x, y)), NEW(R, mul(a, x, y))); out.all(MADE(R, div(x, y)), NEW(R, div(a, x, y))); out(MADE(R, shrink(x, y)), MADE(R, grow(x, y))))
OP("rect tests", "r2n", R a = in; V2 v = in; float x = in; float y = in; out.all(bool(a.in(v)), bool(a.in(v.x, v.y))); V2 c; a.getcenter(c); out(c); a.getsize(c); V2 w; w.set(a.width(), a.height()); out.all(c, w); out(bool(a.in(x, y))))
OP("rect similar", "rn", R a = in, b = in; out(bool(a.cmp(b))))
template <class T> static void common(T a, T b, Out& out) { out.all(bool(a.intersected(b)), bool(a.intersected(a, b))); T r; if (r.intersection(a, b)) out(r); }
OP("rect intersection", "rr", R a = in, b = in; common(a, b, out))
OP("irect", "Iii", Irect a = in; int x = in, y = in; out(MADE(Irect, add(x, y)), MADE(Irect, sub(x, y)), MADE(Irect, shrink(x, y)), MADE(Irect, grow(x, y)), NEW(Irect, invalidate()));
	Ivector2 c; a.getcenter(c); out(c); a.getsize(c); out(c, bool(a.in(x, y)), a.lt, a.rb))
OP("irect intersection", "II", Irect a = in, b = in; common(a, b, out))
