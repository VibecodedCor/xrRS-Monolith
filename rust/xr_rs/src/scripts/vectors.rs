//! Vectors of scripts: `vector`, `vector2` and `vector4`.

use super::bind::offer::{fields, free, known, overload, At, MaybeSelf, Nothing, Number, Out};
use super::bind::whole::Whole;
use super::lua::State;
use super::shapes::zero;
use crate::engine_device::spaces::hands_space;
use crate::math::{Vec2, Vec3, Vec4};

known!(Vec2 = "?$_vector2@M@", Vec3 = "?$_vector3@M@", Vec4 = "?$_vector4@M@");

/// All functions of a class. `|v, ...| new value` changes the object and gives it back, `=> |v, ...|` gives something else.
macro_rules! functions {
    (@one $t:ty, => |$v:ident $(, $a:ident: $k:ty)*| $does:expr) => { overload(|$v: &mut $t $(, $a: $k)*| $does) };
    (@one $t:ty, |$v:ident $(, $a:ident: $k:ty)*| $new:expr) => { overload(|$v: &mut $t $(, $a: $k)*| { *$v = $new; }) };
    ($t:ty; $($name:literal { $($overload:tt)* })*) => { vec![$(($name, functions!(@list $t, [] $($overload)*))),*] };
    (@list $t:ty, [$($done:expr,)*]) => { vec![$($done),*] };
    (@list $t:ty, [$($done:expr,)*] => |$v:ident $(, $a:ident: $k:ty)*| $does:expr; $($rest:tt)*) => {
        functions!(@list $t, [$($done,)* functions!(@one $t, => |$v $(, $a: $k)*| $does),] $($rest)*)
    };
    (@list $t:ty, [$($done:expr,)*] |$v:ident $(, $a:ident: $k:ty)*| $does:expr; $($rest:tt)*) => {
        functions!(@list $t, [$($done,)* functions!(@one $t, |$v $(, $a: $k)*| $does),] $($rest)*)
    };
}
pub(super) use functions;

