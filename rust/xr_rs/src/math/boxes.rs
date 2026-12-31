use super::scalar::is_zero;
use super::matrix::WideRows;
use super::{Matrix, Pick, Vec2, Vec3, EPS, EPS_L, EPS_S};
use core::arch::x86_64::*;

/// `Fbox`: a box along the axes.
///
/// To shift it by `p` (`add`, `offset`, `sub`) use [`add`](Box3::add) and [`sub`](Box3::sub).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Box3 {
    pub min: Vec3,
    pub max: Vec3,
}

impl Box3 {
    /// `invalidate`: contains nothing, and grows to exactly what is merged into it.
    pub const EMPTY: Box3 = Box3 { min: Vec3::splat(f32::MAX), max: Vec3::splat(f32::MIN) };
    /// `identity`: from -0.5 to 0.5.
    pub const UNIT: Box3 = Box3 { min: Vec3::splat(-0.5), max: Vec3::splat(0.5) };

    #[inline(always)]
    pub const fn new(min: Vec3, max: Vec3) -> Box3 {
        Box3 { min, max }
    }
    /// `setb`
    #[inline(always)]
    pub fn from_center(center: Vec3, half_size: Vec3) -> Box3 {
        Box3 { min: center.sub(half_size), max: center.add(half_size) }
    }
    /// `is_valid`
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.max.x >= self.min.x && self.max.y >= self.min.y && self.max.z >= self.min.z
    }
    /// `shrink(v)`; for `shrink(s)` use `Vec3::splat(s)`.
    #[inline]
    pub fn shrink(&self, s: Vec3) -> Box3 {
        Box3 { min: self.min.add(s), max: self.max.sub(s) }
    }
    /// `grow(v)`; for `grow(s)` use `Vec3::splat(s)`.
    #[inline]
    pub fn grow(&self, s: Vec3) -> Box3 {
        Box3 { min: self.min.sub(s), max: self.max.add(s) }
    }
    /// `add`, `offset`: shifted by `p`.
    #[inline]
    pub fn add(&self, p: Vec3) -> Box3 {
        Box3 { min: self.min.add(p), max: self.max.add(p) }
    }
    /// Shifted by `-p`.
    #[inline]
    pub fn sub(&self, p: Vec3) -> Box3 {
        Box3 { min: self.min.sub(p), max: self.max.sub(p) }
    }
    /// The border belongs to it.
    #[inline(always)]
    pub fn contains(&self, p: Vec3) -> bool {
        let (a, b) = (self.min, self.max);
        p.x >= a.x && p.x <= b.x && p.y >= a.y && p.y <= b.y && p.z >= a.z && p.z <= b.z
    }
    /// `contains(b)`
    #[inline]
    pub fn contains_box(&self, b: &Box3) -> bool {
        self.contains(b.min) && self.contains(b.max)
    }
    #[inline]
    pub fn similar(&self, b: &Box3) -> bool {
        self.min.similar(b.min, EPS_L) && self.max.similar(b.max, EPS_L)
    }
    /// `modify(p)`: grown to include `p`.
    #[inline(always)]
    pub fn modify(&self, p: Vec3) -> Box3 {
        Box3 { min: self.min.min(p), max: self.max.max(p) }
    }
    /// Grown to include `b`.
    #[inline]
    pub fn merge(&self, b: &Box3) -> Box3 {
        self.modify(b.min).modify(b.max)
    }
    /// `merge(b1, b2)`, which starts from nothing. Differs from [`merge`](Box3::merge) if a box is
    /// inside out or has NaN in it.
    #[inline]
    pub fn merge_of(b1: &Box3, b2: &Box3) -> Box3 {
        Box3::EMPTY.merge(b1).merge(b2)
    }
    /// `xform(B, m)`: the box around the transformed box.
    #[inline]
    pub fn xform(&self, m: &Matrix) -> Box3 {
        self.xform_by(&WideRows::of(m))
    }
    #[inline(always)]
    pub(crate) fn xform_by(&self, m: &WideRows) -> Box3 {
        // SAFETY: SSE is always there.
        unsafe {
            let times = |a: __m128, by: f32| _mm_mul_ps(a, _mm_set1_ps(by));
            let start = m.point(self.min);
            let (mut min, mut max) = (start, start);
            // Adding -0 changes nothing, not even a -0.
            let (zero, nothing) = (_mm_setzero_ps(), _mm_set1_ps(-0.0));
            for by in [times(m.i, self.max.x - self.min.x), times(m.j, self.max.y - self.min.y), times(m.k, self.max.z - self.min.z)] {
                let less = _mm_cmplt_ps(by, zero);
                min = _mm_add_ps(min, _mm_or_ps(_mm_and_ps(less, by), _mm_andnot_ps(less, nothing)));
                max = _mm_add_ps(max, _mm_or_ps(_mm_andnot_ps(less, by), _mm_and_ps(less, nothing)));
            }
            let vec = |v: __m128| Vec3::new(_mm_cvtss_f32(v), _mm_cvtss_f32(_mm_shuffle_ps(v, v, 1)), _mm_cvtss_f32(_mm_movehl_ps(v, v)));
            Box3 { min: vec(min), max: vec(max) }
        }
    }
    /// `modify(src, M)`: grown to include the corners of `src`, transformed.
    pub fn modify_xform(&self, src: &Box3, m: &Matrix) -> Box3 {
        src.corners().iter().fold(*self, |b, &p| b.modify(m.transform_tiny(p)))
    }
    /// `getsize`
    #[inline]
    pub fn size(&self) -> Vec3 {
        self.max.sub(self.min)
    }
    /// `getradius(R)`
    #[inline]
    pub fn half_size(&self) -> Vec3 {
        self.size().mul(0.5)
    }
    /// `getradius()`: from the centre to a corner.
    #[inline]
    pub fn radius(&self) -> f32 {
        self.half_size().magnitude()
    }
    /// `getvolume`
    #[inline]
    pub fn volume(&self) -> f32 {
        let s = self.size();
        s.x * s.y * s.z
    }
    /// `getcenter`
    #[inline]
    pub fn center(&self) -> Vec3 {
        self.min.average(self.max)
    }
    /// `get_CD`: centre and half size. This centre is rounded differently from
    /// [`center`](Box3::center).
    #[inline]
    pub fn center_half_size(&self) -> (Vec3, Vec3) {
        let half = self.half_size();
        (self.min.add(half), half)
    }
    /// 0.1 makes it 20% larger, -0.1 makes it 20% smaller.
    #[inline]
    pub fn scale(&self, s: f32) -> Box3 {
        self.grow(self.size().mul(s))
    }
    /// `getsphere`: centre and radius of the sphere around it.
    #[inline]
    pub fn sphere(&self) -> (Vec3, f32) {
        let c = self.center();
        (c, c.distance_to(self.max))
    }
    /// `intersect`: touching counts.
    #[inline]
    pub fn intersect(&self, b: &Box3) -> bool {
        !(self.max.x < b.min.x
            || self.max.y < b.min.y
            || self.max.z < b.min.z
            || self.min.x > b.max.x
            || self.min.y > b.max.y
            || self.min.z > b.max.z)
    }
    /// `Pick`: whether the line hits the box. Hits behind `start` count too.
    pub fn pick(&self, start: Vec3, dir: Vec3) -> bool {
        let (lo, hi) = (self.min.sub(start), self.max.sub(start));
        // Where the line crosses the two sides across axis `a`, seen along the other two.
        [(0, 1, 2), (1, 0, 2), (2, 0, 1)].into_iter().any(|(a, b, c)| {
            !is_zero(dir.at(a), EPS_S)
                && [lo, hi].into_iter().any(|side| {
                    let alpha = side.at(a) / dir.at(a);
                    let (tb, tc) = (alpha * dir.at(b), alpha * dir.at(c));
                    tb >= lo.at(b) && tb <= hi.at(b) && tc >= lo.at(c) && tc <= hi.at(c)
                })
        })
    }
    /// `Pick2`: where the ray enters the box; `origin` itself if it is inside. C++ leaves some of
    /// the point's numbers changed when there is no hit.
    pub fn pick2(&self, origin: Vec3, dir: Vec3) -> (Pick, Vec3) {
        let (min, max): ([f32; 3], [f32; 3]) = (self.min.into(), self.max.into());
        pick2(min, max, origin.into(), dir.into()).map_or((Pick::None, Vec3::ZERO), |(inside, p)| {
            (if inside { Pick::OriginInside } else { Pick::OriginOutside }, p.into())
        })
    }
    /// `getpoint`: corner 0 to 7. Any other number gives zero.
    #[inline]
    pub fn corner(&self, index: usize) -> Vec3 {
        self.corners().get(index).copied().unwrap_or(Vec3::ZERO)
    }
    /// `getpoints`
    #[inline]
    pub fn corners(&self) -> [Vec3; 8] {
        let (a, b) = (self.min, self.max);
        [
            Vec3::new(a.x, a.y, a.z),
            Vec3::new(a.x, a.y, b.z),
            Vec3::new(b.x, a.y, b.z),
            Vec3::new(b.x, a.y, a.z),
            Vec3::new(a.x, b.y, a.z),
            Vec3::new(a.x, b.y, b.z),
            Vec3::new(b.x, b.y, b.z),
            Vec3::new(b.x, b.y, a.z),
        ]
    }
}

