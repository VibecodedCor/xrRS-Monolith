//! Boxes, balls and cylinders of scripts, `fbox`, `Frect`, `Fobb`, `Fsphere` and `Fcylinder`, and colours, `fcolor`. And where all of these
//! values are handed to Lua, with vectors ([`super::vectors`]), matrices ([`super::matrices`]) and flags ([`super::flags`]).
//!
//! An argument may be the object itself. Then the C++ read what it had written already, and what came out stays the same.

use super::bind::offer::{fields, known, overload, shown, At, Nothing, Out, Shown};
use super::bind::whole::Whole;
use super::lua::State;
use super::vectors::functions;
use super::{flags, matrices, touch, vectors};
use crate::math::{Box3, Color, Cylinder, Matrix, Obb, Rect, Sphere, Vec2, Vec3, EPS_L};

known!(Color = "?$_color@M@");

/// What a new value is. `Default` of some of them is something else.
pub fn zero<T: Copy>() -> T {
    // SAFETY: only for the types here and in `vectors` and `matrices`, which are numbers
    unsafe { core::mem::zeroed() }
}

type B = *mut Box3;
type R = *const Box3;

unsafe fn merge(b: B, one: At<Box3>, other: At<Box3>) {
    *b = Box3::EMPTY;
    grow(b, one);
    grow(b, other);
}

/// First by the lower corner. A box may take in itself, and the upper corner of an empty one is another by then.
unsafe fn grow(b: B, by: At<Box3>) {
    *b = (*b).modify((*by.0).min);
    *b = (*b).modify((*by.0).max);
}

/// Grows by the turned corners of a box, which may be the one that grows.
unsafe fn modify(b: B, by: At<Box3>, m: At<Matrix>) {
    for i in 0..8 {
        *b = (*b).modify((*m.0).transform_tiny((*by.0).corner(i)));
    }
}

/// If it turns itself, each part of its lower corner is written before the next is made.
unsafe fn turn(b: B, by: At<Box3>, m: At<Matrix>) {
    let m = &*m.0;
    if b.cast_const() != by.0 {
        *b = (*by.0).xform(m);
        return;
    }
    let size = (*b).size();
    let from = &raw mut (*b).min;
    (*from).x = m.transform_tiny(*from).x;
    (*from).y = m.transform_tiny(*from).y;
    (*from).z = m.transform_tiny(*from).z;
    let (mut min, mut max) = ((*b).min, (*b).min);
    for way in [m.i.mul(size.x), m.j.mul(size.y), m.k.mul(size.z)] {
        for (by, min, max) in [(way.x, &mut min.x, &mut max.x), (way.y, &mut min.y, &mut max.y), (way.z, &mut min.z, &mut max.z)] {
            *(if by < 0.0 { min } else { max }) += by;
        }
    }
    *b = Box3 { min, max };
}

/// Where a ray goes into the box: 0 if it does not, 1 if it begins there, 2 from outside. `at` may have changed also if it does not, and
/// it may be the beginning or the direction itself.
unsafe fn pick(b: R, from: At<Vec3>, dir: At<Vec3>, at: Out<Vec3>) -> f64 {
    let part = |v: *const Vec3, i: usize| *v.cast::<f32>().add(i);
    let (min, max) = ((*b).min, (*b).max);
    let out = |i: usize, value: f32| at.0.cast::<f32>().add(i).write(value);
    let mut inside = true;
    let mut t = [-1.0f32; 3];
    for (i, t) in t.iter_mut().enumerate() {
        let side = if part(from.0, i) < min.at(i) {
            min.at(i)
        } else if part(from.0, i) > max.at(i) {
            max.at(i)
        } else {
            continue;
        };
        out(i, side);
        inside = false;
        // -0 counts as a direction
        if part(dir.0, i).to_bits() != 0 {
            *t = (side - part(from.0, i)) / part(dir.0, i);
        }
    }
    if inside {
        *at.0 = *from.0;
        return 1.0;
    }
    let mut plane = 0;
    for i in 1..3 {
        if t[i] > t[plane] {
            plane = i;
        }
    }
    if t[plane].is_sign_negative() {
        return 0.0;
    }
    for i in (0..3).filter(|&i| i != plane) {
        out(i, part(from.0, i) + t[plane] * part(dir.0, i));
        if part(at.0, i) < min.at(i) || part(at.0, i) > max.at(i) {
            return 0.0;
        }
    }
    2.0
}

