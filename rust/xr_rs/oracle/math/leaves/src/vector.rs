use super::Op;
use xr_rs::math::*;

fn safe(a: i32) -> i32 {
    if a == 0 || a == -1 { 7 } else { a }
}

pub const OPS: &[Op] = &[
    ("vec3 make", |i, o| { let (a, b, c) = (i.f(), i.f(), i.f()); o.put((Vec3::new(a, b, c), Vec3::splat(a))) }),
    ("vec3 at", |i, o| { let a = i.v(); o.put(a.at(i.u() as usize % 3)) }),
    ("vec3 add", |i, o| { let (a, b, s) = (i.v(), i.v(), i.f()); let mut c = a; c += b; assert_eq!(c.x.is_nan(), (a + b).x.is_nan()); o.put((c, a.add_s(s))) }),
    ("vec3 sub", |i, o| { let (a, b, s) = (i.v(), i.v(), i.f()); let mut c = a; c -= b; assert_eq!(c.x.is_nan(), (a - b).x.is_nan()); o.put((c, a.sub_s(s))) }),
    ("vec3 mul", |i, o| { let (a, b, s) = (i.v(), i.v(), i.f()); let mut c = a; c *= s; assert_eq!(c.x.is_nan(), (s * a).x.is_nan()); o.put((a.mul_v(b), c)) }),
    ("vec3 div", |i, o| { let (a, b, s) = (i.v(), i.v(), i.f()); o.put((a.div_v(b), a.div(s), a / s)) }),
    ("vec3 neg abs", |i, o| { let a = i.v(); o.put((-a, a.abs())) }),
    ("vec3 min max", |i, o| { let (a, b) = (i.v(), i.v()); o.put((a.min(b), a.max(b))) }),
    ("vec3 similar", |i, o| { let (a, b, e) = (i.v(), i.v(), i.f()); o.put((a.similar(b, EPS_L), a.similar(b, e))) }),
    ("vec3 set length", |i, o| o.put(i.v().set_length(i.f()))),
    ("vec3 align", |i, o| o.put(i.v().align())),
    ("vec3 squeeze", |i, o| o.put(i.v().squeeze(i.f()))),
    ("vec3 clamp", |i, o| { let (a, b, c) = (i.v(), i.v(), i.v()); o.put((a.clamp(b, c), a.clamp_abs(b))) }),
    ("vec3 inertion", |i, o| o.put(i.v().inertion(i.v(), i.f()))),
    ("vec3 average", |i, o| o.put(i.v().average(i.v()))),
    ("vec3 lerp", |i, o| o.put(i.v().lerp(i.v(), i.f()))),
    ("vec3 mad", |i, o| { let (a, b, c, t) = (i.v(), i.v(), i.v(), i.f()); o.put((a.mad(b, t), a.mad_v(b, c))) }),
    ("vec3 length", |i, o| { let a = i.v(); o.put((a.square_magnitude(), a.magnitude())) }),
    ("vec3 normalize", |i, o| { let a = i.v(); o.put((a.normalize(), a.normalize_safe(), a.normalize_magn())) }),
    ("vec3 normalize short", |i, o| { let a = i.v(); let a = a.mul(i.f() * 1e-18); o.put((a.normalize(), a.normalize_safe())) }),
    ("vec3 exact normalize", |i, o| o.put(i.v().exact_normalize())),
    ("vec3 exact normalize short", |i, o| {
        let (a, n) = (i.v(), i.u());
        o.put(a.mul(if n & 1 != 0 { 1e-4 } else if n & 2 != 0 { 1e-3 } else { 1e-25 }).exact_normalize())
    }),
    ("vec3 random", |i, o| {
        let mut r = Random::new(i.int());
        let (axis, angle, a, l) = (i.v(), i.f(), i.v(), i.f());
        o.put(Vec3::random_dir(&mut r));
        o.put(Vec3::random_dir_in_cone(axis, angle, &mut r));
        o.put(Vec3::random_point_in_box(a, &mut r));
        o.put(Vec3::random_point_in_sphere(l, &mut r));
        o.put(r.rand_i())
    }),
    ("vec3 products", |i, o| { let (a, b) = (i.v(), i.v()); o.put((a.dot(b), a.cross(b))) }),
    ("vec3 distance", |i, o| { let (a, b) = (i.v(), i.v()); o.put((a.distance_to_xz(b), a.distance_to_xz_sqr(b), a.distance_to(b), a.distance_to_sqr(b))) }),
    ("vec3 from bary", |i, o| {
        let (a, b, c, d, t) = (i.v(), i.v(), i.v(), i.v(), i.v());
        o.put((Vec3::from_bary(a, b, c, t.x, t.y, t.z), Vec3::from_bary4([a, b, c, d], t.x, t.y, t.z, a.x)))
    }),
    ("vec3 normal", |i, o| { let (a, b, c) = (i.v(), i.v(), i.v()); o.put((Vec3::normal_non_normalized(a, b, c), Vec3::normal_of(a, b, c))) }),
    ("vec3 normal of thin", |i, o| { let (a, b, c) = (i.v(), i.v(), i.v()); o.put((Vec3::normal_non_normalized(a, b, c), Vec3::normal_of(a, b, c))) }),
    ("vec3 from hp", |i, o| o.put(Vec3::from_hp(i.f(), i.f()))),
    ("vec3 hp", |i, o| o.put(i.v().hp())),
    ("vec3 hp steep", |i, o| {
        let (mut a, n) = (i.v(), i.u());
        if n & 1 != 0 { a.x = 0.0 }
        if n & 2 != 0 { a.z = 0.0 }
        if n & 4 != 0 { a.y = 0.0 }
        if n & 8 != 0 { a.x *= 1e-7; a.z *= 1e-7 }
        o.put(a.hp())
    }),
    ("vec3 reflect slide", |i, o| { let (a, b) = (i.v(), i.v()); o.put((a.reflect(b), a.slide(b))) }),
    ("vec3 project", |i, o| o.put(i.v().project(i.v()))),
    ("vec3 orthonormal", |i, o| { let a = i.v(); o.put((a.orthonormal_basis(), a.orthonormal_basis_normalized())) }),
    ("vec3 orthonormal near y", |i, o| { let (a, b) = (i.v(), i.v()); let mut b = b.sub(a); b.y += 1.0; o.put(b.orthonormal_basis_normalized()) }),
    ("vec3 ema", |i, o| o.put(i.v().ema(i.v(), i.u(), i.u()))),
    ("vec3 angle to", |i, o| o.put(i.v().angle_to(i.v()))),
    ("vec3 angle to near", |i, o| o.put(i.v().angle_to(i.v()))),
    ("vec3 rotate", |i, o| o.put(i.v().rotate_xz(i.f()))),
    ("vec3 hash valid", |i, o| { let a = i.v(); o.put((a.hash_bits(), a.is_valid())) }),
    ("vec2 add sub", |i, o| { let (a, b, s) = (i.v2(), i.v2(), i.f()); o.put((a.add(b), a.add_s(s), a.sub(b), a.sub_s(s))) }),
    ("vec2 mul div", |i, o| { let (a, b, s) = (i.v2(), i.v2(), i.f()); o.put((a.mul_v(b), a.mul(s), a.div_v(b), a.div(s))) }),
    ("vec2 min max abs", |i, o| { let (a, b) = (i.v2(), i.v2()); o.put((a.min(b), a.max(b), a.abs(), a.at(1))) }),
    ("vec2 cross", |i, o| o.put(i.v2().cross())),
    ("vec2 products", |i, o| { let (a, b) = (i.v2(), i.v2()); o.put((a.dot(b), a.cross_z(b))) }),
    ("vec2 length", |i, o| { let (a, b) = (i.v2(), i.v2()); o.put((a.square_magnitude(), a.magnitude(), a.distance_to(b))) }),
    ("vec2 normalize", |i, o| { let a = i.v2(); o.put((a.normalize(), a.normalize_safe())) }),
    ("vec2 mad", |i, o| o.put(i.v2().mad(i.v2(), i.f()))),
    ("vec2 similar", |i, o| { let (a, b, e, f) = (i.v2(), i.v2(), i.f(), i.f()); o.put((a.similar(b, EPS_L), a.similar(b, e), a.similar_uv(b, e, f), a.is_valid())) }),
    ("vec2 average", |i, o| { let (a, b) = (i.v2(), i.v2()); o.put((a.average(b), a.average_geometric(b))) }),
    ("vec2 heading", |i, o| {
        let (mut a, n) = (i.v2(), i.u());
        if n & 1 != 0 { a.x = 0.0 }
        if n & 2 != 0 { a.y = 0.0 }
        o.put((a.h(), a.h_x()))
    }),
    ("ivec2", |i, o| {
        let (a, b, s) = (i.iv(), i.iv(), i.int());
        o.put((a.add(b), a.sub(b), a.mul_v(b), a.mul(s), a.min(b), a.max(b)));
        o.put((a.div_v(IVec2::new(safe(b.x), safe(b.y))), a.div(safe(s))))
    }),
    ("vec4 add sub", |i, o| { let (a, b, s) = (i.v4(), i.v4(), i.f()); o.put((a.add(b), a.add_s(s), a.sub(b), a.sub_s(s))) }),
    ("vec4 mul div", |i, o| { let (a, b, s) = (i.v4(), i.v4(), i.f()); o.put((a.mul_v(b), a.mul(s), a.div_v(b), a.div(s))) }),
    ("vec4 clamp", |i, o| { let (a, b, c) = (i.v4(), i.v4(), i.v4()); o.put((a.clamp(b, c), a.at(i.u() as usize % 4))) }),
    ("vec4 similar", |i, o| { let (a, b, e) = (i.v4(), i.v4(), i.f()); o.put((a.similar(b, EPS_L), a.similar(b, e), a.is_valid())) }),
    ("vec4 length", |i, o| { let a = i.v4(); o.put((a.square_magnitude(), a.magnitude(), a.normalize(), a.normalize_as_plane())) }),
    ("vec4 lerp", |i, o| o.put(i.v4().lerp(i.v4(), i.f()))),
];
