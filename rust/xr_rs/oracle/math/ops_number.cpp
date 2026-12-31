// scalar.rs, angle.rs, random.rs, color.rs, pack.rs
#include "rig.h"
#include "pack_excerpt.h"

OP("min max", "fn", float a = in, b = in; out(_min(a, b), _max(a, b)))
OP("clamp", "ffn", float a = in, b = in, c = in; float r = a; clamp(r, b, c); out.all(r, clampr(a, b, c)))
OP("clamp int", "iii", int a = in, b = in, c = in; out(clampr(a, b, c)))
OP("similar", "fnf", float a = in, b = in, c = in; out(bool(fsimilar(a, b)), bool(fsimilar(a, b, c)), bool(fis_zero(a)), bool(fis_zero(a, c))))
OP("valid", "f", float a = in; out(bool(_valid(a))))
OP("degrees", "f", float a = in; out(deg2rad(a), rad2deg(a)))
OP("snap", "f+", float a = in, b = in; out(snapto(a, b)))
OP("lerp", "fft", float a = in, b = in, c = in; out(_lerp(a, b, c), _lerpc(a, b, c)))
OP("inertion", "fft", float a = in, b = in, c = in; out(_inertion(a, b, c)))
OP("pow", "+f", float a = in, b = in; out(_powf(a, b)))
static const float round_powers[] = {2, 0.5f, 1, 0};
OP("pow round", "+u+", float a = in; u32 n = in; float d = in; out(_powf(a, round_powers[n & 3]), _powf(a, round_powers[n & 3] + d * 1e-5f)))
OP("ordered", "fnn", float a = in, b = in, c = in; out(are_ordered(a, b, c), is_between(a, b, c)))
OP("trunc", "f", float a = in; out(int(a)))
OP("floor ceil", "f", float a = in; out(iFloor(a), iCeil(a)))
OP("floor ceil near", "in", u32 n = in; float a = float(int(n) % 1000000); float b = in; out(iFloor(a), iCeil(a), iFloor(b), iCeil(b), iFloor(nextafterf(a, 1e9f)), iCeil(nextafterf(a, -1e9f))))
OP("gremlin", "f", float a = in; out(fis_gremlin(a), fis_denormal(a)))
OP("approximate", "f", float a = in; out(apx_InvSqrt(a), apx_asin(a), apx_acos(a)))
OP("bits", "u", u32 a = in; out.all(btwLowestBitMask(a), u32(btwLowestBitMask(int(a)))); out.all(btwIsPow2(a), btwIsPow2(int(a)));
	out.all(btwCount1(a), u32(btwCount1(u64(a)))); a &= 0x7fffffff; if (a > 0x40000000) a = 0; out.all(btwPow2_Ceil(a), u32(btwPow2_Ceil(int(a)))))

OP("angle normalize", "a", float a = in; out(angle_normalize_always(a), angle_normalize(a), angle_normalize_signed(a)))
OP("angle normalize any", "f", float a = in; out(angle_normalize_always(a), angle_normalize(a), angle_normalize_signed(a)))
OP("angle difference", "aa", float a = in, b = in; out(angle_difference_signed(a, b), angle_difference(a, b)))
OP("angle turn", "aatt", float a = in, b = in, c = in, d = in; bool r = angle_lerp(a, b, c, d); out(r, a))
OP("angle turn near", "ant+", float a = in, b = in, c = in, d = in; bool r = angle_lerp(a, b, c, d); out(r, a))
OP("angle lerp", "aat", float a = in, b = in, c = in; out(angle_lerp(a, b, c)))
OP("angle inertion", "aat+t", float a = in, b = in, c = in, d = in, e = in; out(angle_inertion(a, b, c, d, e)))
OP("angle inertion var", "aat++t", float a = in, b = in, c = in, d = in, e = in, f = in; out(angle_inertion_var(a, b, c, d, e, f)))
OP("angle euler inertion", "aaaaaatt", V a = in, b = in; float c = in, d = in; out(EulerYawPitchRollInertion(a, b, c, d)))
OP("angle euler inertion near", "vntt", V a = in, b = in; float c = in, d = in; out(EulerYawPitchRollInertion(a, b, c, d)))

OP("random int", "iiii", int seed = in, a = in, b = in, c = in; CRandom r(seed);
	out(r.randI()); out(r.randI(a)); out(r.randI(b, c)); out(r.randIs(a)); out(r.randIs(b, c)); r.seed(c); out(r.randI(), r.maxI()))
OP("random float", "ifff", int seed = in; float a = in, b = in, c = in; CRandom r(seed);
	out(r.randF()); out(r.randF(a)); out(r.randF(b, c)); out(r.randFs(a)); out(r.randFs(b, c)); out(CRandom().randF()))