unsafe fn boxes(l: *mut State) {
    let part = |name, at| shown::<Box3, f32>(name, at, true, |b| &b.min.x);
    let mut fields: Vec<Shown> = [c"x1", c"y1", c"z1", c"x2", c"y2", c"z2"].into_iter().enumerate().map(|(i, name)| part(name, i * 4)).collect();
    fields.extend(fields!(Box3; c"min" => min, c"max" => max));
    let mut all = functions! { Box3;
        c"set" {
            |_b, min: Vec3, max: Vec3| Box3 { min, max };
            |_b, x1: f32, y1: f32, z1: f32, x2: f32, y2: f32, z2: f32| Box3 { min: Vec3::new(x1, y1, z1), max: Vec3::new(x2, y2, z2) };
            |_b, a: Box3| a;
        }
        c"setb" { |_b, center: Vec3, half: Vec3| Box3::from_center(center, half); }
        c"null" { |_b| zero::<Box3>(); }
        c"identity" { |_b| Box3::from_center(Vec3::ZERO, Vec3::splat(0.5)); }
        c"invalidate" { |_b| Box3::EMPTY; }
        c"shrink" { |b, by: f32| b.shrink(Vec3::splat(by)); |b, by: Vec3| b.shrink(by); }
        c"grow" { |b, by: f32| b.grow(Vec3::splat(by)); |b, by: Vec3| b.grow(by); }
        c"add" { |b, by: Vec3| b.add(by); |_b, a: Box3, by: Vec3| a.add(by); }
        c"sub" { |b, by: Vec3| b.sub(by); }
        c"offset" { |b, by: Vec3| b.add(by); }
        c"is_valid" { => |b| b.is_valid(); }
        c"similar" { => |b, a: Box3| b.min.similar(a.min, EPS_L) && b.max.similar(a.max, EPS_L); }
        c"scale" { |b, by: f32| b.scale(by); }
        c"intersect" { => |b, a: Box3| b.intersect(&a); }
        c"pick" { => |b, from: Vec3, dir: Vec3| b.pick(from, dir); }
    };
    all.extend(vec![
        (
            c"contains",
            vec![
                overload(|b: R, x: f32, y: f32, z: f32| (*b).contains(Vec3::new(x, y, z))),
                overload(|b: R, p: Vec3| (*b).contains(p)),
                overload(|b: R, a: Box3| (*b).contains_box(&a)),
            ],
        ),
        (
            c"modify",
            vec![
                overload(|b: B, p: Vec3| *b = (*b).modify(p)),
                overload(|b: B, x: f32, y: f32, z: f32| *b = (*b).modify(Vec3::new(x, y, z))),
                overload(|b: B, by: At<Box3>, m: At<Matrix>| modify(b, by, m)),
            ],
        ),
        (
            c"merge",
            vec![
                overload(|b: B, by: At<Box3>| grow(b, by)),
                overload(|b: B, one: At<Box3>, other: At<Box3>| merge(b, one, other)),
            ],
        ),
        (c"xform", vec![overload(|b: B, by: At<Box3>, m: At<Matrix>| turn(b, by, m)), overload(|b: B, m: At<Matrix>| *b = (*b).xform(&*m.0))]),
        (
            c"getsize",
            vec![overload(|b: R, size: Out<Vec3>| {
                *size.0 = (*b).size();
                Nothing
            })],
        ),
        (
            c"getradius",
            vec![
                overload(|b: R, half: Out<Vec3>| {
                    *half.0 = (*b).half_size();
                    Nothing
                }),
                overload(|b: R| (*b).radius()),
            ],
        ),
        (c"getvolume", vec![overload(|b: R| (*b).volume())]),
        (c"getcenter", vec![overload(|b: R, center: Out<Vec3>| *center.0 = (*b).center())]),
        (
            c"get_CD",
            vec![overload(|b: R, center: Out<Vec3>, half: Out<Vec3>| {
                *half.0 = (*b).half_size();
                *center.0 = (*b).min.add(*half.0);
            })],
        ),
        // C++ writes the radius into an object, whatever that is, since scripts have no numbers that it could change
        (
            c"getsphere",
            vec![overload(|b: R, center: Out<Vec3>, radius: super::bind::offer::AnyObject<f32>| {
                *center.0 = (*b).center();
                *radius.0 = (*center.0).distance_to((*b).max);
            })],
        ),
        (c"pick2", vec![overload(|b: B, from: At<Vec3>, dir: At<Vec3>, at: Out<Vec3>| pick(b, from, dir, at))]),
        (
            c"getpoint",
            vec![overload(|b: R, which: i32, at: Out<Vec3>| {
                *at.0 = (*b).corner(which as usize);
                Nothing
            })],
        ),
    ]);
    Whole::<Box3>::new(c"fbox").made_by(|| zero::<Box3>()).fields(fields).functions(all).register(l, None);
}

