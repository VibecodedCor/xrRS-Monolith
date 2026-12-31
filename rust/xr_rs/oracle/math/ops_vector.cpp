// vec3.rs, vec2.rs, vec4.rs
#include "rig.h"

// A method of C++ changes its object. This gives the changed copy.
#define MADE(T, call) ([&] { T r = a; r.call; return r; }())
#define NEW(T, call) ([&] { T r; memset((void*)&r, 0xCD, sizeof r); r.call; return r; }())

OP("vec3 make", "fff", float a = in, b = in, c = in; out.all(NEW(V, set(a, b, c)), cr_fvector3(a, b, c)); out(cr_fvector3(a)))
OP("vec3 at", "vu", V a = in; u32 i = in; out(a[i % 3]))
OP("vec3 add", "vvf", V a = in, b = in; float s = in; out.all(MADE(V, add(b)), NEW(V, add(a, b)), MADE(V, add(b.x, b.y, b.z)), a + b); out.all(MADE(V, add(s)), NEW(V, add(a, s))))
OP("vec3 sub", "vvf", V a = in, b = in; float s = in; out.all(MADE(V, sub(b)), NEW(V, sub(a, b)), MADE(V, sub(b.x, b.y, b.z)), a - b); out.all(MADE(V, sub(s)), NEW(V, sub(a, s))))
OP("vec3 mul", "vvf", V a = in, b = in; float s = in; out.all(MADE(V, mul(b)), NEW(V, mul(a, b)), MADE(V, mul(b.x, b.y, b.z))); out.all(MADE(V, mul(s)), NEW(V, mul(a, s)), a * s, s * a))
OP("vec3 div", "vvf", V a = in, b = in; float s = in; out.all(MADE(V, div(b)), NEW(V, div(a, b)), MADE(V, div(b.x, b.y, b.z))); out.all(MADE(V, div(s)), NEW(V, div(a, s))); out(a / s))
OP("vec3 neg abs", "v", V a = in; out.all(MADE(V, invert()), NEW(V, invert(a)), -a); out.all(NEW(V, abs(a)), _abs(a)))
OP("vec3 min max", "vn", V a = in, b = in; out.all(MADE(V, min(b)), NEW(V, min(a, b)), _min(a, b)); out.all(MADE(V, max(b)), NEW(V, max(a, b)), _max(a, b)))
OP("vec3 similar", "vnf", V a = in, b = in; float e = in; out(bool(a.similar(b)), bool(a.similar(b, e))))
OP("vec3 set length", "vf", V a = in; float l = in; out(MADE(V, set_length(l))))
OP("vec3 align", "v", V a = in; out(MADE(V, align())))
OP("vec3 squeeze", "vf", V a = in; float e = in; out(MADE(V, squeeze(e))))
OP("vec3 clamp", "vvn", V a = in, b = in, c = in; out(MADE(V, clamp(b, c)), MADE(V, clamp(b))))
OP("vec3 inertion", "vvt", V a = in, b = in; float t = in; out(MADE(V, inertion(b, t))))
OP("vec3 average", "vv", V a = in, b = in; out.all(MADE(V, average(b)), NEW(V, average(a, b))))
OP("vec3 lerp", "vvt", V a = in, b = in; float t = in; out(NEW(V, lerp(a, b, t))))
OP("vec3 mad", "vvvf", V a = in, b = in, c = in; float t = in; out.all(MADE(V, mad(b, t)), NEW(V, mad(a, b, t))); out.all(MADE(V, mad(b, c)), NEW(V, mad(a, b, c))))
OP("vec3 length", "v", V a = in; out.all(a.square_magnitude(), sqaure_magnitude(a)); out.all(a.magnitude(), magnitude(a)))
OP("vec3 normalize", "v", V a = in; out.all(MADE(V, normalize()), NEW(V, normalize(a)), normalize(a)); out.all(MADE(V, normalize_safe()), MADE(V, normalize_safe(a)));
	float l = a.normalize_magn(); out(a, l))