/// Of functions that fit equally well the first is called, so the order counts. The types are what C++ calls them.
pub unsafe fn register(l: *mut State) {
    Whole::<Vec3>::new(c"vector")
        .made_by(|| zero::<Vec3>())
        .fields(fields!(Vec3; c"x" => x, c"y" => y, c"z" => z))
        .statics(vec![
            (c"generate_orthonormal_basis", free(|dir: At<Vec3>, up: Out<Vec3>, right: Out<Vec3>| basis(dir.0, up.0, right.0))),
            (c"generate_orthonormal_basis_normalized", free(|dir: Out<Vec3>, up: Out<Vec3>, right: Out<Vec3>| basis_normalized(dir.0, up.0, right.0))),
        ])
        .functions(functions! { Vec3;
            c"hud_to_world" { |v| hands_space(false).point(*v); }
            c"world_to_hud" { |v| hands_space(true).point(*v); }
            c"hud_to_world_dir" { |v| hands_space(false).direction(*v); }
            c"world_to_hud_dir" { |v| hands_space(true).direction(*v); }
            c"set" { |_v, x: f32, y: f32, z: f32| Vec3::new(x, y, z); |_v, a: Vec3| a; }
            c"add" {
                |v, s: f32| v.add_s(s); |v, x: f32, y: f32, z: f32| v.add(Vec3::new(x, y, z)); |v, a: Vec3| v.add(a);
                |_v, a: Vec3, b: Vec3| a.add(b); |_v, a: Vec3, s: f32| a.add_s(s);
            }
            c"sub" {
                |v, s: f32| v.sub_s(s); |v, x: f32, y: f32, z: f32| v.sub(Vec3::new(x, y, z)); |v, a: Vec3| v.sub(a);
                |_v, a: Vec3, b: Vec3| a.sub(b); |_v, a: Vec3, s: f32| a.sub_s(s);
            }
            c"mul" {
                |v, s: f32| v.mul(s); |v, x: f32, y: f32, z: f32| v.mul_v(Vec3::new(x, y, z)); |v, a: Vec3| v.mul_v(a);
                |_v, a: Vec3, b: Vec3| a.mul_v(b); |_v, a: Vec3, s: f32| a.mul(s);
            }
            c"div" {
                |v, s: f32| v.div(s); |v, x: f32, y: f32, z: f32| v.div_v(Vec3::new(x, y, z)); |v, a: Vec3| v.div_v(a);
                |_v, a: Vec3, b: Vec3| a.div_v(b); |_v, a: Vec3, s: f32| a.div(s);
            }
            c"invert" { |v| v.neg(); |_v, a: Vec3| a.neg(); }
            c"min" { |v, a: Vec3| v.min(a); |_v, a: Vec3, b: Vec3| a.min(b); }
            c"max" { |v, a: Vec3| v.max(a); |_v, a: Vec3, b: Vec3| a.max(b); }
            c"abs" { |_v, a: Vec3| a.abs(); }
            c"similar" { => |v, a: Vec3, eps: f32| Number(v.similar(a, eps)); }
            c"set_length" { |v, length: f32| v.set_length(length); }
            c"align" { |v| v.align(); }
            c"clamp" { |v, a: Vec3| v.clamp_abs(a); |v, low: Vec3, high: Vec3| v.clamp(low, high); }
            c"inertion" { |v, a: Vec3, part: f32| v.inertion(a, part); }
            c"average" { |v, a: Vec3| v.average(a); |_v, a: Vec3, b: Vec3| a.average(b); }
            c"lerp" { |_v, a: Vec3, b: Vec3, t: f32| a.lerp(b, t); }
            c"mad" {
                |v, d: Vec3, m: f32| v.mad(d, m); |_v, p: Vec3, d: Vec3, m: f32| p.mad(d, m);
                |v, d: Vec3, s: Vec3| v.mad_v(d, s); |_v, p: Vec3, d: Vec3, s: Vec3| p.mad_v(d, s);
            }
            c"magnitude" { => |v| v.magnitude(); }
            c"normalize" { |v| v.normalize_safe(); |v, a: Vec3| normalized(*v, a); }
            c"normalize_safe" { |v| v.normalize_safe(); |v, a: Vec3| normalized(*v, a); }
            c"dotproduct" { => |v, a: Vec3| v.dot(a); }
            c"crossproduct" { |v, a: MaybeSelf<Vec3>, b: MaybeSelf<Vec3>| crossproduct(*v, a, b); }
            c"distance_to_xz" { => |v, a: Vec3| v.distance_to_xz(a); }
            c"distance_to_xz_sqr" { => |v, a: Vec3| v.distance_to_xz_sqr(a); }
            c"distance_to_sqr" { => |v, a: Vec3| v.distance_to_sqr(a); }
            c"distance_to" { => |v, a: Vec3| v.distance_to(a); }
            c"setHP" { |_v, h: f32, p: f32| Vec3::from_hp(h, p); }
            c"getH" { => |v| v.h(); }
            c"getP" { => |v| v.p(); }
            c"reflect" { |_v, way: Vec3, norm: Vec3| way.reflect(norm); }
            c"slide" { |_v, way: Vec3, norm: Vec3| way.slide(norm); }
            c"project" { |_v, a: Vec3, on: Vec3| a.project(on); |v, on: Vec3| v.project(on); }
        })
        .register(l, None);
    Whole::<Vec2>::new(c"vector2")
        .made_by(|| zero::<Vec2>())
        .fields(fields!(Vec2; c"x" => x, c"y" => y))
        .functions(functions! { Vec2;
            c"normalize" { |v| v.normalize(); }
            c"set" { |_v, x: f32, y: f32| Vec2::new(x, y); |_v, a: Vec2| a; }
            c"abs" { |_v, a: Vec2| a.abs(); }
            c"min" { |v, x: f32, y: f32| v.min(Vec2::new(x, y)); |v, a: Vec2| v.min(a); }
            c"max" { |v, x: f32, y: f32| v.max(Vec2::new(x, y)); |v, a: Vec2| v.max(a); }
            c"add" {
                |v, s: f32| v.add_s(s); |v, x: f32, y: f32| v.add(Vec2::new(x, y)); |v, a: Vec2| v.add(a);
                |_v, a: Vec2, b: Vec2| a.add(b); |_v, a: Vec2, s: f32| a.add_s(s);
            }
            c"sub" {
                |v, s: f32| v.sub_s(s); |v, x: f32, y: f32| v.sub(Vec2::new(x, y)); |v, a: Vec2| v.sub(a);
                |_v, a: Vec2, s: f32| a.sub_s(s); |_v, a: Vec2, b: Vec2| a.sub(b);
            }
            c"mul" { |v, s: f32| v.mul(s); |v, a: Vec2| v.mul_v(a); }
            c"div" { |v, s: f32| v.div(s); |v, a: Vec2| v.div_v(a); }
            c"mad" { |_v, p: Vec2, d: Vec2, m: f32| p.mad(d, m); }
            c"rot90" { |v| Vec2::new(v.y, -v.x); }
            c"crossproduct" { => |v, a: Vec2| v.cross_z(a); }
            c"dotproduct" { => |v, a: Vec2| v.dot(a); }
            c"distance_to" { => |v, a: Vec2| v.distance_to(a); }
            c"magnitude" { => |v| v.magnitude(); }
            c"similar" { => |v, a: Vec2, eps: f32| v.similar(a, eps); }
            c"averageA" { |_v, a: Vec2, b: Vec2| a.average(b); }
            c"averageG" { |_v, a: Vec2, b: Vec2| a.average_geometric(b); }
            c"getH_Y" { => |v| v.h(); }
            c"getH_X" { => |v| v.h_x(); }
        })
        .register(l, None);
    Whole::<Vec4>::new(c"vector4")
        .made_by(|| zero::<Vec4>())
        .fields(fields!(Vec4; c"x" => x, c"y" => y, c"z" => z, c"w" => w))
        .functions(functions! { Vec4;
            c"set" { |_v, x: f32, y: f32, z: f32, w: f32| Vec4::new(x, y, z, w); |_v, a: Vec4| a; }
            c"add" {
                |v, x: f32, y: f32, z: f32, w: f32| v.add(Vec4::new(x, y, z, w)); |v, a: Vec4| v.add(a); |v, s: f32| v.add_s(s);
                |_v, a: Vec4, b: Vec4| a.add(b); |_v, a: Vec4, s: f32| a.add_s(s);
            }
            c"sub" {
                |v, x: f32, y: f32, z: f32, w: f32| v.sub(Vec4::new(x, y, z, w)); |v, a: Vec4| v.sub(a); |v, s: f32| v.sub_s(s);
                |_v, a: Vec4, b: Vec4| a.sub(b); |_v, a: Vec4, s: f32| a.sub_s(s);
            }
            c"mul" {
                |v, x: f32, y: f32, z: f32, w: f32| v.mul_v(Vec4::new(x, y, z, w)); |v, a: Vec4| v.mul_v(a); |v, s: f32| v.mul(s);
                |_v, a: Vec4, b: Vec4| a.mul_v(b); |_v, a: Vec4, s: f32| a.mul(s);
            }
            c"div" {
                |v, x: f32, y: f32, z: f32, w: f32| v.div_v(Vec4::new(x, y, z, w)); |v, a: Vec4| v.div_v(a); |v, s: f32| v.div(s);
                |_v, a: Vec4, b: Vec4| a.div_v(b); |_v, a: Vec4, s: f32| a.div(s);
            }
            c"clamp" { |v, low: Vec4, high: Vec4| v.clamp(low, high); |v, a: Vec4| clamp_abs(*v, a); }
            c"similar" { => |v, a: Vec4, eps: f32| Number(v.similar(a, eps)); }
            c"magnitude" { => |v| v.magnitude(); }
            c"normalize" { |v| v.normalize(); }
            c"normalize_as_plane" { |v| v.normalize_as_plane(); }
            c"lerp" { |_v, a: Vec4, b: Vec4, t: f32| a.lerp(b, t); }
        })
        .register(l, None);
}