/// Hands all of them to Lua.
///
/// # Safety
/// Lua is there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_values(l: *mut State) {
    Whole::<Color>::new(c"fcolor")
        .made_by(|| zero::<Color>())
        .fields(fields!(Color; c"r" => r, c"g" => g, c"b" => b, c"a" => a))
        .functions(functions! { Color;
            c"set" { |_c, r: f32, g: f32, b: f32, a: f32| Color { r, g, b, a }; |_c, a: Color| a; |_c, packed: u32| Color::from_u32(packed); }
        })
        .register(l, None);
    flags::register(l);
    matrices::register(l);
    vectors::register(l);
    boxes(l);

    let corner = |name, at| shown::<Rect, Vec2>(name, at, true, |_| &Vec2::ZERO);
    Whole::<Rect>::new(c"Frect")
        .made_by(|| zero::<Rect>())
        .fields(fields!(Rect; c"x1" => x1, c"x2" => x2, c"y1" => y1, c"y2" => y2))
        .fields(vec![corner(c"lt", 0), corner(c"rb", 8)])
        .functions(functions! { Rect; c"set" { |_r, x1: f32, y1: f32, x2: f32, y2: f32| Rect { x1, y1, x2, y2 }; } })
        .register(l, None);
    Whole::<Obb>::new(c"Fobb")
        .made_by(|| zero::<Obb>())
        .fields(fields!(Obb; ; c"translate" => translate, c"halfsize" => halfsize))
        .functions(vec![
            (c"intersect_box", vec![overload(|a: *const Obb, b: Obb| (*a).hits_obb(&b))]),
            (c"intersect_sphere", vec![overload(|a: *const Obb, b: Sphere| touch::box_and_ball(&*a, &b))]),
            (c"intersect_cylinder", vec![overload(|a: *const Obb, b: Cylinder| touch::cylinder_and_box(&b, &*a))]),
        ])
        .register(l, None);
    Whole::<Sphere>::new(c"Fsphere")
        .made_by(|| zero::<Sphere>())
        .fields(fields!(Sphere; ; c"pos" => p, c"radius" => r))
        .functions(vec![
            (c"intersect_box", vec![overload(|a: *const Sphere, b: Obb| touch::box_and_ball(&b, &*a))]),
            (c"intersect_sphere", vec![overload(|a: *const Sphere, b: Sphere| (*a).intersect_sphere(&b))]),
            (c"intersect_cylinder", vec![overload(|a: *const Sphere, b: Cylinder| touch::cylinder_and_ball(&b, &*a))]),
        ])
        .register(l, None);
    Whole::<Cylinder>::new(c"Fcylinder")
        .made_by(|| zero::<Cylinder>())
        .fields(fields!(Cylinder; ; c"center" => center, c"direction" => direction, c"height" => height, c"radius" => radius))
        .functions(vec![
            (c"intersect_box", vec![overload(|a: *const Cylinder, b: Obb| touch::cylinder_and_box(&*a, &b))]),
            (c"intersect_sphere", vec![overload(|a: *const Cylinder, b: Sphere| touch::cylinder_and_ball(&*a, &b))]),
            (c"intersect_cylinder", vec![overload(|a: *const Cylinder, b: Cylinder| touch::cylinders(&*a, &b))]),
        ])
        .register(l, None);
}
