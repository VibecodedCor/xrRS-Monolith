//! Shapes of things in the level: the smallest box around something that people have to walk around
//! (`ai_obstacle`, `MagicMinBox`), and where an explosion leaves marks (`CWalmarkManager`).

use crate::math::{crt, scalar, Matrix, Obb, Vec3, EPS, EPS_L, EPS_S, PI, PI_DIV_2};

/// `XrRsShapesBone`: a bone that is seen, with its box
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bone {
    pub bone: Matrix,
    pub shape: Obb,
}

/// `local_points`
const CORNERS: [[f32; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [-1.0, 1.0, 1.0],
    [-1.0, 1.0, -1.0],
    [1.0, 1.0, 1.0],
    [1.0, 1.0, -1.0],
    [1.0, -1.0, 1.0],
    [1.0, -1.0, -1.0],
];

impl Bone {
    fn place(&self, world: &Matrix) -> Matrix {
        world.mul_43(&self.bone.mul_43(&self.shape.xform()))
    }
}

/// `compute_matrix`: the box around all bones that have one, a little larger. If only one has, that is it. Nothing is around no
/// box; the old engine looked for one in memory that was not its own then.
pub fn around_bones(world: &Matrix, bones: impl Iterator<Item = Bone>, more: Vec3, is_in_place: bool) -> Matrix {
    let bones: Vec<(Matrix, Vec3)> = bones
        .filter(|bone| !scalar::is_zero(bone.shape.halfsize.square_magnitude(), EPS_S))
        .map(|bone| (bone.place(world), bone.shape.halfsize))
        .collect();
    match bones[..] {
        [] => Matrix::scale(Vec3::ZERO),
        [(place, half_size)] => place.mul_43(&Matrix::scale(half_size.add(more))),
        _ => {
            let corners = |&(place, half_size): &(Matrix, Vec3)| {
                let scaled = place.mul_43(&Matrix::scale(half_size));
                CORNERS.map(|[x, y, z]| scaled.transform_tiny(Vec3::new(x, y, z)))
            };
            around(&bones.iter().flat_map(corners).collect::<Vec<_>>(), more, is_in_place)
        }
    }
}

/// Looks for the smallest value of a function of one number: `Minimize1D`. It draws a parabola through
/// three points and goes on where that is lowest.
struct Search<F: FnMut(f32) -> f32> {
    f: F,
    at: f32,
    lowest: f32,
}

/// A place and the value there
type Point = (f32, f32);

const LEVELS: i32 = 8;
const BRACKETS: i32 = 8;

impl<F: FnMut(f32) -> f32> Search<F> {
    fn run(f: F, from: f32, to: f32) -> Point {
        let mut s = Search { f, at: f32::MAX, lowest: f32::MAX };
        let mut point = |t: f32| (t, (s.f)(t));
        let (a, m, b) = (point(from), point(0.0), point(to));
        s.three(a, m, b, LEVELS);
        (s.at, s.lowest)
    }
    fn see(&mut self, p: Point) {
        if p.1 < self.lowest {
            (self.at, self.lowest) = p;
        }
    }
    fn three(&mut self, a: Point, m: Point, b: Point, level: i32) {
        self.see(a);
        self.see(m);
        self.see(b);
        if level != 0 {
            let opens_up = (b.0 - m.0) * (a.1 - m.1) > (m.0 - a.0) * (m.1 - b.1);
            self.deeper(a, m, b, opens_up, level - 1);
        }
    }
    fn two(&mut self, a: Point, b: Point, level: i32) {
        self.see(a);
        self.see(b);
        if level != 0 {
            let t = 0.5 * (a.0 + b.0);
            let m = (t, (self.f)(t));
            let opens_up = a.1 - 2.0 * m.1 + b.1 > 0.0;
            self.deeper(a, m, b, opens_up, level - 1);
        }
    }
    fn deeper(&mut self, a: Point, m: Point, b: Point, opens_up: bool, level: i32) {
        let lower_end = if b.1 > a.1 {
            Some((a, a, m))
        } else if b.1 < a.1 {
            Some((b, m, b))
        } else {
            None
        };
        match lower_end {
            Some((end, _, _)) if opens_up && !(m.1 >= end.1) => self.bracket(a, m, b, level),
            Some((_, from, to)) => self.two(from, to, level),
            None => {
                self.two(a, m, level);
                self.two(m, b, level);
            }
        }
    }
    /// The middle is lower than both ends.
    fn bracket(&mut self, mut a: Point, mut m: Point, mut b: Point, level: i32) {
        for _ in 0..BRACKETS {
            self.see(m);
            let small = 1e-8;
            if (b.0 - a.0).abs() <= 2.0 * 1e-4 * m.0.abs() + small {
                break;
            }
            let (left, right) = (a.0 - m.0, b.0 - m.0);
            let (x, y) = (left * (b.1 - m.1), right * (a.1 - m.1));
            let under = y - x;
            if under.abs() < small {
                return;
            }
            let t = m.0 + 0.5 * (right * y - left * x) / under;
            let v = (t, (self.f)(t));
            if v.0 < m.0 {
                if v.1 < m.1 { (b, m) = (m, v) } else { a = v }
            } else if v.0 > m.0 {
                if v.1 < m.1 { (a, m) = (m, v) } else { b = v }
            } else {
                self.two(a, m, level);
                self.two(m, b, level);
            }
        }
    }
}

const LAST: [f32; 3] = [PI, PI_DIV_2, PI];

/// `ComputeDomain`: how far one can go from `now` in a direction.
fn way(now: &[f32; 3], dir: &[f32; 3]) -> (f32, f32) {
    let (mut from, mut to) = (-f32::MAX, f32::MAX);
    for i in 0..3 {
        if dir[i] != 0.0 && !dir[i].is_nan() {
            let inv = 1.0 / dir[i];
            let (a, b) = ((0.0 - now[i]) * inv, (LAST[i] - now[i]) * inv);
            let (low, high) = if dir[i] > 0.0 { (a, b) } else { (b, a) };
            if low > from {
                from = low;
            }
            if high < to {
                to = high;
            }
        }
    }
    (if from > 0.0 { 0.0 } else { from }, if to < 0.0 { 0.0 } else { to })
}

/// `MinimizeND<3>`: the same for a function of three numbers, one direction after the other.
fn lowest(f: impl Fn(&[f32; 3]) -> f32, start: [f32; 3]) -> [f32; 3] {
    let mut now = start;
    let mut before = start;
    // The last one is where all that went before led to. It should take the place of the oldest one, but
    // the list has the places of these numbers: after the first time around the wrong ones are kept.
    let mut numbers = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];
    let mut directions = [0, 1, 2, 3];
    let mut conjugate = 3;
    let go = |now: &mut [f32; 3], dir: [f32; 3]| {
        let (from, to) = way(now, &dir);
        let start = *now;
        let (by, _) = Search::run(|t| f(&core::array::from_fn(|i| start[i] + t * dir[i])), from, to);
        for i in 0..3 {
            now[i] += by * dir[i];
        }
    };
    for _ in 0..32 {
        for i in 0..3 {
            go(&mut now, numbers[directions[i]]);
        }
        let mut length = 0.0;
        for i in 0..3 {
            numbers[conjugate][i] = now[i] - before[i];
            length += numbers[conjugate][i] * numbers[conjugate][i];
        }
        let length = f32::sqrt(length);
        if length < 1e-6 {
            break;
        }
        let inv = 1.0 / length;
        for x in &mut numbers[conjugate] {
            *x *= inv;
        }
        go(&mut now, numbers[conjugate]);
        conjugate = directions[0];
        directions.copy_within(1.., 0);
        before = now;
    }
    now
}