OP("vec3 normalize short", "vf", V a = in; float l = in; a.mul(l * 1e-18f); out(MADE(V, normalize()), MADE(V, normalize_safe())))
OP("vec3 exact normalize", "v", V a = in; bool ok = exact_normalize(a); out(a, ok))
OP("vec3 exact normalize short", "vu", V a = in; u32 n = in; a.mul(n & 1 ? 1e-4f : n & 2 ? 1e-3f : 1e-25f); bool ok = exact_normalize(a); out(a, ok))
OP("vec3 random", "idav+", int seed = in; V axis = in; float angle = in; V a = in; float l = in; CRandom from(seed);
	out(NEW(V, random_dir(from))); out(NEW(V, random_dir(axis, angle, from))); out(NEW(V, random_point(a, from))); out(NEW(V, random_point(l, from))); out(from.randI()))
OP("vec3 products", "vv", V a = in, b = in; out.all(a.dotproduct(b), dotproduct(a, b)); out.all(NEW(V, crossproduct(a, b)), crossproduct(a, b)))
OP("vec3 distance", "vv", V a = in, b = in; out(a.distance_to_xz(b), a.distance_to_xz_sqr(b), a.distance_to(b), a.distance_to_sqr(b)))
OP("vec3 from bary", "vvvvv", V a = in, b = in, c = in, d = in, t = in; out.all(NEW(V, from_bary(a, b, c, t.x, t.y, t.z)), NEW(V, from_bary(a, b, c, t))); out(NEW(V, from_bary4(a, b, c, d, t.x, t.y, t.z, a.x))))
OP("vec3 normal", "vvv", V a = in, b = in, c = in; out(NEW(V, mknormal_non_normalized(a, b, c)), NEW(V, mknormal(a, b, c))))
OP("vec3 normal of thin", "vnn", V a = in, b = in, c = in; out(NEW(V, mknormal_non_normalized(a, b, c)), NEW(V, mknormal(a, b, c))))
OP("vec3 from hp", "aa", float h = in, p = in; out.all(NEW(V, setHP(h, p)), cr_fvector3_hp(h, p), cr_vectorHP(h, p)))
OP("vec3 hp", "d", V a = in; float h, p; a.getHP(h, p); out.all(h, a.getH()); out.all(p, a.getP()))
OP("vec3 hp steep", "vu", V a = in; u32 n = in; if (n & 1) a.x = 0; if (n & 2) a.z = 0; if (n & 4) a.y = 0; if (n & 8) { a.x *= 1e-7f; a.z *= 1e-7f; }
	float h, p; a.getHP(h, p); out.all(h, a.getH()); out.all(p, a.getP()))
OP("vec3 reflect slide", "vd", V a = in, b = in; out(NEW(V, reflect(a, b)), NEW(V, slide(a, b))))
OP("vec3 project", "vv", V a = in, b = in; out.all(MADE(V, project(b)), NEW(V, project(a, b))))
OP("vec3 orthonormal", "d", V a = in; V u, r; V::generate_orthonormal_basis(a, u, r); out(u, r); V::generate_orthonormal_basis_normalized(a, u, r); out(a, u, r))
OP("vec3 orthonormal near y", "vn", V a = in, b = in; b.sub(a); b.y += 1; V u, r; V::generate_orthonormal_basis_normalized(b, u, r); out(b, u, r))
OP("vec3 ema", "vviu", V a = in, b = in; u32 steps = in; Device.dwTimeDelta = in; out(MADE(V, ema(b, steps))))
OP("vec3 angle to", "vv", V a = in, b = in; out(angle_between_vectors(a, b)))
OP("vec3 angle to near", "vn", V a = in, b = in; out(angle_between_vectors(a, b)))
OP("vec3 rotate", "va", V a = in; float b = in; out(rotate_point(a, b)))
OP("vec3 hash valid", "v", V a = in; out(GetFvectorHash(a), bool(_valid(a))))

OP("vec2 add sub", "22f", V2 a = in, b = in; float s = in;
	out.all(MADE(V2, add(b)), NEW(V2, add(a, b)), MADE(V2, add(b.x, b.y))); out.all(MADE(V2, add(s)), NEW(V2, add(a, s)));
	out.all(MADE(V2, sub(b)), NEW(V2, sub(a, b)), MADE(V2, sub(b.x, b.y))); out.all(MADE(V2, sub(s)), NEW(V2, sub(a, s))))
