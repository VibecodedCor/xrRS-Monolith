use super::{Matrix, Vec3};

/// `Fmatrix33`: three rows of three.
///
/// Its products come from another library than those of [`Matrix`] and work the usual way around:
/// `m.mul_v(v)` has the vector on the right.
///
/// Not here: `transform_dir`, which does not compile in C++.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix33 {
    pub i: Vec3,
    pub j: Vec3,
    pub k: Vec3,
}

/// `m[row][column]`
pub type Rows33 = [[f32; 3]; 3];

impl Default for Matrix33 {
    fn default() -> Self {
        Matrix33::IDENTITY
    }
}

/// What [`Matrix33::eigen`] finds.
#[derive(Clone, Copy, Debug)]
pub struct Eigen {
    /// The vectors, one in each column.
    pub vectors: Matrix33,
    /// `dout`: the values.
    pub values: Vec3,
    /// What `Meigen` returns: how many rounds it took.
    pub rounds: i32,
}

impl Matrix33 {
    pub const IDENTITY: Matrix33 =
        Matrix33 { i: Vec3::new(1.0, 0.0, 0.0), j: Vec3::new(0.0, 1.0, 0.0), k: Vec3::new(0.0, 0.0, 1.0) };

    #[inline(always)]
    pub fn from_rows(m: Rows33) -> Matrix33 {
        Matrix33 { i: m[0].into(), j: m[1].into(), k: m[2].into() }
    }
    #[inline(always)]
    pub fn rows(&self) -> Rows33 {
        [self.i.into(), self.j.into(), self.k.into()]
    }
    /// `row`
    #[inline(always)]
    pub fn axes(&self) -> [Vec3; 3] {
        [self.i, self.j, self.k]
    }
    /// `set(const Fmatrix&)`
    #[inline]
    pub fn from_matrix(a: &Matrix) -> Matrix33 {
        Matrix33 { i: a.i, j: a.j, k: a.k }
    }
    /// `set_rapid`: with Z turned around.
    #[inline]
    pub fn from_matrix_rapid(a: &Matrix) -> Matrix33 {
        Matrix33 {
            i: Vec3::new(a.i.x, a.i.y, -a.i.z),
            j: Vec3::new(a.j.x, a.j.y, -a.j.z),
            k: Vec3::new(-a.k.x, -a.k.y, a.k.z),
        }
    }
    #[inline]
    pub fn transpose(&self) -> Matrix33 {
        let (i, j, k) = (self.i, self.j, self.k);
        Matrix33 { i: Vec3::new(i.x, j.x, k.x), j: Vec3::new(i.y, j.y, k.y), k: Vec3::new(i.z, j.z, k.z) }
    }

    /// `MxM(M1, M2)`, where self is M1.
    #[inline]
    pub fn mul(&self, m2: &Matrix33) -> Matrix33 {
        self.mul_mt(&m2.transpose())
    }
    /// `MTxM(M1, M2)`: M1, which is self, is transposed.
    #[inline]
    pub fn tmul(&self, m2: &Matrix33) -> Matrix33 {
        self.transpose().mul(m2)
    }
    /// `MxMT(M1, M2)`: M2 is transposed.
    #[inline]
    pub fn mul_mt(&self, m2: &Matrix33) -> Matrix33 {
        let row = |r: Vec3| Vec3::new(r.dot(m2.i), r.dot(m2.j), r.dot(m2.k));
        Matrix33 { i: row(self.i), j: row(self.j), k: row(self.k) }
    }
    /// `MxMpV(M1, M2, T)`: `T` is added to every column of the product.
    #[inline]
    pub fn mul_add(&self, m2: &Matrix33, t: Vec3) -> Matrix33 {
        let m = self.mul(m2);
        Matrix33 { i: m.i.add_s(t.x), j: m.j.add_s(t.y), k: m.k.add_s(t.z) }
    }
    /// `Mqinverse`: the inverse times the determinant.
    pub fn quasi_inverse(&self) -> Matrix33 {
        let m = self.rows();
        Matrix33::from_rows([0, 1, 2].map(|i| {
            let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
            [0, 1, 2].map(|j| {
                let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
                m[j1][i1] * m[j2][i2] - m[j1][i2] * m[j2][i1]
            })
        }))
    }
    /// `McolcMcol(cr, M, c)`: self with column `cr` replaced by column `c` of `m`.
    pub fn with_column(&self, cr: usize, m: &Matrix33, c: usize) -> Matrix33 {
        let mut out = self.rows();
        for (out, m) in out.iter_mut().zip(m.rows()) {
            out[cr] = m[c];
        }
        Matrix33::from_rows(out)
    }
    /// `MskewV`: the matrix that does a cross product with `v`.
    #[inline]
    pub fn skew(v: Vec3) -> Matrix33 {
        Matrix33 { i: Vec3::new(0.0, -v.z, v.y), j: Vec3::new(v.z, 0.0, -v.x), k: Vec3::new(-v.y, v.x, 0.0) }
    }