/// `FromAxisAngle`, for an axis that is told by two angles.
fn rotation(angles: &[f32; 3]) -> Matrix {
    let (c0, s0) = (crt::cosf(angles[0]), crt::sinf(angles[0]));
    let (c1, s1) = (crt::cosf(angles[1]), crt::sinf(angles[1]));
    let a = Vec3::new(c0 * s1, s0 * s1, c1);
    let (cos, sin) = (crt::cosf(angles[2]), crt::sinf(angles[2]));
    let rest = 1.0 - cos;
    let (xy, xz, yz) = (a.x * a.y * rest, a.x * a.z * rest, a.y * a.z * rest);
    let s = a.mul(sin);
    Matrix::from_axes(
        Vec3::new(a.x * a.x * rest + cos, xy - s.z, xz + s.y),
        Vec3::new(xy + s.z, a.y * a.y * rest + cos, yz - s.x),
        Vec3::new(xz - s.y, yz + s.x, a.z * a.z * rest + cos),
        Vec3::ZERO,
    )
}

/// The turned points are between these.
fn bounds(turn: &Matrix, points: &[Vec3]) -> (Vec3, Vec3) {
    let first = turn.transform_tiny(points[0]);
    let (mut min, mut max) = (first, first);
    let grow = |min: &mut f32, max: &mut f32, x: f32| {
        if x < *min {
            *min = x;
        } else if x > *max {
            *max = x;
        }
    };
    for &p in &points[1..] {
        let p = turn.transform_tiny(p);
        grow(&mut min.x, &mut max.x, p.x);
        grow(&mut min.y, &mut max.y, p.y);
        grow(&mut min.z, &mut max.z, p.z);
    }
    (min, max)
}

fn volume(angles: &[f32; 3], points: &[Vec3]) -> f32 {
    let (min, max) = bounds(&rotation(angles), points);
    (max.x - min.x) * (max.y - min.y) * (max.z - min.z)
}

