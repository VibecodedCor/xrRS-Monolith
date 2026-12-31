use super::scalar::is_valid;
use super::{Pick, Vec3, EPS_S, PI_MUL_4};
use core::array;

/// `Fsphere`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sphere {
    pub p: Vec3,
    pub r: f32,
}

/// What [`Sphere::intersect_points`] finds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SphereHits {
    pub result: Pick,
    /// How many of `at` count.
    pub quantity: i32,
    /// The distances. If the ray starts inside, only the one ahead.
    pub at: [f32; 2],
}

impl Sphere {
    /// `identity`
    pub const UNIT: Sphere = Sphere { p: Vec3::ZERO, r: 1.0 };

    #[inline(always)]
    pub const fn new(p: Vec3, r: f32) -> Sphere {
        Sphere { p, r }
    }

    /// `intersect(S, D, range, quantity, afT)`: does not look whether the hits are within `range`,
    /// which only helps the precision.
    #[inline]
    pub fn intersect_points(&self, start: Vec3, dir: Vec3, range: f32) -> SphereHits {
        let hits = |result, quantity, at| SphereHits { result, quantity, at };
        let none = hits(Pick::None, 0, [0.0; 2]);
        let diff = start.sub(self.p);
        let a = range * range;
        let b = diff.dot(dir) * range;
        let c = diff.square_magnitude() - self.r * self.r;
        let discr = b * b - a * c;
        if discr < 0.0 {
            none
        } else if discr > 0.0 {
            let root = discr.sqrt();
            let inv_a = 1.0 / a;
            let at = [range * (-b - root) * inv_a, range * (-b + root) * inv_a];
            if at[0] >= 0.0 {
                hits(Pick::OriginOutside, 2, at)
            } else if at[1] >= 0.0 {
                hits(Pick::OriginInside, 1, [at[1]; 2])
            } else {
                none
            }
        } else {
            let at = range * (-b / a);
            if at >= 0.0 {
                hits(Pick::OriginOutside, 1, [at, 0.0])
            } else {
                none
            }
        }
    }
    /// `intersect_full`: shortens `dist` to a hit that is closer. The result does not say whether
    /// that was so.
    #[inline]
    pub fn intersect_full(&self, start: Vec3, dir: Vec3, dist: &mut f32) -> Pick {
        let hits = self.intersect_points(start, dir, *dist);
        if hits.result != Pick::None && hits.at[0] < *dist {
            *dist = hits.at[0];
        }
        hits.result
    }
    /// `intersect(start, dir, dist)`: shortens `dist` if there is a hit that is closer.
    #[inline]
    pub fn intersect(&self, start: Vec3, dir: Vec3, dist: &mut f32) -> Pick {
        let hits = self.intersect_points(start, dir, *dist);
        if hits.result != Pick::None && hits.at[0] < *dist {
            *dist = hits.at[0];
            return hits.result;
        }
        Pick::None
    }
    /// `intersect2`: `range` becomes the first hit if that is less. It can be behind the start.
    #[inline]
    pub fn intersect2(&self, start: Vec3, dir: Vec3, range: &mut f32) -> Pick {
        let q = self.p.sub(start);
        let r2 = self.r * self.r;
        let c2 = q.square_magnitude();
        let v = q.dot(dir);
        let d = r2 - (c2 - v * v);
        if d > 0.0 {
            let at = v - d.sqrt();
            if at < *range {
                *range = at;
                return if c2 < r2 { Pick::OriginInside } else { Pick::OriginOutside };
            }
        }
        Pick::None
    }
    /// `intersect(S, D)`: whether the whole line hits it; behind the start counts.
    #[inline]
    pub fn intersect_line(&self, start: Vec3, dir: Vec3) -> bool {
        let q = self.p.sub(start);
        // The square of the square root, as in C++: it rounds.
        let c = q.magnitude();
        let v = q.dot(dir);
        self.r * self.r - (c * c - v * v) > 0.0
    }
    /// `intersect(S)`: touching does not count.
    #[inline]
    pub fn intersect_sphere(&self, s: &Sphere) -> bool {
        let sum = self.r + s.r;
        self.p.distance_to_sqr(s.p) < sum * sum
    }
    /// `contains(PT)`
    #[inline]
    pub fn contains(&self, p: Vec3) -> bool {
        self.p.distance_to_sqr(p) <= self.r * self.r + EPS_S
    }
    /// `contains(S)`: the whole sphere.
    #[inline]
    pub fn contains_sphere(&self, s: &Sphere) -> bool {
        let diff = self.r - s.r;
        if diff < 0.0 {
            return false;
        }
        self.p.distance_to_sqr(s.p) <= diff * diff
    }
    #[inline]
    pub fn volume(&self) -> f32 {
        (PI_MUL_4 / 3.0) * (self.r * self.r * self.r)
    }
    /// `_valid`
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.p.is_valid() && is_valid(self.r)
    }
    /// `Fsphere_compute`: the smallest sphere around some points. For no points the radius is NaN.
    pub fn around(points: &[Vec3]) -> Sphere {
        let mut ball = MiniBall::new(points);
        ball.pivot();
        Sphere { p: ball.basis.center(), r: ball.basis.sqr_r.sqrt() }
    }
}

