use super::{Op, Out};
use xr_rs::math::cylinder::Cylinder;
use xr_rs::math::*;

fn pick3(a: Box3, s: Vec3, d: Vec3, o: &mut Out) {
    o.put(a.pick(s, d));
    if d.x.is_nan() || d.y.is_nan() || d.z.is_nan() {
        return;
    }
    let (hit, p) = a.pick2(s, d);
    o.put(hit);
    if hit != Pick::None {
        o.put(p)
    }
}
fn pick(a: Box2, s: Vec2, d: Vec2, o: &mut Out) {
    o.put((a.pick(s, d), a.pick_exact(s, d)));
    if !d.x.is_nan() && !d.y.is_nan() {
        o.put(a.pick2(s, d))
    }
}
macro_rules! plane {
    ($a:expr, $u:expr, $v:expr, $o:expr) => {{
        let (a, u, v) = ($a, $u, $v);
        $o.put((a.intersect_ray_dist(u, v), a.intersect_ray_point(u, v), a.intersect(u, v), a.intersect_2(u, v)))
    }};
}
fn sphere(a: Sphere, s: Vec3, d: Vec3, l: f32, o: &mut Out) {
    let h = a.intersect_points(s, d, l);
    o.put(h.result);
    if h.result != Pick::None {
        o.put((h.quantity, h.at[0]));
        if h.quantity > 1 || h.result == Pick::OriginInside {
            o.put(h.at[1])
        }
    }
    for f in [Sphere::intersect_full, Sphere::intersect, Sphere::intersect2] {
        let mut dist = l;
        o.put(f(&a, s, d, &mut dist));
        o.put(dist)
    }
    o.put(a.intersect_line(s, d))
}
fn cylinder(a: Cylinder, s: Vec3, d: Vec3, mut l: f32, o: &mut Out) {
    let hits = a.intersect_points(s, d);
    o.put(hits.as_slice().len() as i32);
    for &(at, part) in hits.as_slice() {
        o.put((at, part as i32))
    }
    o.put(a.intersect(s, d, &mut l));
    o.put(l)
}