    /// `MxV`
    #[inline]
    pub fn mul_v(&self, v: Vec3) -> Vec3 {
        Vec3::new(self.i.dot(v), self.j.dot(v), self.k.dot(v))
    }
    /// `MxVpV`
    #[inline]
    pub fn mul_v_add(&self, v1: Vec3, v2: Vec3) -> Vec3 {
        self.mul_v(v1).add(v2)
    }
    /// `sMxVpV`: `s1 * (M * v1) + v2`.
    #[inline]
    pub fn mul_v_scale_add(&self, s1: f32, v1: Vec3, v2: Vec3) -> Vec3 {
        self.mul_v(v1).mul(s1).add(v2)
    }
    /// `MTxV`: transposed.
    #[inline]
    pub fn tmul_v(&self, v: Vec3) -> Vec3 {
        self.i.mul(v.x).add(self.j.mul(v.y)).add(self.k.mul(v.z))
    }
    /// `MTxVpV`: transposed.
    #[inline]
    pub fn tmul_v_add(&self, v1: Vec3, v2: Vec3) -> Vec3 {
        self.tmul_v(v1).add(v2)
    }
    /// `MTxVmV`: transposed.
    #[inline]
    pub fn tmul_v_sub(&self, v1: Vec3, v2: Vec3) -> Vec3 {
        self.tmul_v(v1).sub(v2)
    }
    /// `sMTxV`: transposed.
    #[inline]
    pub fn tmul_v_scale(&self, s1: f32, v: Vec3) -> Vec3 {
        self.tmul_v(v).mul(s1)
    }

    /// `Meigen(dout, a)`: the eigenvectors and eigenvalues of the symmetric matrix `a`, by turning
    /// it until nothing is left beside the diagonal. `a` is used up.
    ///
    /// `None` after 50 rounds without a result. C++ then returns 50 and leaves the result as it
    /// was.
    pub fn eigen(a: &mut Matrix33) -> Option<Eigen> {
        let mut m = a.rows();
        let mut v = Matrix33::IDENTITY.rows();
        let mut b = [m[0][0], m[1][1], m[2][2]];
        let mut d = b;
        let mut found = None;
        for round in 0..50 {
            let sum = m[0][1].abs() + m[0][2].abs() + m[1][2].abs();
            if sum == 0.0 {
                found = Some(Eigen { vectors: Matrix33::from_rows(v), values: d.into(), rounds: round });
                break;
            }
            let threshold = if round < 3 { 0.2 * sum / (3.0 * 3.0) } else { 0.0 };
            let mut z = [0.0f32; 3];
            for (p, q) in [(0, 1), (0, 2), (1, 2)] {
                let g = 100.0 * m[p][q].abs();
                if round > 3 && d[p].abs() + g == d[p].abs() && d[q].abs() + g == d[q].abs() {
                    m[p][q] = 0.0;
                } else if m[p][q].abs() > threshold {
                    let h = d[q] - d[p];
                    let t = if h.abs() + g == h.abs() {
                        m[p][q] / h
                    } else {
                        let theta = 0.5 * h / m[p][q];
                        let t = 1.0 / (theta.abs() + (1.0 + theta * theta).sqrt());
                        if theta < 0.0 {
                            -t
                        } else {
                            t
                        }
                    };
                    let c = 1.0 / (1.0 + t * t).sqrt();
                    let s = t * c;
                    let tau = s / (1.0 + c);
                    let h = t * m[p][q];
                    z[p] -= h;
                    z[q] += h;
                    d[p] -= h;
                    d[q] += h;
                    m[p][q] = 0.0;
                    // `ROT`
                    let turn = |g: f32, h: f32| (g - s * (h + g * tau), h + s * (g - h * tau));
                    // The other two numbers above the diagonal.
                    let ((r0, c0), (r1, c1)) = match (p, q) {
                        (0, 1) => ((0, 2), (1, 2)),
                        (0, 2) => ((0, 1), (1, 2)),
                        _ => ((0, 1), (0, 2)),
                    };
                    (m[r0][c0], m[r1][c1]) = turn(m[r0][c0], m[r1][c1]);
                    for row in &mut v {
                        (row[p], row[q]) = turn(row[p], row[q]);
                    }
                }
            }
            for n in 0..3 {
                b[n] += z[n];
            }
            d = b;
        }
        *a = Matrix33::from_rows(m);
        found
    }
    /// `_valid`
    pub fn is_valid(&self) -> bool {
        self.i.is_valid() && self.j.is_valid() && self.k.is_valid()
    }
}