/// `MagicMinBox`: the smallest box around some points, or nearly.
pub struct SmallestBox {
    pub center: Vec3,
    pub axes: [Vec3; 3],
    pub half_size: Vec3,
}

impl SmallestBox {
    /// The old engine always had the box out of place, see below.
    pub fn around(points: &[Vec3], is_in_place: bool) -> SmallestBox {
        let mut smallest = f32::MAX;
        let mut start = [0.0; 3];
        for i in 0..4 * 4 * 4 {
            let steps = [i / 16, i / 4 % 4, i % 4];
            let angles = core::array::from_fn(|n| 0.0 + steps[n] as f32 * (LAST[n] - 0.0) / 3.0);
            let v = volume(&angles, points);
            if v < smallest {
                (smallest, start) = (v, angles);
            }
        }
        let turn = rotation(&lowest(|angles| volume(angles, points), start));
        let (min, max) = bounds(&turn, points);
        let column = |of: fn(Vec3) -> f32| Vec3::new(of(turn.i), of(turn.j), of(turn.k));
        SmallestBox {
            // The old engine turns it back the wrong way, so the box is not where the points are, unless the
            // turn is the same both ways. With the console command `ai_walk_around_vehicles 1` it is.
            center: if is_in_place { turn.transpose() } else { turn }.transform_tiny(max.add(min).mul(0.5)),
            axes: [column(|v| v.x), column(|v| v.y), column(|v| v.z)],
            half_size: max.sub(min).mul(0.5),
        }
    }

    /// `ComputeVertices`
    fn corner(&self, signs: [bool; 3]) -> Vec3 {
        let mut p = self.center;
        for (i, size) in [self.half_size.x, self.half_size.y, self.half_size.z].into_iter().enumerate() {
            let side = self.axes[i].mul(size);
            p = if signs[i] { p.add(side) } else { p.sub(side) };
        }
        p
    }
}

/// The box around the corners of many bones, a little larger.
fn around(points: &[Vec3], more: Vec3, is_in_place: bool) -> Matrix {
    let b = SmallestBox::around(points, is_in_place);
    let corner = b.corner([true, true, false]);
    let (x, y, z) = (b.corner([false, true, false]), b.corner([true, false, false]), b.corner([true, true, true]));
    let place = Matrix::from_axes(x.sub(corner).normalize(), corner.sub(y).normalize(), corner.sub(z).normalize(), b.center);
    let half = |from: Vec3, to: Vec3, more: f32| from.distance_to(to) * 0.5 + more;
    place.mul_43(&Matrix::scale(Vec3::new(half(x, corner, more.x), half(corner, y, more.y), half(corner, z, more.z))))
}

/// `StartWorkflow`: whether an explosion leaves a mark on a triangle near it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mark {
    pub from: Vec3,
    pub triangle: [Vec3; 3],
    pub reach: f32,
    /// Answers: the nearest place of the triangle, and the way there. Nothing else may be on the way if
    /// `free` is more than 0.
    pub place: Vec3,
    pub dir: Vec3,
    pub free: f32,
    /// Not on its edge, where another triangle begins, and near enough.
    pub is_there: u32,
}

/// `Distance`: how far along both edges of the triangle the nearest place is, and the square of the
/// distance. `MgcSqrDistance` of [`crate::intersect`] only tells that. The regions are numbered as there.
fn nearest(from: Vec3, origin: Vec3, e0: Vec3, e1: Vec3) -> (f32, f32, f32) {
    let diff = origin.sub(from);
    let (a00, a01, a11) = (e0.square_magnitude(), e0.dot(e1), e1.square_magnitude());
    let (b0, b1, c) = (diff.dot(e0), diff.dot(e1), diff.square_magnitude());
    let det = (a00 * a11 - a01 * a01).abs();
    let s = a01 * b1 - a11 * b0;
    let t = a01 * b0 - a00 * b1;

    let far = |a: f32, b: f32| (1.0, a + 2.0 * b + c);
    let along = |a: f32, b: f32| {
        let x = -b / a;
        (x, b * x + c)
    };
    let edge = |a: f32, b: f32| {
        if b >= 0.0 {
            (0.0, c)
        } else if -b >= a {
            far(a, b)
        } else {
            along(a, b)
        }
    };
    let edge_from_far = |a: f32, b: f32, sum: f32| {
        if sum <= 0.0 {
            far(a, b)
        } else if b >= 0.0 {
            (0.0, c)
        } else {
            along(a, b)
        }
    };
    let on_first = |(s, sqr): (f32, f32)| (s, 0.0, sqr);
    let on_second = |(t, sqr): (f32, f32)| (0.0, t, sqr);
    let at = |s: f32, t: f32| (s, t, s * (a00 * s + a01 * t + 2.0 * b0) + t * (a01 * s + a11 * t + 2.0 * b1) + c);

    if s + t <= det {
        if s < 0.0 {
            if t < 0.0 && b0 < 0.0 {
                on_first(if -b0 >= a00 { far(a00, b0) } else { along(a00, b0) }) // 4
            } else {
                on_second(edge(a11, b1)) // 3, and the other half of 4
            }
        } else if t < 0.0 {
            on_first(edge(a00, b0)) // 5
        } else {
            let inv = 1.0 / det; // 0
            at(s * inv, t * inv)
        }
    } else {
        let across = a00 - 2.0 * a01 + a11;
        if s < 0.0 {
            // 2
            let (near, sum) = (a01 + b0, a11 + b1);
            if sum > near {
                let over = sum - near;
                if over >= across {
                    on_first(far(a00, b0))
                } else {
                    let s = over / across;
                    at(s, 1.0 - s)
                }
            } else {
                on_second(edge_from_far(a11, b1, sum))
            }
        } else if t < 0.0 {
            // 6
            let (near, sum) = (a01 + b1, a00 + b0);
            if sum > near {
                let over = sum - near;
                if over >= across {
                    on_second(far(a11, b1))
                } else {
                    let t = over / across;
                    at(1.0 - t, t)
                }
            } else {
                on_first(edge_from_far(a00, b0, sum))
            }
        } else {
            // 1
            let over = a11 + b1 - a01 - b0;
            if over <= 0.0 {
                on_second(far(a11, b1))
            } else if over >= across {
                on_first(far(a00, b0))
            } else {
                let s = over / across;
                at(s, 1.0 - s)
            }
        }
    }
}