/// `Miniball` in `_sphere.cpp`: Bernd Gärtner's method. The points are in a linked list, and those
/// that the sphere rests on are moved to its front.
struct MiniBall<'a> {
    points: &'a [Vec3],
    /// Before and after each point. The last entry is the end of the list, and is also before its
    /// start.
    prev: Vec<usize>,
    next: Vec<usize>,
    support_end: usize,
    basis: Basis,
}

/// The sphere through up to four points.
struct Basis {
    m: usize,
    q0: Vec3,
    z: [f32; 4],
    v: [Vec3; 4],
    c: [Vec3; 4],
    sqr_rs: [f32; 4],
    /// `current_c`, as a number in `c`
    current: usize,
    sqr_r: f32,
}

impl Basis {
    fn center(&self) -> Vec3 {
        self.c[self.current]
    }
    fn excess(&self, p: Vec3) -> f32 {
        -self.sqr_r + p.distance_to_sqr(self.center())
    }
    /// False if the point is too close to the span of the others.
    fn push(&mut self, p: Vec3) -> bool {
        let m = self.m;
        if m == 0 {
            self.q0 = p;
            self.c[0] = p;
            self.sqr_rs[0] = 0.0;
        } else {
            let from = p.sub(self.q0);
            // `a` first, from the vector as it is, and only then the subtraction.
            let a: [f32; 4] = array::from_fn(|i| self.v[i].dot(from) * (2.0 / self.z[i]));
            let v = (1..m).fold(from, |v, i| v.mad(self.v[i], -a[i]));
            self.v[m] = v;
            let z = v.square_magnitude() * 2.0;
            self.z[m] = z;
            if z < 1e-16 * self.sqr_r {
                return false;
            }
            let e = -self.sqr_rs[m - 1] + p.distance_to_sqr(self.c[m - 1]);
            let f = e / z;
            self.c[m] = self.c[m - 1].mad(v, f);
            self.sqr_rs[m] = self.sqr_rs[m - 1] + e * f / 2.0;
        }
        self.current = m;
        self.sqr_r = self.sqr_rs[m];
        self.m = m + 1;
        true
    }
}

impl<'a> MiniBall<'a> {
    fn new(points: &'a [Vec3]) -> Self {
        let n = points.len();
        let basis = Basis {
            m: 0,
            q0: Vec3::ZERO,
            z: [0.0; 4],
            v: [Vec3::ZERO; 4],
            c: [Vec3::ZERO; 4],
            sqr_rs: [0.0; 4],
            current: 0,
            sqr_r: -1.0,
        };
        MiniBall {
            points,
            prev: (0..=n).map(|i| if i == 0 { n } else { i - 1 }).collect(),
            next: (0..=n).map(|i| if i == n { 0 } else { i + 1 }).collect(),
            support_end: 0,
            basis,
        }
    }
    fn begin(&self) -> usize {
        self.next[self.points.len()]
    }
    /// `move_to_front`
    fn to_front(&mut self, j: usize) {
        if self.support_end == j {
            self.support_end = self.next[j];
        }
        let first = self.begin();
        if first == j {
            return;
        }
        let end = self.points.len();
        let (p, n) = (self.prev[j], self.next[j]);
        self.next[p] = n;
        self.prev[n] = p;
        self.next[end] = j;
        self.prev[j] = end;
        self.next[j] = first;
        self.prev[first] = j;
    }
    /// `mtf_mb`: the sphere around the points before `i`, with those of the basis on its surface.
    fn move_to_front(&mut self, i: usize) {
        self.support_end = self.begin();
        if self.basis.m == 4 {
            return;
        }
        let mut k = self.begin();
        while k != i {
            let j = k;
            k = self.next[k];
            if self.basis.excess(self.points[j]) > 0.0 && self.basis.push(self.points[j]) {
                self.move_to_front(j);
                self.basis.m -= 1;
                self.to_front(j);
            }
        }
    }
    /// `pivot_mb`: adds the farthest point until none is outside.
    fn pivot(&mut self) {
        let end = self.points.len();
        let mut t = self.next[self.begin()];
        self.move_to_front(t);
        let mut old = 0.0;
        loop {
            let (mut max, mut pivot) = (0.0, end);
            let mut k = t;
            while k != end {
                let e = self.basis.excess(self.points[k]);
                if e > max {
                    (max, pivot) = (e, k);
                }
                k = self.next[k];
            }
            if max > 0.0 {
                t = self.support_end;
                if t == pivot {
                    t = self.next[t];
                }
                old = self.basis.sqr_r;
                self.basis.push(self.points[pivot]);
                self.move_to_front(self.support_end);
                self.basis.m -= 1;
                self.to_front(pivot);
            }
            if !(max > 0.0 && self.basis.sqr_r > old) {
                break;
            }
        }
    }
}
