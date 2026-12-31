use super::{Op, Out};
use xr_rs::math::*;

fn eigen(mut a: Matrix33, o: &mut Out) {
    o.put(Matrix33::eigen(&mut a).map(|e| (e.vectors, e.values, e.rounds)));
    o.put(a)
}

pub const OPS: &[Op] = &[
    ("matrix constants", |i, o| {
        i.f();
        type M = Matrix;
        o.put([M::IDENTITY, M::MAP_XYZ, M::MAP_XZY, M::MAP_YXZ, M::MAP_YZX, M::MAP_ZXY, M::MAP_ZYX, M::MIRROR_X, M::MIRROR_Y, M::MIRROR_Z])
    }),
    ("matrix from axes", |i, o| o.put(Matrix::from_axes(i.v(), i.v(), i.v(), i.v()))),
    ("matrix rows", |i, o| { let a = i.m(); o.put((a.rows(), Matrix::from_rows(a.rows()))) }),
    ("matrix is identity", |i, o| {
        let n = i.u() as usize;
        let mut a = if n & 1 != 0 { [[0.0; 4]; 4] } else { Matrix::IDENTITY.rows() };
        if n & 2 != 0 { a[n >> 2 & 3][n >> 4 & 3] = -0.0 }
        if n & 64 != 0 { a[n >> 7 & 3][n >> 9 & 3] = 1.0 }
        let a = Matrix::from_rows(a);
        o.put((a.is_identity(), a.is_zero()))
    }),
    ("matrix from quat", |i, o| { let (q, v) = (i.q(), i.v()); o.put((Matrix::from_quat(q), Matrix::from_quat_pos(q, v))) }),
    ("matrix mul", |i, o| o.put(i.m().mul(&i.m()))),
    ("matrix mul 43", |i, o| o.put(i.m().mul_43(&i.m()))),
    ("matrix invert", |i, o| o.put(i.m().invert())),
    ("matrix try invert", |i, o| {
        let (mut a, n) = (i.m(), i.u());
        if n & 1 != 0 { a.k = a.i }
        if n & 2 != 0 { a.j = a.j.mul(1e-30) }
        o.put(a.try_invert())
    }),
    ("matrix transpose", |i, o| o.put(i.m().transpose())),
    ("matrix translate scale", |i, o| { let a = i.v(); o.put((Matrix::translate(a), Matrix::scale(a))) }),
    ("matrix rotate", |i, o| { let a = i.f(); o.put((Matrix::rotate_x(a), Matrix::rotate_y(a), Matrix::rotate_z(a))) }),
    ("matrix from dir norm", |i, o| o.put(Matrix::from_dir_norm(i.v(), i.v()))),
    ("matrix from axis angle", |i, o| o.put(Matrix::from_axis_angle(i.v(), i.f()))),
    ("matrix mul number", |i, o| { let (a, s) = (i.m(), i.f()); o.put((a.mul_s(s), a.div_s(s))) }),
    ("matrix projection", |i, o| {
        let (a, b, c, d) = (i.f(), i.f(), i.f(), i.f());
        o.put((Matrix::projection(a, b, c, d), Matrix::projection_hat(a, b, c, d), Matrix::projection_ortho(a, b, c, d)))
    }),
    ("matrix camera", |i, o| o.put(Matrix::camera(i.v(), i.v(), i.v()))),
    ("matrix camera dir", |i, o| o.put(Matrix::camera_dir(i.v(), i.v(), i.v()))),
    ("matrix inertion", |i, o| o.put(i.m().inertion(&i.m(), i.f()))),
    ("matrix transform tiny", |i, o| { let (m, v) = (i.m(), i.v()); o.put((m.transform_tiny(v), m.transform_tiny32(v), m.transform_tiny23(Vec2::new(v.x, v.y)))) }),
    ("matrix transform dir", |i, o| o.put(i.m().transform_dir(i.v()))),
    ("matrix transform", |i, o| { let (m, v, w) = (i.m(), i.v(), i.v4()); o.put((m.transform(v), m.transform_w(v), m.transform_4(w))) }),
    ("matrix from hpb", |i, o| { let a = i.v(); o.put((Matrix::from_hpb(a.x, a.y, a.z), Matrix::from_xyz(a), Matrix::from_xyzi(a))) }),
    ("matrix hpb", |i, o| {
        let (mut a, n) = (i.m(), i.u());
        if n % 5 == 0 { a.i.y = 0.0; a.j.y = 0.0 }
        o.put((a.hpb(), a.xyz(), a.xyzi()))
    }),
    ("matrix valid", |i, o| o.put(i.m().is_valid())),
    ("matrix33 set", |i, o| {
        let a = i.m();
        i.f();
        let v = i.v();
        o.put((Matrix33::from_matrix(&a), Matrix33::from_matrix_rapid(&a), Matrix33::from_matrix(&a).transpose(), Matrix33::IDENTITY, Matrix33::skew(v)))
    }),
    ("matrix33 transpose", |i, o| { let (a, n) = (i.m3(), i.u()); o.put((a.transpose(), a.rows(), a.axes()[n as usize % 3])) }),
    ("matrix33 mul", |i, o| { let (a, b, t) = (i.m3(), i.m3(), i.v()); o.put((a.mul(&b), a.tmul(&b), a.mul_mt(&b), a.mul_add(&b, t))) }),
    ("matrix33 inverse", |i, o| o.put(i.m3().quasi_inverse())),
    ("matrix33 column", |i, o| { let (a, b, c, d) = (i.m3(), i.m3(), i.u(), i.u()); o.put(a.with_column(c as usize % 3, &b, d as usize % 3)) }),
    ("matrix33 mul vec", |i, o| {
        let (a, v, w, s) = (i.m3(), i.v(), i.v(), i.f());
        o.put((a.mul_v(v), a.mul_v_add(v, w), a.mul_v_scale_add(s, v, w), a.tmul_v(v), a.tmul_v_add(v, w), a.tmul_v_sub(v, w), a.tmul_v_scale(s, v)))
    }),
    ("matrix33 eigen", |i, o| eigen(i.m3(), o)),
    ("matrix33 eigen small", |i, o| {
        let (d, a, s) = (i.v(), i.v(), i.f());
        let a = a.mul(s * 1e-4);
        eigen(Matrix33::from_rows([[d.x, a.x, a.y], [a.x, d.y, a.z], [a.y, a.z, d.z]]), o)
    }),
    ("matrix33 valid", |i, o| o.put(i.m3().is_valid())),
    ("quat make", |i, o| o.put((Quat::new(i.f(), i.f(), i.f(), i.f()), Quat::IDENTITY))),
    ("quat from matrix", |i, o| { let a = i.m(); i.f(); o.put(Quat::from_matrix(&a)) }),
    ("quat from any matrix", |i, o| o.put(Quat::from_matrix(&i.m()))),
    ("quat from diagonal", |i, o| {
        let (d, a) = (i.v(), i.v());
        let mut m = Matrix::scale(d);
        (m.i.y, m.i.z, m.j.z) = (a.x, a.y, a.z);
        o.put(Quat::from_matrix(&m))
    }),
    ("quat arithmetic", |i, o| { let (a, b) = (i.q(), i.q()); o.put((a.mul(b), a.add(b), a.sub(b))) }),
    ("quat length", |i, o| {
        let (mut a, n) = (i.q(), i.u());
        if n % 8 == 0 { a = Quat::new(a.w * 1e-6, a.x * 1e-6, a.y * 1e-6, a.z * 1e-6) }
        if n % 8 == 1 { a.w *= 1.0005 }
        o.put((a.square_magnitude(), a.is_unit(), a.normalize()))
    }),
    ("quat inverse", |i, o| { let a = i.q(); o.put((a.inverse(), a.inverse_with_w())) }),
    ("quat from ypr", |i, o| o.put(Quat::from_yaw_pitch_roll(i.f(), i.f(), i.f()))),
    ("quat axis angle", |i, o| { let (a, b, q) = (i.v(), i.f(), i.q()); o.put((Quat::from_axis_angle(a, b), q.axis_angle())) }),
    ("quat slerp", |i, o| o.put(i.q().slerp(i.q(), i.f()))),
    ("quat slerp near", |i, o| o.put(i.q().slerp(i.q(), i.f()))),
    ("quat similar", |i, o| {
        let (a, mut b, e, n) = (i.q(), i.q(), i.f(), i.u());
        if n & 1 != 0 { b = b.inverse_with_w() }
        o.put((a.similar(b, 0.0001), a.similar(b, e)))
    }),
    ("quat exp", |i, o| { let a = i.q(); o.put((a.exp(), a.is_valid())) }),
];