impl Mark {
    pub fn decide(&mut self) {
        let [origin, a, b] = self.triangle;
        let (e0, e1) = (a.sub(origin), b.sub(origin));
        let (s, t, sqr) = nearest(self.from, origin, e0, e1);
        self.place = origin.mad(e0, s).mad(e1, t);
        self.dir = self.place.sub(self.from).normalize_safe();
        let distance = sqr.abs().sqrt();
        self.free = distance - EPS_L;
        let on_edge = |x: f32| scalar::is_zero(x, EPS_S) || scalar::similar(x, 1.0, EPS);
        self.is_there = (!on_edge(s) && !on_edge(t) && distance <= self.reach) as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_begins_and_ends_where_one_is() {
        // Rounding can put one a little outside. Then there is no way there, not one back.
        assert_eq!(way(&[4.0, 1.0, 1.0], &[1.0, 0.0, 0.0]).1, 0.0);
        assert_eq!(way(&[-1.0, 1.0, 1.0], &[1.0, 0.0, 0.0]).0, 0.0);
    }

    #[test]
    fn a_smaller_box() {
        let turn = Matrix::from_hpb(0.7, 0.3, 0.0);
        let points = CORNERS.map(|[x, y, z]| turn.transform_tiny(Vec3::new(x, y * 2.0, z * 3.0)));
        let b = SmallestBox::around(&points, false);
        let volume = |size: Vec3| size.x * size.y * size.z;
        let (min, max) = bounds(&Matrix::IDENTITY, &points);
        assert!((6.0 - 1e-3..volume(max.sub(min)) / 8.0).contains(&volume(b.half_size)));
        assert!(b.axes[0].cross(b.axes[1]).similar(b.axes[2], 1e-5));
    }

    /// Something out on the map is inside its box only when the box is put in place.
    #[test]
    fn a_box_in_place() {
        let turn = Matrix::from_hpb(0.7, 0.3, 0.2);
        let points = CORNERS.map(|[x, y, z]| turn.transform_tiny(Vec3::new(x, y * 2.0, z * 3.0)).add(Vec3::new(90.0, 5.0, -60.0)));
        let is_inside = |shape: Matrix| {
            let back = shape.invert();
            points.iter().map(|&p| back.transform_tiny(p)).all(|p| p.x.abs().max(p.y.abs()).max(p.z.abs()) < 1.001)
        };
        assert!(is_inside(around(&points, Vec3::ZERO, true)));
        assert!(!is_inside(around(&points, Vec3::ZERO, false)));
    }

    #[test]
    fn marks_the_middle_of_a_wall() {
        let v = Vec3::new;
        let mut m = Mark {
            from: v(0.2, 0.2, 1.0),
            triangle: [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0)],
            reach: 2.0,
            place: Vec3::ZERO,
            dir: Vec3::ZERO,
            free: 0.0,
            is_there: 0,
        };
        m.decide();
        assert!(m.is_there == 1 && m.place.similar(v(0.2, 0.2, 0.0), 1e-6) && m.dir.similar(v(0.0, 0.0, -1.0), 1e-6));
        m.from = v(-1.0, 0.2, 0.0);
        m.decide();
        assert_eq!(m.is_there, 0);
    }
}
