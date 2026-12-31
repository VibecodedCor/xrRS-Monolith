//! Matrices of scripts, `matrix`, and turns, `quaternion`.
//!
//! An argument may be the matrix itself, and then the C++ read what it had written already. What came out stays the same: such functions
//! write part by part and look at their arguments anew each time. The rows of a matrix (`m.c`) are copies for scripts.

use super::bind::offer::{fields, known, overload, AnyObject, At, New, Nothing, Number, Out};
use super::bind::whole::Whole;
use super::lua::State;
use super::shapes::zero;
use crate::engine_device::spaces::{attached_space, hands_space, space_of};
use crate::math::{Matrix, Quat, Vec3};

known!(Matrix = "?$_matrix@M@", Quat = "?$_quaternion@M@");

type M = *mut Matrix;

/// `m[row][column]`
unsafe fn cell(m: *const Matrix, row: usize, column: usize) -> f32 {
    m.cast::<f32>().add(row * 4 + column).read()
}

unsafe fn set_cell(m: M, row: usize, column: usize, value: f32) {
    m.cast::<f32>().add(row * 4 + column).write(value);
}

unsafe fn mul(m: M, a: *const Matrix, b: *const Matrix) {
    if m.cast_const() != a && m.cast_const() != b {
        *m = (*a).mul(&*b);
        return;
    }
    for row in 0..4 {
        for column in 0..4 {
            let part = |i| cell(a, i, column) * cell(b, row, i);
            set_cell(m, row, column, part(0) + part(1) + part(2) + part(3));
        }
    }
}

unsafe fn mul_43(m: M, a: *const Matrix, b: *const Matrix) {
    if m.cast_const() != a && m.cast_const() != b {
        *m = (*a).mul_43(&*b);
        return;
    }
    for row in 0..4 {
        for column in 0..3 {
            let part = |i| cell(a, i, column) * cell(b, row, i);
            let sum = part(0) + part(1) + part(2);
            set_cell(m, row, column, if row == 3 { sum + cell(a, 3, column) } else { sum });
        }
        set_cell(m, row, 3, if row == 3 { 1.0 } else { 0.0 });
    }
}

/// The turn is turned back, and the place with it.
unsafe fn invert(m: M, a: *const Matrix, only_if_possible: bool) {
    let a = |row: usize, column: usize| cell(a, row - 1, column - 1);
    let d = a(1, 1) * (a(2, 2) * a(3, 3) - a(2, 3) * a(3, 2)) - a(1, 2) * (a(2, 1) * a(3, 3) - a(2, 3) * a(3, 1))
        + a(1, 3) * (a(2, 1) * a(3, 2) - a(2, 2) * a(3, 1));
    if only_if_possible && d.abs() <= f32::MIN_POSITIVE {
        return;
    }
    let d = 1.0 / d;
    set_cell(m, 0, 0, d * (a(2, 2) * a(3, 3) - a(2, 3) * a(3, 2)));
    set_cell(m, 0, 1, -d * (a(1, 2) * a(3, 3) - a(1, 3) * a(3, 2)));
    set_cell(m, 0, 2, d * (a(1, 2) * a(2, 3) - a(1, 3) * a(2, 2)));
    set_cell(m, 0, 3, 0.0);
    set_cell(m, 1, 0, -d * (a(2, 1) * a(3, 3) - a(2, 3) * a(3, 1)));
    set_cell(m, 1, 1, d * (a(1, 1) * a(3, 3) - a(1, 3) * a(3, 1)));
    set_cell(m, 1, 2, -d * (a(1, 1) * a(2, 3) - a(1, 3) * a(2, 1)));
    set_cell(m, 1, 3, 0.0);
    set_cell(m, 2, 0, d * (a(2, 1) * a(3, 2) - a(2, 2) * a(3, 1)));
    set_cell(m, 2, 1, -d * (a(1, 1) * a(3, 2) - a(1, 2) * a(3, 1)));
    set_cell(m, 2, 2, d * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)));
    set_cell(m, 2, 3, 0.0);
    for column in 0..3 {
        let place = a(4, 1) * cell(m, 0, column) + a(4, 2) * cell(m, 1, column) + a(4, 3) * cell(m, 2, column);
        set_cell(m, 3, column, -place);
    }
    set_cell(m, 3, 3, 1.0);
}

unsafe fn transpose(m: M, a: *const Matrix) {
    for row in 0..4 {
        for column in 0..4 {
            set_cell(m, row, column, cell(a, column, row));
        }
    }
}

