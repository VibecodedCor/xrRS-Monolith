// matrix.rs, matrix33.rs, quat.rs
#include "rig.h"

#define MADE(T, call) ([&] { T r = a; r.call; return r; }())
#define NEW(T, call) ([&] { T r; memset((void*)&r, 0xCD, sizeof r); r.call; return r; }())

OP("matrix constants", "f", float a = in; out(NEW(M, identity()), NEW(M, mapXYZ()), NEW(M, mapXZY()), NEW(M, mapYXZ()), NEW(M, mapYZX()), NEW(M, mapZXY()), NEW(M, mapZYX()));
	out(NEW(M, mirrorX()), NEW(M, mirrorY()), NEW(M, mirrorZ())))
OP("matrix from axes", "vvvv", V a = in, b = in, c = in, d = in; out(NEW(M, set(a, b, c, d))))
OP("matrix rows", "m", M a = in; for (auto& r : a.m) for (float f : r) out(f); out(a.i, a._14_, a.j, a._24_, a.k, a._34_, a.c, a._44_))
OP("matrix is identity", "u", u32 n = in; M a; a.identity(); if (n & 1) memset((void*)&a, 0, sizeof a); if (n & 2) a.m[n >> 2 & 3][n >> 4 & 3] = -0.f; if (n & 64) a.m[n >> 7 & 3][n >> 9 & 3] = 1;
	out(a.has_identity(), a.has_inited()))
OP("matrix from quat", "qv", Q q = in; V v = in; out(NEW(M, rotation(q)), NEW(M, mk_xform(q, v))))
OP("matrix mul", "mm", M a = in, b = in; out.all(NEW(M, mul(a, b)), MADE(M, mulB_44(b)), [&] { M r = b; r.mulA_44(a); return r; }()))
OP("matrix mul 43", "mm", M a = in, b = in; out.all(NEW(M, mul_43(a, b)), MADE(M, mulB_43(b)), [&] { M r = b; r.mulA_43(a); return r; }()))
OP("matrix invert", "m", M a = in; out.all(NEW(M, invert(a)), MADE(M, invert())))
OP("matrix try invert", "mu", M a = in; u32 n = in; if (n & 1) a.k = a.i; if (n & 2) a.j.mul(1e-30f); M r; bool ok = r.invert_b(a); out(ok); if (ok) out(r))
OP("matrix transpose", "m", M a = in; out.all(NEW(M, transpose(a)), MADE(M, transpose())))
OP("matrix translate scale", "v", V a = in; out.all(NEW(M, translate(a)), NEW(M, translate(a.x, a.y, a.z))); out.all(NEW(M, scale(a)), NEW(M, scale(a.x, a.y, a.z))))
OP("matrix rotate", "a", float a = in; out(NEW(M, rotateX(a)), NEW(M, rotateY(a)), NEW(M, rotateZ(a))))
OP("matrix from dir norm", "dd", V a = in, b = in; out(NEW(M, rotation(a, b))))
OP("matrix from axis angle", "da", V a = in; float b = in; out(NEW(M, rotation(a, b))))
OP("matrix mul number", "mf", M a = in; float s = in; out.all(MADE(M, mul(s)), NEW(M, mul(a, s))); out.all(MADE(M, div(s)), NEW(M, div(a, s))))
OP("matrix projection", "a+++", float a = in, b = in, c = in, d = in; out(NEW(M, build_projection(a, b, c, d)), NEW(M, build_projection_HAT(a, b, c, d)), NEW(M, build_projection_ortho(a, b, c, d))))
OP("matrix camera", "vvd", V a = in, b = in, c = in; out(NEW(M, build_camera(a, b, c))))
OP("matrix camera dir", "vdd", V a = in, b = in, c = in; out(NEW(M, build_camera_dir(a, b, c))))
OP("matrix inertion", "mmt", M a = in, b = in; float t = in; out(MADE(M, inertion(b, t))))
OP("matrix transform tiny", "mv", M m = in; V v = in; V r, i = v; m.transform_tiny(r, v); m.transform_tiny(i); out.all(r, i);
	V2 t; m.transform_tiny32(t, v); out(t); V2 w; w.set(v.x, v.y); m.transform_tiny23(r, w); out(r))
OP("matrix transform dir", "mv", M m = in; V v = in; V r, i = v; m.transform_dir(r, v); m.transform_dir(i); out.all(r, i))
OP("matrix transform", "mv4", M m = in; V v = in; V4 w = in; V r, i = v; m.transform(r, v); m.transform(i); out.all(r, i); V4 t; m.transform(t, v); out(t); m.transform(t, w); out(t))
OP("matrix from hpb", "aaa", V a = in; out.all(NEW(M, setHPB(a.x, a.y, a.z)), NEW(M, setHPB(a))); out.all(NEW(M, setXYZ(a.x, a.y, a.z)), NEW(M, setXYZ(a))); out.all(NEW(M, setXYZi(a.x, a.y, a.z)), NEW(M, setXYZi(a))))
OP("matrix hpb", "Mu", M a = in; u32 n = in; if (n % 5 == 0) a.i.y = a.j.y = 0;
	V r, t; a.getHPB(r); a.getHPB(t.x, t.y, t.z); out.all(r, t); a.getXYZ(r); a.getXYZ(t.x, t.y, t.z); out.all(r, t); a.getXYZi(r); a.getXYZi(t.x, t.y, t.z); out.all(r, t))
