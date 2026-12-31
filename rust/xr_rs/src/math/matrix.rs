use core::arch::x86_64::*;
use super::scalar::is_valid;
use super::{crt, Quat, Vec2, Vec3, Vec4};

/// `Fmatrix`: four rows of four. A point is a row vector and is multiplied from the left, so
/// `i`, `j`, `k` are the images of the axes and `c` is the translation.
///
/// Not here: `hud_to_world` and the like, which belong to the render device.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    pub i: Vec3,
    /// `_14`
    pub iw: f32,
    pub j: Vec3,
    /// `_24`
    pub jw: f32,
    pub k: Vec3,
    /// `_34`
    pub kw: f32,
    pub c: Vec3,
    /// `_44`
    pub cw: f32,
}

/// `_11` to `_44`, or `m[row][column]`.
pub type Rows = [[f32; 4]; 4];

impl Default for Matrix {
    fn default() -> Self {
        Matrix::IDENTITY
    }
}

const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

/// The rows of a matrix, to calculate with a whole row at a time. The fourth number of a row, and of
/// what comes out, means nothing unless it says so.
#[derive(Clone, Copy)]
pub(crate) struct WideRows {
    pub i: __m128,
    pub j: __m128,
    pub k: __m128,
    pub c: __m128,
}
impl WideRows {
    #[inline(always)]
    pub fn of(m: &Matrix) -> WideRows {
        let m = (m as *const Matrix).cast::<f32>();
        // SAFETY: SSE is always there, and a matrix is sixteen numbers.
        unsafe { WideRows { i: _mm_loadu_ps(m), j: _mm_loadu_ps(m.add(4)), k: _mm_loadu_ps(m.add(8)), c: _mm_loadu_ps(m.add(12)) } }
    }
    /// [`Matrix::transform_tiny`]
    #[inline(always)]
    pub fn point(&self, v: Vec3) -> __m128 {
        // SAFETY: SSE is always there.
        unsafe {
            let (i, j, k) = (_mm_mul_ps(self.i, _mm_set1_ps(v.x)), _mm_mul_ps(self.j, _mm_set1_ps(v.y)), _mm_mul_ps(self.k, _mm_set1_ps(v.z)));
            _mm_add_ps(_mm_add_ps(_mm_add_ps(i, j), k), self.c)
        }
    }
    #[inline(always)]
    pub fn store(&self, m: &mut Matrix) {
        let m = (m as *mut Matrix).cast::<f32>();
        // SAFETY: as in `of`
        unsafe {
            _mm_storeu_ps(m, self.i);
            _mm_storeu_ps(m.add(4), self.j);
            _mm_storeu_ps(m.add(8), self.k);
            _mm_storeu_ps(m.add(12), self.c);
        }
    }
    /// The rows times the first three numbers of `v`, added up
    #[inline(always)]
    unsafe fn three(&self, v: __m128) -> __m128 {
        let i = _mm_mul_ps(self.i, _mm_shuffle_ps(v, v, 0x00));
        let j = _mm_mul_ps(self.j, _mm_shuffle_ps(v, v, 0x55));
        let k = _mm_mul_ps(self.k, _mm_shuffle_ps(v, v, 0xAA));
        _mm_add_ps(_mm_add_ps(i, j), k)
    }
    /// [`Matrix::mul`], with all four numbers of each row
    #[inline(always)]
    pub fn mul(&self, b: &WideRows) -> WideRows {
        // SAFETY: SSE is always there.
        let row = |v: __m128| unsafe { _mm_add_ps(self.three(v), _mm_mul_ps(self.c, _mm_shuffle_ps(v, v, 0xFF))) };
        WideRows { i: row(b.i), j: row(b.j), k: row(b.k), c: row(b.c) }
    }
    /// [`Matrix::mul_43`], whose fourth numbers are 0, 0, 0 and 1
    #[inline(always)]
    pub fn mul_43(&self, b: &WideRows) -> WideRows {
        // SAFETY: SSE is always there.
        unsafe {
            let first = _mm_castsi128_ps(_mm_setr_epi32(-1, -1, -1, 0));
            let row = |v: __m128| _mm_and_ps(self.three(v), first);
            let c = _mm_and_ps(_mm_add_ps(self.three(b.c), self.c), first);
            WideRows { i: row(b.i), j: row(b.j), k: row(b.k), c: _mm_or_ps(c, _mm_setr_ps(0.0, 0.0, 0.0, 1.0)) }
        }
    }
}