pub const OPS: &[Op] = &[
    ("box3 make", |i, o| { let (a, b) = (i.v(), i.v()); o.put((Box3::from_center(a, b), Box3::default(), Box3::UNIT, Box3::EMPTY, Box3::new(a, b))) }),
    ("box3 grow", |i, o| { let (a, v, s) = (i.b(), i.v(), Vec3::splat(i.f())); o.put((a.shrink(s), a.shrink(v), a.grow(s), a.grow(v), a.is_valid())) }),
    ("box3 shift", |i, o| { let (a, v) = (i.b(), i.v()); o.put((a.add(v), a.sub(v))) }),
    ("box3 contains", |i, o| { let (a, v, b) = (i.b(), i.v(), i.b()); o.put((a.contains(v), a.contains_box(&b), a.contains_box(&a))) }),
    ("box3 similar", |i, o| o.put(i.b().similar(&i.b()))),
    ("box3 merge", |i, o| { let (a, b, v) = (i.b(), i.b(), i.v()); o.put((a.modify(v), a.merge(&b), Box3::merge_of(&a, &b))) }),
    ("box3 xform", |i, o| { let (a, m, b) = (i.b(), i.m(), i.b()); o.put((a.xform(&m), a.modify_xform(&b, &m))) }),
    ("box3 measure", |i, o| {
        let (a, s) = (i.b(), i.f());
        o.put((a.size(), a.half_size(), a.radius(), a.volume(), a.center(), a.center_half_size(), a.sphere(), a.scale(s)))
    }),
    ("box3 intersect", |i, o| o.put(i.b().intersect(&i.b()))),
    ("box3 pick", |i, o| pick3(i.b(), i.v(), i.v(), o)),
    ("box3 pick at it", |i, o| { let (a, s, d) = (i.b(), i.v(), i.v()); pick3(a, s, a.center().add(d.mul(0.25)).sub(s), o) }),
    ("box3 corners", |i, o| { let (a, n) = (i.b(), i.u()); o.put((a.corners(), a.corner(n as usize % 11))) }),
    ("box2 make", |i, o| { let (a, b) = (i.v2(), i.v2()); o.put((Box2::new(a, b), Box2::EMPTY, Box2::default())) }),
    ("box2 grow", |i, o| { let (a, v, s) = (i.b2(), i.v2(), i.f()); let s = Vec2::new(s, s); o.put((a.shrink(s), a.shrink(v), a.grow(s), a.grow(v), a.add(v))) }),
    ("box2 contains", |i, o| { let (a, v, b) = (i.b2(), i.v2(), i.b2()); o.put((a.contains(v), a.contains_box(&b), a.contains_box(&a))) }),
    ("box2 similar", |i, o| { let (a, b) = (i.b2(), i.b2()); o.put((a.similar(&b), a.min.is_valid() && a.max.is_valid())) }),
    ("box2 merge", |i, o| { let (a, b, v) = (i.b2(), i.b2(), i.v2()); o.put((a.modify(v), a.merge(&b), Box2::merge_of(&a, &b))) }),
    ("box2 measure", |i, o| { let a = i.b2(); o.put((a.size(), a.half_size(), a.radius(), a.center(), a.sphere())) }),
    ("box2 intersect", |i, o| o.put(i.b2().intersect(&i.b2()))),
    ("box2 sort", |i, o| o.put(i.b2().sort())),
    ("box2 pick", |i, o| { let (a, d, s) = (i.b2(), i.v(), i.v2()); pick(a, s, Vec2::new(d.x, d.y), o) }),
    ("box2 pick at it", |i, o| {
        let (a, s, n) = (i.b2(), i.v2(), i.u());
        let mut d = Vec2::new(if n & 1 != 0 { a.min.x } else { a.max.x }, if n & 2 != 0 { a.min.y } else { a.max.y }).sub(s);
        if n & 4 != 0 { d.x += 2e-5 }
        if n & 8 != 0 { d.y -= 9e-6 }
        pick(a, s, d, o)
    }),
    ("plane build", |i, o| {
        let (a, b, c) = (i.v(), i.v(), i.v());
        o.put((Plane::from_points(a, b, c), Plane::from_points_precise(a, b, c), Plane::from_point_normal(a, b), Plane::from_point_unit_normal(a, b)))
    }),
    ("plane build small", |i, o| {
        let (a, b, c) = (i.v(), i.v(), i.v());
        let s = if i.u() & 1 != 0 { 1e-3 } else { 1e-12 };
        let (a, b, c) = (a.mul(s), b.mul(s), c.mul(s));
        o.put((Plane::from_points(a, b, c), Plane::from_points_precise(a, b, c)))
    }),
    ("plane similar", |i, o| { let (a, b, e, f) = (i.p(), i.p(), i.f(), i.f()); o.put((a.similar(&b, EPS, EPS), a.similar(&b, e, f), a.is_valid())) }),
    ("plane project", |i, o| { let (a, v) = (i.p(), i.v()); o.put((a.project(v), a.classify(v), a.distance(v), a.normalize())) }),
    ("plane intersect", |i, o| plane!(i.p(), i.v(), i.v(), o)),
    ("plane intersect at it", |i, o| { let (u, v, t) = (i.v(), i.v(), i.f()); plane!(Plane::from_point_normal(u.lerp(v, t), v.sub(u)), u, v, o) }),
    ("plane transform", |i, o| o.put(i.p().transform(&i.m()))),
    ("plane2 build", |i, o| o.put(Plane2::from_point_normal(i.v2(), i.v2()))),
    ("plane2 similar", |i, o| { let (a, b, e, f) = (i.p2(), i.p2(), i.f(), i.f()); o.put((a.similar(&b, EPS, EPS), a.similar(&b, e, f), a.is_valid())) }),
    ("plane2 project", |i, o| { let (a, v) = (i.p2(), i.v2()); o.put((a.project(v), a.classify(v), a.distance(v), a.normalize())) }),
    ("plane2 intersect", |i, o| plane!(i.p2(), i.v2(), i.v2(), o)),
    ("plane2 intersect at it", |i, o| { let (u, v, t) = (i.v2(), i.v2(), i.f()); let n = v.sub(u); plane!(Plane2::from_point_normal(u.mad(n, t), n), u, v, o) }),
    ("sphere ray", |i, o| sphere(i.s(), i.v(), i.v(), i.f(), o)),
    ("sphere ray at it", |i, o| { let (a, s, d, l) = (i.s(), i.v(), i.v(), i.f()); sphere(a, s, a.p.mad(d.normalize_safe(), a.r).sub(s).normalize(), l, o) }),
    ("sphere contains", |i, o| {
        let (a, b, v) = (i.s(), i.s(), i.v());
        o.put((a.intersect_sphere(&b), a.contains(v), a.contains_sphere(&b), a.volume(), a.is_valid(), Sphere::UNIT))
    }),
    ("sphere contains near", |i, o| { let (a, b) = (i.s(), i.s()); let mut v = b.p; v.x += b.r; o.put((a.intersect_sphere(&b), a.contains(v), a.contains_sphere(&b))) }),
    ("sphere around", |i, o| {
        let p: Vec<Vec3> = (0..i.u()).map(|_| i.v()).collect();
        o.put(p.iter().all(|p| p.square_magnitude() < 1e12).then(|| Sphere::around(&p)))
    }),
    ("obb make", |i, o| { let (a, m) = (i.o(), i.m()); i.f(); o.put((a.xform(), a.with_xform(&m), a.xform_full(), a.transform(&m), Obb::ZERO, Obb::UNIT)) }),
    ("obb ray", |i, o| { let (a, s, d, mut l) = (i.o(), i.v(), i.v(), i.f()); o.put(a.intersect_ray(s, d, &mut l)); o.put(l) }),
    ("obb ray at it", |i, o| { let (a, s, d, mut l) = (i.o(), i.v(), i.v(), i.f()); o.put(a.intersect_ray(s, d.mul(0.25).add(a.translate).sub(s), &mut l)); o.put((l, a.contains(s))) }),
    ("obb point", |i, o| { let (a, v) = (i.o(), i.v()); o.put((a.contains(v), a.clamp_point(v))) }),
    ("obb point near", |i, o| {
        let (a, v, n) = (i.o(), i.v(), i.u());
        let mut p = a.halfsize.mul_v(v);
        if n & 1 != 0 { p.x = a.halfsize.x }
        if n & 2 != 0 { p.y = a.halfsize.y }
        if n & 4 != 0 { p.z = 0.0 }
        let v = a.translate.mad(a.rotate.i, p.x).mad(a.rotate.j, p.y).mad(a.rotate.k, p.z);
        o.put((a.contains(v), a.clamp_point(v)))
    }),
    ("obb box", |i, o| o.put(i.o().hits_aabb(&i.b()))),
    ("obb triangle", |i, o| { let (a, p) = (i.o(), [i.v(), i.v(), i.v()]); o.put((a.hits_tri(p, false), a.hits_tri(p, true))) }),
    ("obb contacts", |i, o| {
        let mut count = 0u32;
        i.o().find_contacts([i.v(), i.v(), i.v()], |p| { o.put(p); count += 1 });
        o.put(count)
    }),
    ("obb obb", |i, o| o.put(i.o().hits_obb(&i.o()))),
    ("obb obb close", |i, o| {
        let (a, mut b, d, e) = (i.o(), i.o(), i.v(), i.v());
        b.translate = a.translate.mad(d, 0.5);
        o.put(a.hits_obb(&b));
        b.translate = a.translate.mad(e, 0.25);
        o.put(a.hits_obb(&b))
    }),
    ("cylinder ray", |i, o| { let a = i.y(); cylinder(a, i.v(), i.v(), i.f(), o); o.put(a.is_valid()) }),
    ("cylinder ray at it", |i, o| {
        let (a, s, d, l, n) = (i.y(), i.v(), i.v(), i.f(), i.u());
        let mut d = d.mul(0.25).add(a.center).sub(s);
        if n % 8 == 0 { d = a.direction }
        if n % 8 == 1 { let (u, v) = a.direction.orthonormal_basis(); d = if n & 8 != 0 { u } else { v } }
        cylinder(a, s, d, l, o)
    }),
    ("rect make", |i, o| { let r = Rect::from_corners(i.v2(), i.v2()); o.put((r, r.lt(), r.rb(), Rect::default(), Rect::EMPTY)) }),
    ("rect arithmetic", |i, o| { let (a, x, y) = (i.r(), i.f(), i.f()); o.put((a.add(x, y), a.sub(x, y), a.mul(x, y), a.div(x, y), a.shrink(x, y), a.grow(x, y))) }),
    ("rect tests", |i, o| { let (a, v, w) = (i.r(), i.v2(), i.v2()); o.put((a.contains(v), a.center(), a.size(), a.contains(w))) }),
    ("rect similar", |i, o| o.put(i.r().similar(&i.r()))),
    ("rect intersection", |i, o| { let (a, b) = (i.r(), i.r()); o.put(a.intersected(&b)); if let Some(r) = a.intersection(&b) { o.put(r) } }),
    ("irect", |i, o| {
        let (a, x, y) = (i.ir(), i.int(), i.int());
        o.put((a.add(x, y), a.sub(x, y), a.shrink(x, y), a.grow(x, y), IRect::EMPTY));
        o.put((a.center(), a.size(), a.contains(IVec2::new(x, y)), a.lt(), a.rb()))
    }),
    ("irect intersection", |i, o| { let (a, b) = (i.ir(), i.ir()); o.put(a.intersected(&b)); if let Some(r) = a.intersection(&b) { o.put(r) } }),
];