/// `to` may be `v`: each part is written before the next is made.
unsafe fn transform(m: *const Matrix, to: Out<Vec3>, v: At<Vec3>, place: f32, factor: f32) {
    let part = |column| {
        let v = *v.0;
        let turned = v.x * cell(m, 0, column) + v.y * cell(m, 1, column) + v.z * cell(m, 2, column);
        // Nothing is added for a direction, not even a zero: it would make 0 of -0
        if place == 0.0 {
            turned
        } else {
            (turned + cell(m, 3, column)) * factor
        }
    };
    (*to.0).x = part(0);
    (*to.0).y = part(1);
    (*to.0).z = part(2);
}

unsafe fn projected(m: *const Matrix, to: Out<Vec3>, v: At<Vec3>) {
    let p = *v.0;
    let w = p.x * cell(m, 0, 3) + p.y * cell(m, 1, 3) + p.z * cell(m, 2, 3) + cell(m, 3, 3);
    transform(m, to, v, 1.0, 1.0 / w);
}

/// The same with a vector that takes the result itself, all of it at once
unsafe fn of_itself(v: Out<Vec3>, change: impl Fn(Out<Vec3>, At<Vec3>)) {
    let mut to = Vec3::new(0.0, 0.0, 0.0);
    change(Out(&mut to), At(v.0));
    *v.0 = to;
}

const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

fn from_axes(i: Vec3, j: Vec3, k: Vec3) -> Matrix {
    Matrix { i, j, k, ..Matrix::IDENTITY }
}

fn scaling(x: f32, y: f32, z: f32) -> Matrix {
    from_axes(Vec3::new(x, 0.0, 0.0), Vec3::new(0.0, y, 0.0), Vec3::new(0.0, 0.0, z))
}

/// If a side is the quaternion itself, each part sees what the parts before have become.
unsafe fn quat_mul(q: *mut Quat, a: *const Quat, b: *const Quat) {
    let made = || (*a).mul(*b);
    if q.cast_const() != a && q.cast_const() != b {
        *q = made();
        return;
    }
    (*q).w = made().w;
    (*q).x = made().x;
    (*q).y = made().y;
    (*q).z = made().z;
}

/// Where no axis is, all is 0.
unsafe fn axis_angle(q: *const Quat, axis: Out<Vec3>, angle: AnyObject<f32>) -> Number {
    let found = (*q).axis_angle();
    let (a, b) = found.unwrap_or((Vec3::ZERO, 0.0));
    *axis.0 = a;
    *angle.0 = b;
    Number(found.is_some())
}