impl Matrix {
    /// `identity`, `Fidentity`
    pub const IDENTITY: Matrix = Matrix::from_axes(X, Y, Z, Vec3::ZERO);

    // `map...`: swap axes around.
    pub const MAP_XYZ: Matrix = Matrix::IDENTITY;
    pub const MAP_XZY: Matrix = Matrix::from_axes(X, Z, Y, Vec3::ZERO);
    pub const MAP_YXZ: Matrix = Matrix::from_axes(Y, X, Z, Vec3::ZERO);
    pub const MAP_YZX: Matrix = Matrix::from_axes(Y, Z, X, Vec3::ZERO);
    pub const MAP_ZXY: Matrix = Matrix::from_axes(Z, X, Y, Vec3::ZERO);
    pub const MAP_ZYX: Matrix = Matrix::from_axes(Z, Y, X, Vec3::ZERO);

    // `mirrorX` and so on. For `mirrorX_over` set `i.x` to -1, for `mirrorX_add` multiply it by -1.
    pub const MIRROR_X: Matrix = Matrix::scale(Vec3::new(-1.0, 1.0, 1.0));
    pub const MIRROR_Y: Matrix = Matrix::scale(Vec3::new(1.0, -1.0, 1.0));
    pub const MIRROR_Z: Matrix = Matrix::scale(Vec3::new(1.0, 1.0, -1.0));

    /// `set(R, N, D, C)`
    #[inline(always)]
    pub const fn from_axes(i: Vec3, j: Vec3, k: Vec3, c: Vec3) -> Matrix {
        Matrix { i, iw: 0.0, j, jw: 0.0, k, kw: 0.0, c, cw: 1.0 }
    }
    #[inline(always)]
    pub fn from_rows(m: Rows) -> Matrix {
        let v = |r: usize| Vec3::new(m[r][0], m[r][1], m[r][2]);
        Matrix { i: v(0), iw: m[0][3], j: v(1), jw: m[1][3], k: v(2), kw: m[2][3], c: v(3), cw: m[3][3] }
    }
    #[inline(always)]
    pub fn rows(&self) -> Rows {
        let r = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
        [r(self.i, self.iw), r(self.j, self.jw), r(self.k, self.kw), r(self.c, self.cw)]
    }

    /// `has_inited`, which is true if everything is zero.
    pub fn is_zero(&self) -> bool {
        self.rows() == [[0.0; 4]; 4]
    }
    /// `has_identity`
    pub fn is_identity(&self) -> bool {
        *self == Matrix::IDENTITY
    }

    /// `rotation(Q)`
    #[inline]
    pub fn from_quat(q: Quat) -> Matrix {
        Matrix::from_quat_pos(q, Vec3::ZERO)
    }
    /// `mk_xform`
    #[inline]
    pub fn from_quat_pos(q: Quat, pos: Vec3) -> Matrix {
        let (xx, yy, zz) = (q.x * q.x, q.y * q.y, q.z * q.z);
        let (xy, xz, yz) = (q.x * q.y, q.x * q.z, q.y * q.z);
        let (wx, wy, wz) = (q.w * q.x, q.w * q.y, q.w * q.z);
        Matrix::from_axes(
            Vec3::new(1.0 - 2.0 * (yy + zz), 2.0 * (xy - wz), 2.0 * (xz + wy)),
            Vec3::new(2.0 * (xy + wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz - wx)),
            Vec3::new(2.0 * (xz - wy), 2.0 * (yz + wx), 1.0 - 2.0 * (xx + yy)),
            pos,
        )
    }