/// Whether the origin is inside, and the point.
#[inline(always)]
fn pick2<const N: usize>(min: [f32; N], max: [f32; N], origin: [f32; N], dir: [f32; N]) -> Option<(bool, [f32; N])> {
    let mut inside = true;
    let mut t = [-1.0f32; N];
    let mut point = origin;
    for i in 0..N {
        let side = if origin[i] < min[i] {
            min[i]
        } else if origin[i] > max[i] {
            max[i]
        } else {
            continue;
        };
        point[i] = side;
        inside = false;
        // Asked of the bits, so -0 and denormals count as a direction.
        if dir[i].to_bits() != 0 {
            t[i] = (side - origin[i]) / dir[i];
        }
    }
    if inside {
        return Some((true, origin));
    }
    let mut plane = 0;
    for i in 1..N {
        if t[i] > t[plane] {
            plane = i;
        }
    }
    if t[plane].is_sign_negative() {
        return None;
    }
    for i in (0..N).filter(|&i| i != plane) {
        point[i] = origin[i] + t[plane] * dir[i];
        if point[i] < min[i] || point[i] > max[i] {
            return None;
        }
    }
    Some((false, point))
}

/// `Fbox2`: a rectangle.
///
/// Not here: `identity`, which does not compile in C++, and `getpoint`, `getpoints`, which mix up
/// the corners and are not used.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Box2 {
    pub min: Vec2,
    pub max: Vec2,
}

