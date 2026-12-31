use super::scalar::{max, min};
use super::{Box3, Matrix, Matrix33, Plane, Vec3, EPS, EPS_S};

/// `Fobb`: a box that can be turned.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Obb {
    /// `m_rotate`: the axes.
    pub rotate: Matrix33,
    /// `m_translate`: the centre.
    pub translate: Vec3,
    /// `m_halfsize`
    pub halfsize: Vec3,
}

/// `clip`: cuts the part of a line from `t[0]` to `t[1]` at a plane. False if nothing is left.
#[inline(always)]
fn clip(denom: f32, numer: f32, t: &mut [f32; 2]) -> bool {
    if denom > 0.0 {
        if numer > denom * t[1] {
            return false;
        }
        if numer > denom * t[0] {
            t[0] = numer / denom;
        }
        true
    } else if denom < 0.0 {
        if numer > denom * t[0] {
            return false;
        }
        if numer > denom * t[1] {
            t[1] = numer / denom;
        }
        true
    } else {
        numer <= 0.0
    }
}

impl Obb {
    /// `invalidate`: no size.
    pub const ZERO: Obb = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::ZERO, halfsize: Vec3::ZERO };
    /// `identity`
    pub const UNIT: Obb = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::ZERO, halfsize: Vec3::splat(0.5) };

    /// `xform_get`
    #[inline]
    pub fn xform(&self) -> Matrix {
        Matrix::from_axes(self.rotate.i, self.rotate.j, self.rotate.k, self.translate)
    }
    /// `xform_set`
    #[inline]
    pub fn with_xform(&self, m: &Matrix) -> Obb {
        Obb { rotate: Matrix33::from_matrix(m), translate: m.c, halfsize: self.halfsize }
    }
    /// `MagicBox3::intersects`: do the two overlap? They do not if there is an axis on which they are apart.
    pub fn overlaps(&self, other: &Obb) -> bool {
        let axes = |of: &Obb| [of.rotate.i, of.rotate.j, of.rotate.k];
        let half = |of: &Obb| [of.halfsize.x, of.halfsize.y, of.halfsize.z];
        let ((one, a), (two, b)) = ((axes(self), half(self)), (axes(other), half(other)));
        let way = other.translate - self.translate;
        let turn = one.map(|i| two.map(|j| i.dot(j)));
        let size = turn.map(|row| row.map(f32::abs));
        let along = one.map(|i| i.dot(way));
        let next = |i: usize| ((i + 1) % 3, (i + 2) % 3);

        for i in 0..3 {
            if along[i].abs() > a[i] + (b[0] * size[i][0] + b[1] * size[i][1] + b[2] * size[i][2]) {
                return false;
            }
        }
        for j in 0..3 {
            if two[j].dot(way).abs() > a[0] * size[0][j] + a[1] * size[1][j] + a[2] * size[2][j] + b[j] {
                return false;
            }
        }
        for i in 0..3 {
            for j in 0..3 {
                let ((i1, i2), (j1, j2)) = (next(i), next(j));
                let apart = (along[i2] * turn[i1][j] - along[i1] * turn[i2][j]).abs();
                if apart > (a[i1] * size[i2][j] + a[i2] * size[i1][j]) + (b[j1] * size[i][j2] + b[j2] * size[i][j1]) {
                    return false;
                }
            }
        }
        true
    }
    /// `xform_full`: with the size in it.
    #[inline]
    pub fn xform_full(&self) -> Matrix {
        self.xform().mul_43(&Matrix::scale(self.halfsize))
    }
    /// `transform(src, M)`
    #[inline]
    pub fn transform(&self, m: &Matrix) -> Obb {
        self.with_xform(&m.mul_43(&self.xform()))
    }

    /// A direction in the box's own coordinates.
    #[inline(always)]
    fn local(&self, v: Vec3) -> Vec3 {
        Vec3::new(v.dot(self.rotate.i), v.dot(self.rotate.j), v.dot(self.rotate.k))
    }
    /// A point in the box's own coordinates, back in the world.
    #[inline(always)]
    fn world(&self, p: Vec3) -> Vec3 {
        self.translate.mad(self.rotate.i, p.x).mad(self.rotate.j, p.y).mad(self.rotate.k, p.z)
    }

    /// `intersect(start, dir, dist)`: whether the ray hits the box before `dist`, which then
    /// becomes the distance of the hit: where the ray enters the box, or where it leaves it if it
    /// starts inside.
    pub fn intersect_ray(&self, start: Vec3, dir: Vec3, dist: &mut f32) -> bool {
        let start = self.local(start.sub(self.translate));
        let dir = self.local(dir);
        let half = self.halfsize;
        let whole = [0.0, f32::MAX];
        let mut t = whole;
        let hit = clip(dir.x, -start.x - half.x, &mut t)
            && clip(-dir.x, start.x - half.x, &mut t)
            && clip(dir.y, -start.y - half.y, &mut t)
            && clip(-dir.y, start.y - half.y, &mut t)
            && clip(dir.z, -start.z - half.z, &mut t)
            && clip(-dir.z, start.z - half.z, &mut t);
        if !hit || t == whole {
            return false;
        }
        let mut closer = |t: f32| {
            let yes = t < *dist;
            if yes {
                *dist = t;
            }
            yes
        };
        let enters = t[0] > 0.0 && closer(t[0]);
        closer(t[1]) || enters
    }
    #[inline]
    pub fn contains(&self, point: Vec3) -> bool {
        let p = self.local(point.sub(self.translate));
        let h = self.halfsize;
        p.x >= -h.x && p.x <= h.x && p.y >= -h.y && p.y <= h.y && p.z >= -h.z && p.z <= h.z
    }

    /// `intersectAABB(aabb)`
    #[inline]
    pub fn hits_aabb(&self, aabb: &Box3) -> bool {
        let (center, extents) = aabb.center_half_size();
        self.hits_box(center, extents)
    }
    /// `intersectAABB(center, extents)`: looks along the axes of the boxes only, so a near miss can
    /// count as a hit.
    pub fn hits_box(&self, center: Vec3, extents: Vec3) -> bool {
        let diff = self.translate.sub(center);
        let r = self.rotate.axes();
        let half = self.halfsize;
        let abs = r.map(Vec3::abs);

        for i in 0..3 {
            let radius = half.x * abs[0].at(i) + half.y * abs[1].at(i) + half.z * abs[2].at(i);
            if diff.at(i).abs() > extents.at(i) + radius {
                return false;
            }
        }
        for i in 0..3 {
            let radius = extents.dot(abs[i]);
            if diff.dot(r[i]).abs() > half.at(i) + radius {
                return false;
            }
        }
        true
    }
    /// `intersectTri(verts, bClass3)`: without `full` (the axes across one edge of each) a near
    /// miss can count as a hit.
    pub fn hits_tri(&self, p: [Vec3; 3], full: bool) -> bool {
        const TINY: f32 = 0.0001;
        let r = self.rotate.axes();
        let mut axes = [Vec3::ZERO; 13];
        axes[..3].copy_from_slice(&r);
        let mut count = 3;
        let mut add = |axis: Vec3| {
            if axis.square_magnitude() > TINY && count < 13 {
                axes[count] = axis.normalize();
                count += 1;
            }
        };

        let edge1 = p[1].sub(p[0]);
        let edge2 = p[2].sub(p[0]);
        add(edge1.cross(edge2));
        if full {
            for edge in [edge1, p[2].sub(p[1]), p[0].sub(p[2])] {
                for row in r {
                    add(row.cross(edge));
                }
            }
        }

        for &axis in &axes[..count] {
            if axis.square_magnitude() < TINY {
                continue;
            }
            let (p0, p1, p2) = (p[0].dot(axis), p[1].dot(axis), p[2].dot(axis));
            let min_tri = min(p0, min(p1, p2));
            let max_tri = max(p0, max(p1, p2));
            let proj = self.translate.dot(axis);
            let half = self.halfsize.x * r[0].dot(axis).abs()
                + self.halfsize.y * r[1].dot(axis).abs()
                + self.halfsize.z * r[2].dot(axis).abs();
            if max_tri < proj - half - TINY || min_tri > proj + half + TINY {
                return false;
            }
        }
        true
    }

    /// `ClampPointOBB`: moves a point outside of the box onto it.
    pub fn clamp_point(&self, point: Vec3) -> Vec3 {
        let mut p: [f32; 3] = self.local(point.sub(self.translate)).into();
        let h: [f32; 3] = self.halfsize.into();
        let outside = (0..3).filter(|&i| p[i] < -h[i] || p[i] > h[i]).count();
        match outside {
            0 => return point,
            3 => {
                for i in 0..3 {
                    p[i] = if p[i] > 0.0 { h[i] } else { -h[i] };
                }
            }
            _ => {
                if outside == 2 {
                    // Onto the closest side first.
                    let (mut face, mut closest) = (0, (p[0] + h[0]).abs());
                    for i in 1..6 {
                        let (axis, side) = (i / 2, h[i / 2]);
                        let dist = if i % 2 == 0 { p[axis] + side } else { p[axis] - side }.abs();
                        if dist < closest {
                            (face, closest) = (i, dist);
                        }
                    }
                    let axis = face / 2;
                    p[axis] = if face % 2 == 0 { -h[axis] } else { h[axis] };
                }
                for i in 0..3 {
                    p[i] = max(-h[i], min(p[i], h[i]));
                }
            }
        }
        self.world(p.into())
    }
    /// `FindContactsClipping`: calls `contact` with the corners of the part of a triangle that is
    /// in the box.
    pub fn find_contacts(&self, tri: [Vec3; 3], mut contact: impl FnMut(Vec3)) {
        const MAX: usize = 12;
        let mut polygon = [Vec3::ZERO; MAX];
        for (to, p) in polygon.iter_mut().zip(tri) {
            *to = self.local(p.sub(self.translate));
        }
        let mut count = 3;
        let h = self.halfsize;
        let planes = [
            Plane::new(Vec3::new(-1.0, 0.0, 0.0), h.x),
            Plane::new(Vec3::new(1.0, 0.0, 0.0), h.x),
            Plane::new(Vec3::new(0.0, -1.0, 0.0), h.y),
            Plane::new(Vec3::new(0.0, 1.0, 0.0), h.y),
            Plane::new(Vec3::new(0.0, 0.0, -1.0), h.z),
            Plane::new(Vec3::new(0.0, 0.0, 1.0), h.z),
        ];
        for plane in &planes {
            if count < 3 {
                return;
            }
            let mut clipped = [Vec3::ZERO; MAX];
            let mut n = 0;
            for j in 0..count {
                let (a, b) = (polygon[j], polygon[(j + 1) % count]);
                let da = plane.classify(a);
                let db = da * plane.classify(b);
                if da >= -EPS && n < MAX {
                    clipped[n] = a;
                    n += 1;
                }
                if db < 0.0 {
                    let ab = b.sub(a);
                    let denom = plane.n.dot(ab);
                    if denom.abs() > EPS && n < MAX {
                        clipped[n] = a.mad(ab, max(0.0, min(1.0, -da / denom)));
                        n += 1;
                    }
                }
            }
            (polygon, count) = (clipped, n);
        }
        if count >= 3 {
            polygon[..count].iter().for_each(|&p| contact(self.world(p)));
        }
    }
    /// `intersect(B)`: whether two boxes overlap.
    pub fn hits_obb(&self, other: &Obb) -> bool {
        let (a_axis, b_axis) = (self.rotate.axes(), other.rotate.axes());
        let between = other.translate.sub(self.translate);
        let reach = self.halfsize.magnitude() + other.halfsize.magnitude();
        if between.square_magnitude() > reach * reach {
            return false;
        }
        let a: [f32; 3] = self.halfsize.into();
        let b: [f32; 3] = other.halfsize.into();
        let t = a_axis.map(|axis| between.dot(axis));
        let r = a_axis.map(|a| b_axis.map(|b| a.dot(b)));
        let abs = r.map(|row| row.map(|x| x.abs() + EPS_S));

        for i in 0..3 {
            let rb = b[0] * abs[i][0] + b[1] * abs[i][1] + b[2] * abs[i][2];
            if t[i].abs() > a[i] + rb {
                return false;
            }
        }
        for j in 0..3 {
            let ra = a[0] * abs[0][j] + a[1] * abs[1][j] + a[2] * abs[2][j];
            if (t[0] * r[0][j] + t[1] * r[1][j] + t[2] * r[2][j]).abs() > ra + b[j] {
                return false;
            }
        }
        // Across one axis of each. `i0 < i1` and `j0 < j1` are the other two axes.
        for (i, i0, i1) in [(0, 1, 2), (1, 0, 2), (2, 0, 1)] {
            for (j, j0, j1) in [(0, 1, 2), (1, 0, 2), (2, 0, 1)] {
                let ra = a[i0] * abs[i1][j] + a[i1] * abs[i0][j];
                let rb = b[j0] * abs[i][j1] + b[j1] * abs[i][j0];
                if (t[i1] * r[i0][j] - t[i0] * r[i1][j]).abs() > ra + rb {
                    return false;
                }
            }
        }
        true
    }
}