/// The types are what C++ calls them.
pub unsafe fn register(l: *mut State) {
    type R = *const Matrix;
    Whole::<Matrix>::new(c"matrix")
        .made_by(|| zero::<Matrix>())
        .fields(fields!(Matrix; c"i" => i, c"_14_" => iw, c"j" => j, c"_24_" => jw, c"k" => k, c"_34_" => kw, c"c" => c, c"_44_" => cw))
        .functions(vec![
            (c"hud_to_world", vec![overload(|m: M| hands_space(false).matrix(&mut *m))]),
            (c"cam_to_world", vec![overload(|m: M| attached_space().matrix(&mut *m))]),
            (c"world_to_hud", vec![overload(|m: M| hands_space(true).matrix(&mut *m))]),
            (c"custom_to_world", vec![overload(|m: M, by: Out<Matrix>| {
                let by = *by.0;
                space_of(&by).matrix(&mut *m);
                Nothing
            })]),
            (
                c"set",
                vec![
                    overload(|m: M, a: At<Matrix>| *m = *a.0),
                    overload(|m: M, i: Vec3, j: Vec3, k: Vec3, c: Vec3| *m = Matrix { c, ..from_axes(i, j, k) }),
                ],
            ),
            (c"identity", vec![overload(|m: M| *m = Matrix::IDENTITY)]),
            (c"mk_xform", vec![overload(|m: M, q: Quat, place: Vec3| *m = Matrix::from_quat_pos(q, place))]),
            (c"build_camera_dir", vec![overload(|m: M, from: Vec3, view: Vec3, up: Vec3| *m = Matrix::camera_dir(from, view, up))]),
            (c"build_projection", vec![overload(|m: M, fov: f32, aspect: f32, near: f32, far: f32| *m = Matrix::projection(fov, aspect, near, far))]),
            (c"mulA_43", vec![overload(|m: M, a: At<Matrix>| mul_43(m, a.0, &{ *m }))]),
            (c"mulA_44", vec![overload(|m: M, a: At<Matrix>| mul(m, a.0, &{ *m }))]),
            (c"mulB_43", vec![overload(|m: M, b: At<Matrix>| mul_43(m, &{ *m }, b.0))]),
            (c"mulB_44", vec![overload(|m: M, b: At<Matrix>| mul(m, &{ *m }, b.0))]),
            (c"mul_43", vec![overload(|m: M, a: At<Matrix>, b: At<Matrix>| mul_43(m, a.0, b.0))]),
            (
                c"translate",
                vec![
                    overload(|m: M, x: f32, y: f32, z: f32| *m = Matrix { c: Vec3::new(x, y, z), ..Matrix::IDENTITY }),
                    overload(|m: M, c: Vec3| *m = Matrix { c, ..Matrix::IDENTITY }),
                ],
            ),
            (
                c"translate_add",
                vec![
                    overload(|m: M, x: f32, y: f32, z: f32| (*m).c = (*m).c.add(Vec3::new(x, y, z))),
                    overload(|m: M, v: Vec3| (*m).c = (*m).c.add(v)),
                ],
            ),
            (c"translate_over", vec![overload(|m: M, x: f32, y: f32, z: f32| (*m).c = Vec3::new(x, y, z)), overload(|m: M, v: Vec3| (*m).c = v)]),
            (c"transpose", vec![overload(|m: M| transpose(m, &{ *m })), overload(|m: M, a: At<Matrix>| transpose(m, a.0))]),
            (
                c"transform",
                vec![
                    overload(|m: R, to: Out<Vec3>, v: At<Vec3>| {
                        projected(m, to, v);
                        Nothing
                    }),
                    overload(|m: R, v: Out<Vec3>| {
                        of_itself(v, |to, v| projected(m, to, v));
                        Nothing
                    }),
                ],
            ),
            (
                c"transform_tiny",
                vec![
                    overload(|m: R, to: Out<Vec3>, v: At<Vec3>| {
                        transform(m, to, v, 1.0, 1.0);
                        Nothing
                    }),
                    overload(|m: R, v: Out<Vec3>| {
                        of_itself(v, |to, v| transform(m, to, v, 1.0, 1.0));
                        Nothing
                    }),
                ],
            ),
            (
                c"transform_dir",
                vec![
                    overload(|m: R, to: Out<Vec3>, v: At<Vec3>| {
                        transform(m, to, v, 0.0, 1.0);
                        Nothing
                    }),
                    overload(|m: R, v: Out<Vec3>| {
                        of_itself(v, |to, v| transform(m, to, v, 0.0, 1.0));
                        Nothing
                    }),
                ],
            ),
            (
                c"mul",
                vec![
                    overload(|m: M, a: At<Matrix>, b: At<Matrix>| mul(m, a.0, b.0)),
                    overload(|m: M, a: Matrix, by: f32| *m = a.mul_s(by)),
                    overload(|m: M, by: f32| *m = (*m).mul_s(by)),
                ],
            ),
            (c"invert", vec![overload(|m: M| invert(m, &{ *m }, false)), overload(|m: M, a: At<Matrix>| invert(m, a.0, false))]),
            (c"invert_b", vec![overload(|m: M, a: At<Matrix>| invert(m, a.0, true))]),
            (c"div", vec![overload(|m: M, a: Matrix, by: f32| *m = a.div_s(by)), overload(|m: M, by: f32| *m = (*m).div_s(by))]),
            (c"scale", vec![overload(|m: M, x: f32, y: f32, z: f32| *m = scaling(x, y, z)), overload(|m: M, v: Vec3| *m = scaling(v.x, v.y, v.z))]),
            (
                c"setHPB",
                vec![
                    overload(|m: M, h: f32, p: f32, b: f32| *m = Matrix::from_hpb(h, p, b)),
                    overload(|m: M, v: Vec3| *m = Matrix::from_hpb(v.x, v.y, v.z)),
                ],
            ),
            (
                c"setXYZ",
                vec![
                    overload(|m: M, x: f32, y: f32, z: f32| *m = Matrix::from_xyz(Vec3::new(x, y, z))),
                    overload(|m: M, v: Vec3| *m = Matrix::from_xyz(v)),
                ],
            ),
            (
                c"setXYZi",
                vec![
                    overload(|m: M, x: f32, y: f32, z: f32| *m = Matrix::from_xyzi(Vec3::new(x, y, z))),
                    overload(|m: M, v: Vec3| *m = Matrix::from_xyzi(v)),
                ],
            ),
            (c"rotateX", vec![overload(|m: M, angle: f32| *m = Matrix::rotate_x(angle))]),
            (c"rotateY", vec![overload(|m: M, angle: f32| *m = Matrix::rotate_y(angle))]),
            (c"rotateZ", vec![overload(|m: M, angle: f32| *m = Matrix::rotate_z(angle))]),
            (c"mapXYZ", vec![overload(|m: M| *m = Matrix::IDENTITY)]),
            (c"mapXZY", vec![overload(|m: M| *m = from_axes(X, Z, Y))]),
            (c"mapYXZ", vec![overload(|m: M| *m = from_axes(Y, X, Z))]),
            (c"mapYZX", vec![overload(|m: M| *m = from_axes(Y, Z, X))]),
            (c"mapZXY", vec![overload(|m: M| *m = from_axes(Z, X, Y))]),
            (c"mapZYX", vec![overload(|m: M| *m = from_axes(Z, Y, X))]),
            (c"mirrorX_over", vec![overload(|m: M| (*m).i.x = -1.0)]),
            (c"mirrorX_add", vec![overload(|m: M| (*m).i.x *= -1.0)]),
            (c"mirrorY", vec![overload(|m: M| *m = scaling(1.0, -1.0, 1.0))]),
            (c"mirrorY_over", vec![overload(|m: M| (*m).j.y = -1.0)]),
            (c"mirrorY_add", vec![overload(|m: M| (*m).j.y *= -1.0)]),
            (c"mirrorZ", vec![overload(|m: M| *m = scaling(1.0, 1.0, -1.0))]),
            (c"mirrorZ_over", vec![overload(|m: M| (*m).k.z = -1.0)]),
            (c"mirrorZ_add", vec![overload(|m: M| (*m).k.z *= -1.0)]),
            (
                c"getHPB",
                vec![overload(|m: M| {
                    let (h, p, b) = (*m).hpb();
                    New(Vec3::new(h, p, b))
                })],
            ),
        ])
        .register(l, None);
    type Q = *mut Quat;
    Whole::<Quat>::new(c"quaternion")
        .made_by(|| zero::<Quat>())
        .fields(fields!(Quat; c"w" => w, c"x" => x, c"y" => y, c"z" => z))
        .functions(vec![
            // C++ writes the angle into an object, whatever that is, since scripts have no numbers that it could change
            (c"get_axis_angle", vec![overload(|q: Q, axis: Out<Vec3>, angle: AnyObject<f32>| axis_angle(q, axis, angle))]),
            (c"set", vec![overload(|q: Q, w: f32, x: f32, y: f32, z: f32| *q = Quat::new(w, x, y, z)), overload(|q: Q, a: Quat| *q = a)]),
            (c"set_from_mat", vec![overload(|q: Q, m: Matrix| *q = Quat::from_matrix(&m).unwrap_or(*q))]),
            (c"add", vec![overload(|q: Q, a: Quat| *q = (*q).add(a)), overload(|q: Q, a: Quat, b: Quat| *q = a.add(b))]),
            (c"sub", vec![overload(|q: Q, a: Quat| *q = (*q).sub(a)), overload(|q: Q, a: Quat, b: Quat| *q = a.sub(b))]),
            (c"mul", vec![overload(|q: Q, a: At<Quat>, b: At<Quat>| quat_mul(q, a.0, b.0))]),
            (
                c"is_valid",
                vec![
                    // "No square is below zero" is all that it asks, so also what is no number is valid
                    overload(|_q: Q| Number(true)),
                ],
            ),
            (c"is_unit", vec![overload(|q: Q| Number((*q).is_unit()))]),
            (c"magnitude", vec![overload(|q: Q| (*q).square_magnitude())]),
            (c"normalize", vec![overload(|q: Q| *q = (*q).normalize())]),
            (c"identity", vec![overload(|q: Q| *q = Quat::IDENTITY)]),
            (c"inverse", vec![overload(|q: Q| *q = (*q).inverse()), overload(|q: Q, a: Quat| *q = a.inverse())]),
            (c"inverse_with_w", vec![overload(|q: Q| *q = (*q).inverse_with_w()), overload(|q: Q, a: Quat| *q = a.inverse_with_w())]),
            (
                c"rotation_yaw_pitch_roll",
                vec![
                    overload(|q: Q, x: f32, y: f32, z: f32| *q = Quat::from_yaw_pitch_roll(x, y, z)),
                    overload(|q: Q, v: Vec3| *q = Quat::from_yaw_pitch_roll(v.x, v.y, v.z)),
                ],
            ),
            (c"rotation", vec![overload(|q: Q, axis: Vec3, angle: f32| *q = Quat::from_axis_angle(axis, angle))]),
            (c"slerp", vec![overload(|q: Q, a: Quat, b: Quat, t: f32| *q = a.slerp(b, t))]),
            (c"exp", vec![overload(|q: Q, a: Quat| *q = a.exp())]),
            (c"cmp", vec![overload(|q: Q, a: Quat, tolerance: f32| Number((*q).similar(a, tolerance)))]),
        ])
        .register(l, None);
}