OP("matrix valid", "m", M a = in; out(bool(_valid(a))))

OP("matrix33 set", "mfv", M a = in; float f = in; V v = in; out(NEW(M3, set(a)), NEW(M3, set_rapid(a)), NEW(M3, transpose(a)), NEW(M3, identity()), NEW(M3, MskewV(v))))
OP("matrix33 transpose", "3u", M3 a = in; u32 n = in; out.all(NEW(M3, transpose(a)), MADE(M3, transpose())); for (float f : a.mm) out(f); out(a.row[n % 3]))
OP("matrix33 mul", "33v", M3 a = in, b = in; V t = in; out(NEW(M3, MxM(a, b)), NEW(M3, MTxM(a, b)), NEW(M3, MxMT(a, b)), NEW(M3, MxMpV(a, b, t))))
OP("matrix33 inverse", "3", M3 a = in; out(NEW(M3, Mqinverse(a))))
OP("matrix33 column", "33uu", M3 a = in, b = in; u32 i = in, j = in; out(MADE(M3, McolcMcol(i % 3, b, j % 3))))
OP("matrix33 mul vec", "3vvf", M3 a = in; V v = in, w = in; float s = in; V r;
	a.MxV(r, v); out(r); a.MxVpV(r, v, w); out(r); a.sMxVpV(r, s, v, w); out(r); a.MTxV(r, v); out(r); a.MTxVpV(r, v, w); out(r); a.MTxVmV(r, v, w); out(r); a.sMTxV(r, s, v); out(r))
static void eigen(M3 a, Out& out) { M3 v; V d; int n = v.Meigen(d, a); out(n < 50); if (n < 50) out(v, d, n); out(a); }
OP("matrix33 eigen", "3", M3 a = in; eigen(a, out))
OP("matrix33 eigen small", "vvf", V d = in, o = in; float s = in; M3 a; a.identity(); a._11 = d.x; a._22 = d.y; a._33 = d.z; o.mul(s * 1e-4f); a._12 = a._21 = o.x; a._13 = a._31 = o.y; a._23 = a._32 = o.z; eigen(a, out))
OP("matrix33 valid", "3", M3 a = in; out(bool(_valid(a))))

OP("quat make", "ffff", float a = in, b = in, c = in, d = in; out(NEW(Q, set(a, b, c, d)), NEW(Q, identity())))
OP("quat from matrix", "Mf", M a = in; float f = in; Q r; memset((void*)&r, 0x7f, 16); Q old = r; r.set(a); bool set = memcmp((void*)&r, (void*)&old, 16); out(set); if (set) out(r))
OP("quat from any matrix", "m", M a = in; Q r; memset((void*)&r, 0x7f, 16); Q old = r; r.set(a); bool set = memcmp((void*)&r, (void*)&old, 16); out(set); if (set) out(r))
OP("quat from diagonal", "vv", V d = in, o = in; M a; a.identity(); a._11 = d.x; a._22 = d.y; a._33 = d.z; a._12 = o.x; a._13 = o.y; a._23 = o.z;
	Q r; memset((void*)&r, 0x7f, 16); Q old = r; r.set(a); bool set = memcmp((void*)&r, (void*)&old, 16); out(set); if (set) out(r))
OP("quat arithmetic", "qq", Q a = in, b = in; out(NEW(Q, mul(a, b))); out.all(NEW(Q, add(a, b)), MADE(Q, add(b))); out.all(NEW(Q, sub(a, b)), MADE(Q, sub(b))))
OP("quat length", "qu", Q a = in; u32 n = in; if (n % 8 == 0) { a.x *= 1e-6f; a.y *= 1e-6f; a.z *= 1e-6f; a.w *= 1e-6f; } if (n % 8 == 1) a.w *= 1.0005f;
	out(a.magnitude(), bool(a.isUnit()), MADE(Q, normalize())))
OP("quat inverse", "q", Q a = in; out.all(MADE(Q, inverse()), NEW(Q, inverse(a))); out.all(MADE(Q, inverse_with_w()), NEW(Q, inverse_with_w(a))))
OP("quat from ypr", "aaa", V a = in; out.all(NEW(Q, rotationYawPitchRoll(a.x, a.y, a.z)), NEW(Q, rotationYawPitchRoll(a))))
OP("quat axis angle", "daq", V a = in; float b = in; Q q = in; out(NEW(Q, rotation(a, b))); bool ok = q.get_axis_angle(a, b); out(ok); if (ok) out(a, b))
OP("quat slerp", "qqt", Q a = in, b = in; float t = in; out(NEW(Q, slerp(a, b, t))))
OP("quat slerp near", "qnt", Q a = in, b = in; float t = in; out(NEW(Q, slerp(a, b, t))))
OP("quat similar", "qnfu", Q a = in, b = in; float e = in; u32 n = in; if (n & 1) b.inverse_with_w(); out(bool(a.cmp(b)), bool(a.cmp(b, e))))
OP("quat exp", "q", Q a = in; out(NEW(Q, exp(a)), bool(_valid(a))))