/// `to` may be one of its own sides: each part sees what the parts before have become.
unsafe fn cross_into(to: *mut Vec3, a: *const Vec3, b: *const Vec3) {
    (*to).x = (*a).y * (*b).z - (*a).z * (*b).y;
    (*to).y = (*a).z * (*b).x - (*a).x * (*b).z;
    (*to).z = (*a).x * (*b).y - (*a).y * (*b).x;
}

/// Two directions across `dir` and each other. Scripts may give the same vector twice, so the order of reading and writing counts, here and below.
fn basis(dir: *const Vec3, up: *mut Vec3, right: *mut Vec3) -> Nothing {
    unsafe {
        if (*dir).x.abs() >= (*dir).y.abs() {
            let by = 1.0 / ((*dir).x * (*dir).x + (*dir).z * (*dir).z).sqrt();
            (*up).x = -(*dir).z * by;
            (*up).y = 0.0;
            (*up).z = (*dir).x * by;
        } else {
            let by = 1.0 / ((*dir).y * (*dir).y + (*dir).z * (*dir).z).sqrt();
            (*up).x = 0.0;
            (*up).y = (*dir).z * by;
            (*up).z = -(*dir).y * by;
        }
        cross_into(right, up, dir);
    }
    Nothing
}

/// The same, with `up` as high as it goes, after making `dir` one long
fn basis_normalized(dir: *mut Vec3, up: *mut Vec3, right: *mut Vec3) -> Nothing {
    unsafe {
        *dir = (*dir).normalize();
        if ((*dir).y - 1.0).abs() < crate::math::EPS {
            *up = Vec3::new(0.0, 0.0, 1.0);
            let by = 1.0 / ((*dir).x * (*dir).x + (*dir).y * (*dir).y).sqrt();
            (*right).x = -(*dir).y * by;
            (*right).y = (*dir).x * by;
            (*right).z = 0.0;
            (*up).x = -(*dir).z * (*right).y;
            (*up).y = (*dir).z * (*right).x;
            (*up).z = (*dir).x * (*right).y - (*dir).y * (*right).x;
        } else {
            *up = Vec3::new(0.0, 1.0, 0.0);
            let by = 1.0 / ((*dir).x * (*dir).x + (*dir).z * (*dir).z).sqrt();
            (*right).x = (*dir).z * by;
            (*right).y = 0.0;
            (*right).z = -(*dir).x * by;
            (*up).x = (*dir).y * (*right).z;
            (*up).y = (*dir).z * (*right).x - (*dir).x * (*right).z;
            (*up).z = -(*dir).y * (*right).x;
        }
    }
    Nothing
}

/// `v` if `a` is too short to have a direction
fn normalized(v: Vec3, a: Vec3) -> Vec3 {
    if a.square_magnitude() > f32::MIN_POSITIVE {
        a.normalize()
    } else {
        v
    }
}

/// If it is one of its own sides, each part sees what the parts before have become. It was always like that.
fn crossproduct(mut v: Vec3, a: MaybeSelf<Vec3>, b: MaybeSelf<Vec3>) -> Vec3 {
    let cross = |v: Vec3| a.now(&v).cross(b.now(&v));
    v.x = cross(v).x;
    v.y = cross(v).y;
    v.z = cross(v).z;
    v
}

/// `z` was held by the last part of the borders, and `w` by a number that nobody had set.
fn clamp_abs(v: Vec4, a: Vec4) -> Vec4 {
    let by = |part: f32, border: f32| crate::math::scalar::clamp(part, -border.abs(), border.abs());
    Vec4::new(by(v.x, a.x), by(v.y, a.y), by(v.z, a.w), by(v.w, a.w))
}