OP("color pack", "uuuu", u32 a = in, b = in, c = in, d = in; out.all(color_argb(a, b, c, d), color_rgba(b, c, d, a)); out(color_xrgb(b, c, d)))
OP("color pack float", "C", float a = in, b = in, c = in, d = in; out.all(color_argb_f(a, b, c, d), color_rgba_f(b, c, d, a)))
OP("color parts", "uu", u32 a = in, b = in; out(color_get_R(a), color_get_G(a), color_get_B(a), color_get_A(a), subst_red(a, b), subst_green(a, b), subst_blue(a, b), subst_alpha(a, b));
	out.all(bgr2rgb(a), rgb2bgr(a)))
OP("color u32", "u", u32 a = in; Fcolor c, w; c.set(a); w.set_windows(a); out(c, w, c.get(), w.get(), c.get_windows(), w.get_windows()))
OP("color to u32", "C", Fcolor c = in; out(c.get(), c.get_windows()))
OP("color adjust", "Cf", Fcolor c = in; float f = in; Fcolor a = c, b = c, x = c, y = c; a.adjust_contrast(f); x.adjust_contrast(c, f); b.adjust_saturation(f); y.adjust_saturation(c, f);
	out.all(a, x); out.all(b, y))
OP("color arithmetic", "Ccf", Fcolor c = in, d = in; float f = in; Fcolor r, t;
	r = c; r.modulate(d); t.modulate(c, d); out.all(r, t);
	r = c; r.negative(); t.negative(c); out.all(r, t);
	r = c; r.sub_rgb(f); out(r); r = c; r.add_rgb(f); out(r); r = c; r.add_rgba(f); out(r);
	r = c; r.mul_rgb(f); t = c; t.mul_rgb(c, f); out.all(r, t);
	r = c; r.mul_rgba(f); t.mul_rgba(c, f); out.all(r, t))
OP("color length", "C", Fcolor c = in; out(c.magnitude_sqr_rgb(), c.magnitude_rgb(), c.intensity()); Fcolor r = c, t = c; r.normalize_rgb(); t.normalize_rgb(c); out.all(r, t))
OP("color lerp", "CCCt", Fcolor a = in, b = in, c = in; float t = in; Fcolor r; r.lerp(a, b, t); out(r); r.lerp(a, b, c, t); out(r))
OP("color similar", "cnf", Fcolor a = in, b = in; float e = in; out(bool(a.similar_rgb(b)), bool(a.similar_rgba(b)), bool(a.similar_rgb(b, e)), bool(a.similar_rgba(b, e)), bool(_valid(a))))

static u32 word16(const u8* p) { return p[0] | p[1] << 8; }
template <class F> static u32 written(F f)
{
	EngineWriter a = {};
	EngineFile b = {};
	f(a);
	f(b);
	if (a.at != b.at || memcmp(a.bytes, b.bytes, a.at)) { printf("  DIFFERS: packets and files\n"); Out::bad = true; }
	return word16(a.bytes);
}
OP("pack float", "tff", float a = in, b = in, c = in; out(written([&](auto& w) { w.w_float_q16(a, b, c); }), written([&](auto& w) { w.w_float_q8(a, b, c); })))
OP("pack float unit", "t", float a = in; out(written([&](auto& w) { w.w_float_q16(a, 0, 1); }), written([&](auto& w) { w.w_float_q8(a, 0, 1); })))
OP("pack angle", "a", float a = in; out(written([&](auto& w) { w.w_angle16(a); }), written([&](auto& w) { w.w_angle8(a); })))
OP("unpack float", "uff", u32 a = in; float b = in, c = in; out(EngineReader{(u8*)&a}.r_float_q16(b, c), EngineReader{(u8*)&a}.r_float_q8(b, c)))
OP("unpack angle", "u", u32 a = in; out(EngineReader{(u8*)&a}.r_angle16(), EngineReader{(u8*)&a}.r_angle8()))
// Which of two NaN a sum gives depends on the order that the compiler adds them in, and iFloor looks at its bits
OP("pack direction", "d", V a = in; if ((a.x != a.x) + (a.y != a.y) + (a.z != a.z) > 1) a.set(0, 0, 1); out(u32(pvCompress(a))))
OP("unpack direction", "u", u32 a = in; V r; EngineReader{(u8*)&a}.r_dir(r); out(r))
OP("pack vector", "v", V a = in; EngineWriter w; w.w_sdir(a); float l; memcpy(&l, w.bytes + 2, 4); out(word16(w.bytes), l))
OP("unpack vector", "uf", u32 a = in; float l = in; u8 bytes[6]; memcpy(bytes, &a, 2); memcpy(bytes + 2, &l, 4); V r; EngineReader{bytes}.r_sdir(r); out(r))
