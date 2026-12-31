use super::scalar::is_valid;
use super::{Pick, Vec3};

/// `Fcylinder`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cylinder {
    /// `m_center`
    pub center: Vec3,
    /// `m_direction`: a unit vector along the axis.
    pub direction: Vec3,
    /// `m_height`: the whole height.
    pub height: f32,
    /// `m_radius`
    pub radius: f32,
}

/// `ecode`: the part of the cylinder that was hit.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Cap = 0,
    Wall = 1,
    None = 2,
}

/// The up to two places where a line goes through a cylinder.
#[derive(Clone, Copy, Debug)]
pub struct CylinderHits {
    at: [(f32, Part); 2],
    count: usize,
}

impl CylinderHits {
    const NONE: CylinderHits = CylinderHits { at: [(0.0, Part::None); 2], count: 0 };

    fn push(&mut self, at: f32, part: Part) {
        self.at[self.count] = (at, part);
        self.count += 1;
    }
    /// Distance and part.
    pub fn as_slice(&self) -> &[(f32, Part)] {
        &self.at[..self.count]
    }
}

impl Cylinder {
    /// `intersect(start, dir, afT, code)`: where the whole line goes through; also behind `start`,
    /// and not sorted.
    pub fn intersect_points(&self, start: Vec3, dir: Vec3) -> CylinderHits {
        const EPSILON: f32 = 1e-12;
        let mut hits = CylinderHits::NONE;

        // Into the coordinates of the cylinder, with the axis along z.
        let w = self.direction;
        let (u, v) = w.orthonormal_basis();
        let local = |a: Vec3| Vec3::new(u.dot(a), v.dot(a), w.dot(a));
        let (d, length) = local(dir).normalize_magn();
        let inv_length = 1.0 / length;
        let p = local(start.sub(self.center));
        let half = 0.5 * self.height;
        let radius_sqr = self.radius * self.radius;

        if d.z.abs() >= 1.0 - EPSILON {
            // Along the axis.
            if p.x * p.x + p.y * p.y <= radius_sqr {
                let scale = inv_length / d.z;
                hits.push((half - p.z) * scale, Part::Cap);
                hits.push((-half - p.z) * scale, Part::Cap);
            }
            return hits;
        }

        // The wall: a * t^2 + 2 * b * t + c
        let a = d.x * d.x + d.y * d.y;
        let b = p.x * d.x + p.y * d.y;
        let c = p.x * p.x + p.y * p.y - radius_sqr;
        let discr = b * b - a * c;

        if d.z.abs() <= EPSILON {
            // Across the axis.
            if p.z.abs() > half || discr < 0.0 {
                return hits;
            }
            if discr > 0.0 {
                let root = discr.sqrt();
                let scale = inv_length / a;
                hits.push((-b - root) * scale, Part::Wall);
                hits.push((-b + root) * scale, Part::Wall);
            } else {
                hits.push(-b * inv_length / a, Part::Wall);
            }
            return hits;
        }

        let inv = 1.0 / d.z;
        let t0 = (half - p.z) * inv;
        let t1 = (-half - p.z) * inv;
        for t in [t0, t1] {
            let (x, y) = (p.x + t * d.x, p.y + t * d.y);
            if x * x + y * y <= radius_sqr {
                hits.push(t * inv_length, Part::Cap);
            }
        }
        if hits.count == 2 {
            return hits;
        }

        if discr < 0.0 {
            // C++ forgets a cap it has found.
            return CylinderHits::NONE;
        }
        let between_caps = |t: f32| if t0 <= t1 { t0 <= t && t <= t1 } else { t1 <= t && t <= t0 };
        let mut wall = |t: f32| {
            if hits.count < 2 && between_caps(t) {
                hits.push(t * inv_length, Part::Wall);
            }
        };
        if discr > 0.0 {
            let root = discr.sqrt();
            let inv = 1.0 / a;
            wall((-b - root) * inv);
            wall((-b + root) * inv);
        } else {
            wall(-b / a);
        }
        hits
    }

    /// `intersect(start, dir, dist)`: `dist` becomes the first hit ahead if that is less.
    pub fn intersect(&self, start: Vec3, dir: Vec3, dist: &mut f32) -> Pick {
        let hits = self.intersect_points(start, dir);
        let mut inside = false;
        let mut closer = false;
        for &(at, _) in hits.as_slice() {
            if at < 0.0 {
                inside = true;
            } else if at < *dist {
                *dist = at;
                closer = true;
            }
        }
        match (closer, inside) {
            (false, _) => Pick::None,
            (true, true) => Pick::OriginInside,
            (true, false) => Pick::OriginOutside,
        }
    }
    /// `_valid`
    pub fn is_valid(&self) -> bool {
        self.center.is_valid() && self.direction.is_valid() && is_valid(self.height) && is_valid(self.radius)
    }
}