    /// `mul(A, B)`, where self is A: first B, then A. With projection.
    ///
    /// `m.mulA_44(a)` is `m = a.mul(&m)`, `m.mulB_44(b)` is `m = m.mul(&b)`.
    #[inline]
    pub fn mul(&self, b: &Matrix) -> Matrix {
        let (a, b) = (self.rows(), b.rows());
        Matrix::from_rows(b.map(|b| {
            [0, 1, 2, 3].map(|c| a[0][c] * b[0] + a[1][c] * b[1] + a[2][c] * b[2] + a[3][c] * b[3])
        }))
    }
    /// `mul_43(A, B)`, where self is A: first B, then A. Without projection.
    ///
    /// `m.mulA_43(a)` is `m = a.mul_43(&m)`, `m.mulB_43(b)` is `m = m.mul_43(&b)`.
    #[inline]
    pub fn mul_43(&self, b: &Matrix) -> Matrix {
        Matrix::from_axes(
            self.transform_dir(b.i),
            self.transform_dir(b.j),
            self.transform_dir(b.k),
            self.transform_tiny(b.c),
        )
    }

    /// `invert`: for a matrix without projection.
    #[inline]
    pub fn invert(&self) -> Matrix {
        self.invert_with(1.0 / self.determinant())
    }
    /// `invert_b`: `None` if there is no inverse. C++ then leaves the result as it was.
    #[inline]
    pub fn try_invert(&self) -> Option<Matrix> {
        let det = self.determinant();
        if det.abs() <= f32::MIN_POSITIVE {
            return None;
        }
        Some(self.invert_with(1.0 / det))
    }
    /// `D3DXMatrixInverse`: with projection too. `None` if there is no inverse. It is made with twice the digits, so the last ones are
    /// not always those of D3DX, but the nearest.
    pub fn invert_all(&self) -> Option<Matrix> {
        let m = self.rows().map(|r| r.map(f64::from));
        // Of two rows, for each pair of columns
        let pairs = |a: [f64; 4], b: [f64; 4]| [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)].map(|(i, k)| a[i] * b[k] - a[k] * b[i]);
        let (s, c) = (pairs(m[0], m[1]), pairs(m[2], m[3]));
        let det = s[0] * c[5] - s[1] * c[4] + s[2] * c[3] + s[3] * c[2] - s[4] * c[1] + s[5] * c[0];
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        // The rows of the inverse, from the other half of the matrix for each column
        let part = |row: [f64; 4], p: [f64; 6]| {
            [
                row[1] * p[5] - row[2] * p[4] + row[3] * p[3],
                row[2] * p[2] - row[0] * p[5] - row[3] * p[1],
                row[0] * p[4] - row[1] * p[2] + row[3] * p[0],
                row[1] * p[1] - row[0] * p[3] - row[2] * p[0],
            ]
        };
        let (a, b, d, e) = (part(m[1], c), part(m[0], c), part(m[3], s), part(m[2], s));
        Some(Matrix::from_rows([0, 1, 2, 3].map(|i| [a[i] / det, -b[i] / det, d[i] / det, -e[i] / det].map(|v| v as f32))))
    }
    #[inline(always)]
    pub(crate) fn determinant(&self) -> f32 {
        let (i, j, k) = (self.i, self.j, self.k);
        i.x * (j.y * k.z - j.z * k.y) - i.y * (j.x * k.z - j.z * k.x) + i.z * (j.x * k.y - j.y * k.x)
    }
    #[inline(always)]
    fn invert_with(&self, f: f32) -> Matrix {
        let (a, b, c, t) = (self.i, self.j, self.k, self.c);
        let i = Vec3::new(
            f * (b.y * c.z - b.z * c.y),
            -f * (a.y * c.z - a.z * c.y),
            f * (a.y * b.z - a.z * b.y),
        );
        let j = Vec3::new(
            -f * (b.x * c.z - b.z * c.x),
            f * (a.x * c.z - a.z * c.x),
            -f * (a.x * b.z - a.z * b.x),
        );
        let k = Vec3::new(
            f * (b.x * c.y - b.y * c.x),
            -f * (a.x * c.y - a.y * c.x),
            f * (a.x * b.y - a.y * b.x),
        );
        let back = |i: f32, j: f32, k: f32| -(t.x * i + t.y * j + t.z * k);
        Matrix::from_axes(i, j, k, Vec3::new(back(i.x, j.x, k.x), back(i.y, j.y, k.y), back(i.z, j.z, k.z)))
    }

    #[inline]
    pub fn transpose(&self) -> Matrix {
        let m = self.rows();
        Matrix::from_rows([0, 1, 2, 3].map(|r| [m[0][r], m[1][r], m[2][r], m[3][r]]))
    }

    /// `translate`. For `translate_over` set `c`, for `translate_add` add to it.
    #[inline]
    pub const fn translate(c: Vec3) -> Matrix {
        Matrix::from_axes(X, Y, Z, c)
    }
    #[inline]
    pub const fn scale(v: Vec3) -> Matrix {
        Matrix::from_axes(
            Vec3::new(v.x, 0.0, 0.0),
            Vec3::new(0.0, v.y, 0.0),
            Vec3::new(0.0, 0.0, v.z),
            Vec3::ZERO,
        )
    }
    /// `rotateX`
    #[inline]
    pub fn rotate_x(angle: f32) -> Matrix {
        let (cos, sin) = (crt::cosf(angle), crt::sinf(angle));
        Matrix::from_axes(X, Vec3::new(0.0, cos, sin), Vec3::new(0.0, -sin, cos), Vec3::ZERO)
    }
    /// `rotateY`
    #[inline]
    pub fn rotate_y(angle: f32) -> Matrix {
        let (cos, sin) = (crt::cosf(angle), crt::sinf(angle));
        Matrix::from_axes(Vec3::new(cos, 0.0, -sin), Y, Vec3::new(sin, 0.0, cos), Vec3::ZERO)
    }
    /// `rotateZ`
    #[inline]
    pub fn rotate_z(angle: f32) -> Matrix {
        let (cos, sin) = (crt::cosf(angle), crt::sinf(angle));
        Matrix::from_axes(Vec3::new(cos, sin, 0.0), Vec3::new(-sin, cos, 0.0), Z, Vec3::ZERO)
    }
    /// `rotation(vdir, vnorm)`: forward and up.
    #[inline]
    pub fn from_dir_norm(dir: Vec3, norm: Vec3) -> Matrix {
        Matrix::from_axes(norm.cross(dir).normalize(), norm, dir, Vec3::ZERO)
    }
    /// `rotation(axis, Angle)`
    #[inline]
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Matrix {
        let (cos, sin) = (crt::cosf(angle), crt::sinf(angle));
        let Vec3 { x, y, z } = axis;
        Matrix::from_axes(
            Vec3::new(
                x * x + (1.0 - x * x) * cos,
                x * y * (1.0 - cos) + z * sin,
                x * z * (1.0 - cos) - y * sin,
            ),
            Vec3::new(
                x * y * (1.0 - cos) - z * sin,
                y * y + (1.0 - y * y) * cos,
                y * z * (1.0 - cos) + x * sin,
            ),
            Vec3::new(
                x * z * (1.0 - cos) + y * sin,
                y * z * (1.0 - cos) - x * sin,
                z * z + (1.0 - z * z) * cos,
            ),
            Vec3::ZERO,
        )
    }

    /// `mul(A, v)`: every number times `v`.
    #[inline]
    pub fn mul_s(&self, v: f32) -> Matrix {
        Matrix::from_rows(self.rows().map(|r| r.map(|x| x * v)))
    }
    /// `div(A, v)`: every number times `1 / v`.
    #[inline]
    pub fn div_s(&self, v: f32) -> Matrix {
        self.mul_s(1.0 / v)
    }

    /// `build_projection`
    pub fn projection(fov: f32, aspect: f32, near: f32, far: f32) -> Matrix {
        Matrix::projection_hat(crt::tanf(fov / 2.0), aspect, near, far)
    }
    /// `build_projection_HAT`: from the tangent of half the angle.
    pub fn projection_hat(hat: f32, aspect: f32, near: f32, far: f32) -> Matrix {
        let cot = 1.0 / hat;
        let q = far / (far - near);
        Matrix {
            i: Vec3::new(aspect * cot, 0.0, 0.0),
            iw: 0.0,
            j: Vec3::new(0.0, cot, 0.0),
            jw: 0.0,
            k: Vec3::new(0.0, 0.0, q),
            kw: 1.0,
            c: Vec3::new(0.0, 0.0, -q * near),
            cw: 0.0,
        }
    }
    /// `build_projection_ortho`
    pub fn projection_ortho(w: f32, h: f32, near: f32, far: f32) -> Matrix {
        let mut m = Matrix::scale(Vec3::new(2.0 / w, 2.0 / h, 1.0 / (far - near)));
        m.c.z = near / (near - far);
        m
    }
    /// `D3DXMatrixOrthoOffCenterLH`: a box with these sides: left, right, bottom, top, near, far
    pub fn projection_box([l, r, b, t, near, far]: [f32; 6]) -> Matrix {
        let mut m = Matrix::scale(Vec3::new(2.0 / (r - l), 2.0 / (t - b), 1.0 / (far - near)));
        m.c = Vec3::new((l + r) / (l - r), (t + b) / (b - t), near / (near - far));
        m
    }
    /// `build_camera`
    pub fn camera(from: Vec3, at: Vec3, world_up: Vec3) -> Matrix {
        Matrix::camera_dir(from, at.sub(from).normalize(), world_up)
    }
    /// `build_camera_dir`
    pub fn camera_dir(from: Vec3, view: Vec3, world_up: Vec3) -> Matrix {
        let up = view.mul(-world_up.dot(view)).add(world_up).normalize();
        let right = up.cross(view);
        Matrix::from_axes(
            Vec3::new(right.x, up.x, view.x),
            Vec3::new(right.y, up.y, view.y),
            Vec3::new(right.z, up.z, view.z),
            Vec3::new(-from.dot(right), -from.dot(up), -from.dot(view)),
        )
    }
    /// `v` of self and `1 - v` of `to`.
    pub fn inertion(&self, to: &Matrix, v: f32) -> Matrix {
        let iv = 1.0 - v;
        let (a, b) = (self.rows(), to.rows());
        Matrix::from_rows([0, 1, 2, 3].map(|r| [0, 1, 2, 3].map(|c| a[r][c] * v + b[r][c] * iv)))
    }

    /// `transform_tiny`: a point, without projection.
    #[inline(always)]
    pub fn transform_tiny(&self, v: Vec3) -> Vec3 {
        self.transform_dir(v).add(self.c)
    }
    /// `transform_tiny32`: only `x` and `y` of the result.
    #[inline(always)]
    pub fn transform_tiny32(&self, v: Vec3) -> Vec2 {
        let r = self.transform_tiny(v);
        Vec2::new(r.x, r.y)
    }
    /// `transform_tiny23`: a point with `z` 0.
    #[inline(always)]
    pub fn transform_tiny23(&self, v: Vec2) -> Vec3 {
        self.i.mul(v.x).add(self.j.mul(v.y)).add(self.c)
    }
    /// `transform_dir`: a direction; the translation does not matter.
    #[inline(always)]
    pub fn transform_dir(&self, v: Vec3) -> Vec3 {
        self.i.mul(v.x).add(self.j.mul(v.y)).add(self.k.mul(v.z))
    }
    /// `transform(Fvector4&, const Fvector&)`: a point, divided by `w`.
    #[inline]
    pub fn transform_w(&self, v: Vec3) -> Vec4 {
        let w = self.w_of(v);
        let r = self.transform_tiny(v).div(w);
        Vec4::new(r.x, r.y, r.z, w)
    }
    /// `transform(Fvector&, const Fvector&)`: a point, multiplied by `1 / w`.
    #[inline]
    pub fn transform(&self, v: Vec3) -> Vec3 {
        self.transform_tiny(v).mul(1.0 / self.w_of(v))
    }
    /// `transform(Fvector4&, const Fvector4&)`
    #[inline]
    pub fn transform_4(&self, v: Vec4) -> Vec4 {
        let r = self.transform_dir(Vec3::new(v.x, v.y, v.z)).add(self.c.mul(v.w));
        Vec4::new(r.x, r.y, r.z, v.x * self.iw + v.y * self.jw + v.z * self.kw + v.w * self.cw)
    }
    #[inline(always)]
    fn w_of(&self, v: Vec3) -> f32 {
        v.x * self.iw + v.y * self.jw + v.z * self.kw + self.cw
    }

    /// `setHPB`: heading, pitch, bank.
    pub fn from_hpb(h: f32, p: f32, b: f32) -> Matrix {
        let (sh, ch) = (crt::sinf(h), crt::cosf(h));
        let (sp, cp) = (crt::sinf(p), crt::cosf(p));
        let (sb, cb) = (crt::sinf(b), crt::cosf(b));
        let (cc, cs, sc, ss) = (ch * cb, ch * sb, sh * cb, sh * sb);
        Matrix::from_axes(
            Vec3::new(cc - sp * ss, -cp * sb, sp * cs + sc),
            Vec3::new(sp * sc + cs, cp * cb, ss - sp * cc),
            Vec3::new(-cp * sh, sp, cp * ch),
            Vec3::ZERO,
        )
    }
    /// `setXYZ`
    #[inline]
    pub fn from_xyz(v: Vec3) -> Matrix {
        Matrix::from_hpb(v.y, v.x, v.z)
    }
    /// `setXYZi`
    #[inline]
    pub fn from_xyzi(v: Vec3) -> Matrix {
        Matrix::from_hpb(-v.y, -v.x, -v.z)
    }
    /// `getHPB`: heading, pitch, bank.
    pub fn hpb(&self) -> (f32, f32, f32) {
        let (i, j, k) = (self.i, self.j, self.k);
        let cy = (j.y * j.y + i.y * i.y).sqrt();
        let p = -crt::atan2f(-k.y, cy);
        if cy > 16.0 * f32::EPSILON {
            (-crt::atan2f(k.x, k.z), p, -crt::atan2f(i.y, j.y))
        } else {
            (-crt::atan2f(-i.z, i.x), p, 0.0)
        }
    }
    /// `getXYZ`
    #[inline]
    pub fn xyz(&self) -> Vec3 {
        let (h, p, b) = self.hpb();
        Vec3::new(p, h, b)
    }
    /// `getXYZi`
    #[inline]
    pub fn xyzi(&self) -> Vec3 {
        self.xyz().mul(-1.0)
    }
    /// `_valid`
    pub fn is_valid(&self) -> bool {
        self.rows().iter().flatten().all(|&x| is_valid(x))
    }
}

// ---- C interface, declared where it is used --------------------------------------------------------

/// `D3DXMatrixInverse`. Without an inverse `out` stays as it is.
#[no_mangle]
pub extern "C" fn xr_rs_matrix_inverse(out: &mut Matrix, m: &Matrix) {
    if let Some(inverse) = m.invert_all() {
        *out = inverse;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_with_projection() {
        let mut random = 1u32;
        for _ in 0..2000 {
            let m = Matrix::from_rows([[0; 4]; 4].map(|r| {
                r.map(|_| {
                    random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (random >> 8) as f32 / 8_388_608.0 - 1.0
                })
            }));
            let Some(inverse) = m.invert_all() else { continue };
            let largest = inverse.rows().iter().flatten().fold(1.0f32, |a, v| a.max(v.abs()));
            for (r, row) in m.mul(&inverse).rows().iter().enumerate() {
                for (c, v) in row.iter().enumerate() {
                    assert!((v - (r == c) as u32 as f32).abs() < 1e-6 * largest * 4.0, "{v} {largest}");
                }
            }
        }
        assert!(Matrix::scale(Vec3::new(1.0, 0.0, 1.0)).invert_all().is_none());
    }
}