impl Box2 {
    /// `invalidate`: contains nothing, and grows to exactly what is merged into it.
    pub const EMPTY: Box2 = Box2 { min: Vec2::new(f32::MAX, f32::MAX), max: Vec2::new(f32::MIN, f32::MIN) };

    #[inline(always)]
    pub const fn new(min: Vec2, max: Vec2) -> Box2 {
        Box2 { min, max }
    }
    #[inline]
    pub fn shrink(&self, s: Vec2) -> Box2 {
        Box2 { min: self.min.add(s), max: self.max.sub(s) }
    }
    #[inline]
    pub fn grow(&self, s: Vec2) -> Box2 {
        Box2 { min: self.min.sub(s), max: self.max.add(s) }
    }
    /// `add`, `offset`: shifted by `p`.
    #[inline]
    pub fn add(&self, p: Vec2) -> Box2 {
        Box2 { min: self.min.add(p), max: self.max.add(p) }
    }
    /// The border belongs to it.
    #[inline]
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
    /// `contains(b)`
    #[inline]
    pub fn contains_box(&self, b: &Box2) -> bool {
        self.contains(b.min) && self.contains(b.max)
    }
    #[inline]
    pub fn similar(&self, b: &Box2) -> bool {
        self.min.similar(b.min, EPS_L) && self.max.similar(b.max, EPS_L)
    }
    /// Grown to include `p`.
    #[inline]
    pub fn modify(&self, p: Vec2) -> Box2 {
        Box2 { min: self.min.min(p), max: self.max.max(p) }
    }
    /// Grown to include `b`.
    #[inline]
    pub fn merge(&self, b: &Box2) -> Box2 {
        self.modify(b.min).modify(b.max)
    }
    /// `merge(b1, b2)`, which starts from nothing.
    #[inline]
    pub fn merge_of(b1: &Box2, b2: &Box2) -> Box2 {
        Box2::EMPTY.merge(b1).merge(b2)
    }
    /// `getsize`
    #[inline]
    pub fn size(&self) -> Vec2 {
        self.max.sub(self.min)
    }
    /// `getradius(R)`
    #[inline]
    pub fn half_size(&self) -> Vec2 {
        self.size().mul(0.5)
    }
    /// `getradius()`
    #[inline]
    pub fn radius(&self) -> f32 {
        self.half_size().magnitude()
    }
    /// `getcenter`
    #[inline]
    pub fn center(&self) -> Vec2 {
        self.min.average(self.max)
    }
    /// `getsphere`: centre and radius of the circle around it.
    #[inline]
    pub fn sphere(&self) -> (Vec2, f32) {
        let c = self.center();
        (c, c.distance_to(self.max))
    }
    /// `intersect`: touching counts.
    #[inline]
    pub fn intersect(&self, b: &Box2) -> bool {
        !(self.max.x < b.min.x || self.max.y < b.min.y || self.min.x > b.max.x || self.min.y > b.max.y)
    }
    /// `sort`: min and max the right way round.
    #[inline]
    pub fn sort(&self) -> Box2 {
        let mut b = *self;
        if b.min.x > b.max.x {
            core::mem::swap(&mut b.min.x, &mut b.max.x);
        }
        if b.min.y > b.max.y {
            core::mem::swap(&mut b.min.y, &mut b.max.y);
        }
        b
    }
    /// `Pick`: whether the line hits the box. Hits behind `start` count too.
    pub fn pick(&self, start: Vec2, dir: Vec2) -> bool {
        self.crossed(start, dir, 0.0, |d| !is_zero(d, EPS_S))
    }
    /// `pick_exact`, which is the less exact one: allows for [`EPS`] at the border.
    pub fn pick_exact(&self, start: Vec2, dir: Vec2) -> bool {
        self.crossed(start, dir, EPS, |d| d != 0.0)
    }
    #[inline(always)]
    fn crossed(&self, start: Vec2, dir: Vec2, eps: f32, usable: impl Fn(f32) -> bool) -> bool {
        let (lo, hi) = (self.min.sub(start), self.max.sub(start));
        [(0, 1), (1, 0)].into_iter().any(|(a, b)| {
            usable(dir.at(a))
                && [lo, hi].into_iter().any(|side| {
                    let t = side.at(a) / dir.at(a) * dir.at(b);
                    t >= lo.at(b) - eps && t <= hi.at(b) + eps
                })
        })
    }
    /// `Pick2`: where the ray enters the box; `origin` itself if it is inside.
    pub fn pick2(&self, origin: Vec2, dir: Vec2) -> Option<Vec2> {
        let v = |v: Vec2| [v.x, v.y];
        pick2(v(self.min), v(self.max), v(origin), v(dir)).map(|(_, p)| p.into())
    }
}