OP("vec2 mul div", "22f", V2 a = in, b = in; float s = in; out(MADE(V2, mul(b)), MADE(V2, mul(s)), MADE(V2, div(b)), MADE(V2, div(s))))
OP("vec2 min max abs", "2n", V2 a = in, b = in; out.all(MADE(V2, min(b)), MADE(V2, min(b.x, b.y))); out.all(MADE(V2, max(b)), MADE(V2, max(b.x, b.y))); out(NEW(V2, abs(a)), ((float*)&a)[1]))
OP("vec2 cross", "2", V2 a = in; out.all(MADE(V2, rot90()), NEW(V2, cross(a)), a.Cross()))
OP("vec2 products", "22", V2 a = in, b = in; out.all(a.dot(b), a.dotproduct(b)); out(a.crossproduct(b)))
OP("vec2 length", "22", V2 a = in, b = in; out(a.square_magnitude(), a.magnitude(), a.distance_to(b)))
OP("vec2 normalize", "2", V2 a = in; out.all(MADE(V2, norm()), MADE(V2, normalize()), NEW(V2, normalize(a))); out.all(MADE(V2, norm_safe()), MADE(V2, normalize_safe()), MADE(V2, normalize_safe(a))))
OP("vec2 mad", "22f", V2 a = in, b = in; float s = in; out(NEW(V2, mad(a, b, s))))
OP("vec2 similar", "2nff", V2 a = in, b = in; float e = in, f = in; out(a.similar(b), a.similar(b, e), a.similar(b, e, f), bool(_valid(a))))
OP("vec2 average", "22", V2 a = in, b = in; out(NEW(V2, averageA(a, b)), NEW(V2, averageG(a, b))))
OP("vec2 heading", "2u", V2 a = in; u32 n = in; if (n & 1) a.x = 0; if (n & 2) a.y = 0; out(a.getH(), a.getH_X()))
typedef Ivector2 I2;
static void safe(int& a) { if (a == 0 || a == -1) a = 7; }
OP("ivec2", "iiiii", I2 a = in, b = in; int s = in; out(MADE(I2, add(b)), MADE(I2, sub(b)), MADE(I2, mul(b)), MADE(I2, mul(s)), MADE(I2, min(b)), MADE(I2, max(b)));
	safe(b.x); safe(b.y); safe(s); out(MADE(I2, div(b)), MADE(I2, div(s))))

OP("vec4 add sub", "44f", V4 a = in, b = in; float s = in;
	out.all(MADE(V4, add(b)), NEW(V4, add(a, b)), MADE(V4, add(b.x, b.y, b.z, b.w))); out.all(MADE(V4, add(s)), NEW(V4, add(a, s)));
	out.all(MADE(V4, sub(b)), NEW(V4, sub(a, b)), MADE(V4, sub(b.x, b.y, b.z, b.w))); out.all(MADE(V4, sub(s)), NEW(V4, sub(a, s))))
OP("vec4 mul div", "44f", V4 a = in, b = in; float s = in;
	out.all(MADE(V4, mul(b)), NEW(V4, mul(a, b)), MADE(V4, mul(b.x, b.y, b.z, b.w))); out.all(MADE(V4, mul(s)), NEW(V4, mul(a, s)));
	out.all(MADE(V4, div(b)), NEW(V4, div(a, b)), MADE(V4, div(b.x, b.y, b.z, b.w))); out.all(MADE(V4, div(s)), NEW(V4, div(a, s))))
OP("vec4 clamp", "44nu", V4 a = in, b = in, c = in; u32 i = in; out(MADE(V4, clamp(b, c)), a[i % 4]))
OP("vec4 similar", "4nf", V4 a = in, b = in; float e = in; out(bool(a.similar(b)), bool(a.similar(b, e)), bool(_valid(a))))
OP("vec4 length", "4", V4 a = in; out(a.magnitude_sqr(), a.magnitude(), MADE(V4, normalize()), MADE(V4, normalize_as_plane())))
OP("vec4 lerp", "44t", V4 a = in, b = in; float t = in; out(NEW(V4, lerp(a, b, t))))
