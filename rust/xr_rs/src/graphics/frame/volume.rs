//! What the shadow maps of the sun and of the rain show: which part of the world, and with which
//! matrix. Ported from `R_sun.cpp`, `R_sun_support.h` and `r4_R_rain.cpp`. The maps themselves are
//! drawn by `sun.rs` and `rain.rs`.
//!
//! The sun has three maps, for near, middle and far, each a box along its light. A box is pushed
//! forwards until it starts where the view does, and the next one starts where this one ends.

use crate::frustum::Frustum;
use crate::math::scalar::{deg2rad, is_zero, max, min};
use crate::math::{crt, Matrix, Plane, Vec3, EPS, EPS_L, EPS_S};

/// With projection; without an inverse nothing is turned
fn inverse(m: &Matrix) -> Matrix {
    m.invert_all().unwrap_or(Matrix::IDENTITY)
}

/// `XrRsSunRay`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Ray {
    d: Vec3,
    p: Vec3,
}

/// `XrRsMapVolume`: what a map shows
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::graphics) struct Volume {
    pub frustum: Frustum,
    /// Where the light comes from
    pub from: Vec3,
    pub xform: Matrix,
}

/// The corners of what a projection shows, in its own coordinates. Direct3D has 0 to 1 for z.
const CORNERS: [[f32; 3]; 8] = [
    [-1.0, -1.0, 0.0],
    [-1.0, -1.0, 1.0],
    [-1.0, 1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [1.0, 1.0, 1.0],
    [1.0, 1.0, 0.0],
    [1.0, -1.0, 1.0],
    [1.0, -1.0, 0.0],
];

/// All corners through the inverse of a projection.
fn corners(inverse: &Matrix) -> [Vec3; 8] {
    CORNERS.map(|c| inverse.transform(c.into()))
}

/// How far away the light starts: `tweak_COP_initial_offs`, `tweak_rain_COP_initial_offs`.
const LIGHT_AWAY: f32 = 1200.0;

/// Direction of the light, and what is up for it.
fn light_axes(direction: Vec3) -> (Vec3, Vec3) {
    let dir = direction.normalize();
    let mut right = Vec3::new(1.0, 0.0, 0.0);
    if right.dot(dir).abs() > 0.99 {
        right = Vec3::new(0.0, 0.0, 1.0);
    }
    (dir, dir.cross(right).normalize())
}

/// `m_viewport`: from a projection to pixels.
fn viewport(size: f32, offset: f32) -> Matrix {
    let half = size / 2.0;
    let mut m = Matrix::scale(Vec3::new(half, -size / 2.0, 1.0));
    m.c = Vec3::new(half + offset, half + offset, 0.0);
    m
}

// ---- the sun -----------------------------------------------------------------------------------

/// What the place of one of the sun's maps follows from
pub(super) struct Cascade {
    /// `Device.mProject` and `mView`
    pub project: Matrix,
    pub view: Matrix,
    pub camera: Vec3,
    pub camera_dir: Vec3,
    pub sun_direction: Vec3,
    pub sun_position: Vec3,
    /// Of the box, in metres
    pub size: f32,
    /// Of the map, in pixels
    pub map_size: f32,
    /// Starts at the eye, not where the last one ended.
    pub first: i32,
}

/// A side of the box: `light_cuboid_polys`. Corners in the order of `build`.
const SIDES: [[usize; 3]; 4] = [[6, 5, 7], [1, 7, 0], [1, 3, 2], [3, 4, 2]];
/// Corners at the near and at the far end: the last two rows of `facetable`.
const NEAR: [usize; 4] = [0, 3, 5, 7];
const FAR: [usize; 4] = [1, 6, 4, 2];

/// The middle of `render_sun_cascade`. `rays`: the edges of the view from where this map starts;
/// afterwards from where it ends.
pub(super) fn cascade(c: &Cascade, rays: &mut [Ray]) -> Volume {
    if c.first != 0 {
        let corners = corners(&inverse(&c.project.mul(&c.view)));
        for (i, ray) in rays.iter_mut().enumerate() {
            let p = corners[NEAR[i]];
            *ray = Ray { p, d: corners[FAR[i]].sub(p).normalize() };
        }
    }
    let (dir, up) = light_axes(c.sun_direction);
    let distance = Plane::from_point_unit_normal(c.sun_position, dir).classify(c.camera);
    let half = c.size * 0.5;
    let project = Matrix::projection_box([-c.size * 0.5, half, -c.size * 0.5, half, 0.1, distance + c.size]);
    let box_corners = corners(&project.mul(&Matrix::camera_dir(c.sun_position, dir, up)).invert());

    let mut frustum = Frustum::default();
    let shift = fit_box(c, dir, &box_corners, rays, &mut frustum);
    let mut xform = project.mul(&Matrix::camera_dir(c.sun_position.add(shift), dir, up));
    let back = xform.invert();

    // Move it by less than a pixel, so that the shadows do not swim when the camera moves.
    const STEP: f32 = 4.0;
    let place = |x: f32| (x / STEP).floor() + STEP / 2.0;
    let place = Vec3::new(place(c.camera.x), place(c.camera.y), place(c.camera.z)).mul(STEP);
    let to_pixels = viewport(c.map_size, 0.0);
    let pixel = to_pixels.transform(xform.transform(place));
    let direction = to_pixels.transform_dir(xform.transform_dir(shift));
    let part = |pixel: f32, direction: f32| {
        let part = (pixel / STEP - (pixel / STEP).floor()) * STEP;
        part - if direction > 0.0 { STEP } else { -STEP }
    };
    let part = Vec3::new(part(pixel.x, direction.x), part(pixel.y, direction.y), 0.0);
    let diff = back.transform_dir(inverse(&to_pixels).transform_dir(part)).mul(-1.0);
    xform = xform.mul(&Matrix::translate(diff));

    Volume { frustum, from: c.camera.mad(c.sun_direction, -LIGHT_AWAY), xform }
}

/// `compute_caster_model_fixed`: returns how far the box moves, and fills the planes around what can
/// throw a shadow into the view.
fn fit_box(c: &Cascade, light: Vec3, corners: &[Vec3; 8], rays: &mut [Ray], planes: &mut Frustum) -> Vec3 {
    let view = c.camera_dir;
    let along = view.dot(light).abs();
    if is_zero(1.0 - along, EPS_S) {
        return Vec3::default();
    }
    let mut sides = SIDES.map(|[a, b, c]| Plane::from_points(corners[a], corners[b], corners[c]));

    // The one or two sides behind the view: they are moved to where it starts.
    let mut behind = [Vec3::default(); 2];
    let mut count = 0;
    let mut shift = Vec3::default();
    for side in &sides {
        if view.dot(side.n) <= EPS_L {
            continue;
        }
        let nearest = rays.iter().fold(10000.0, |least, r| min(side.classify(r.p), least));
        shift = shift.add(side.n.mul(nearest));
        behind[count] = side.n;
        count += 1;
        if count == behind.len() {
            break;
        }
    }
    // And back again, as far as the view gets wider.
    let mut back = Vec3::default();
    for &n in &behind[..count] {
        let mut most = 0.0;
        for r in rays.iter() {
            let across = r.d.dot(n);
            if across < 0.0 {
                let wide = -across / r.d.dot(n.cross(view).cross(view));
                most = if most < wide { wide } else { most };
            }
        }
        if !is_zero(most, EPS_S) {
            back = back.mad(n, -n.dot(shift) * most);
        }
    }
    shift = shift.add(back);
    for side in &mut sides {
        side.d -= shift.dot(side.n);
    }

    // Planes along the light, through the edges of the view
    for r in rays.iter() {
        let n = r.d.cross(light);
        if is_zero(n.square_magnitude(), EPS) {
            continue;
        }
        let plane = Plane::from_point_normal(r.p, n);
        if let Some(sign) = side_of_all(&plane, rays, 5.0) {
            planes.add(Plane::new(plane.n.mul(-sign), plane.d * -sign));
        }
    }
    // and through where it starts
    if c.first != 0 && f64::from(along) < 0.8 {
        let mut plane = Plane::from_point_normal(c.camera, view.cross(light).cross(light));
        let mut most = rays.iter().fold(-1000.0, |most, r| max(plane.classify(r.p), most));
        if rays.iter().any(|r| plane.classify(r.p.mad(r.d, 5.0)) > most) {
            most = 0.0;
        }
        if most > -1000.0 {
            plane.d += most;
            planes.add(plane);
        }
    }
    for side in &sides {
        planes.add(Plane::new(side.n.mul(-1.0), -side.d));
    }

    // Where the edges of the view leave the box, the next one starts.
    for r in rays {
        let mut end = 2.0 * c.size;
        for side in &sides {
            let towards = side.n.dot(r.d);
            let distance = if f64::from(towards) > -0.1 { c.size } else { -(side.classify(r.p) / towards) };
            if distance > EPS_L && distance < end {
                end = distance;
            }
        }
        r.p = r.p.mad(r.d, end);
    }
    shift
}

/// `check_cull_plane_valid`: 1 or -1 if all rays are on that side of the plane, `ahead` from where
/// they start.
fn side_of_all(plane: &Plane, rays: &[Ray], ahead: f32) -> Option<f32> {
    let mut side = None;
    for r in rays {
        let distance = plane.classify(r.p.mad(r.d, ahead));
        if is_zero(distance, EPS_L) {
            continue;
        }
        match side {
            None => side = Some(if distance > 0.0 { 1.0 } else { -1.0 }),
            Some(s) if distance < 0.0 && s < 0.0 || distance > 0.0 && s > 0.0 => {}
            Some(_) => return None,
        }
    }
    side
}

// ---- the rain ----------------------------------------------------------------------------------

/// What the place of the rain's map follows from
pub(super) struct Rain {
    pub view: Matrix,
    pub camera: Vec3,
    pub camera_dir: Vec3,
    /// Of `RainLight`
    pub direction: Vec3,
    pub position: Vec3,
    /// `Device.fFOV`, in degrees, and `fASPECT`
    pub fov: f32,
    pub aspect: f32,
    pub near: f32,
    /// `ps_r3_dyn_wet_surf_far`
    pub far: f32,
    /// How much of the map is used, in pixels
    pub used: f32,
    /// `.5f / o.smapsize`
    pub texel_offset: f32,
}

/// The middle of `render_rain`.
pub(super) fn rain(r: &Rain) -> Volume {
    let fov = deg2rad(r.fov);
    let project = Matrix::projection(fov, r.aspect, r.near, r.far);
    let points = corners(&inverse(&project.mul(&r.view)));
    // A ball around what is seen
    let (a, c) = (crt::tanf(fov / 2.0), crt::tanf(deg2rad(r.fov * r.aspect) / 2.0));
    let radius = r.far * r.far * (1.0 + a * a + c * c) / (2.0 * r.far);
    let ahead = Vec3::new(radius * r.camera_dir.x, 0.0, radius * r.camera_dir.z);

    let mut from = r.camera.mad(r.direction, -LIGHT_AWAY);
    from.x += ahead.x;
    from.z += ahead.z;

    let mut frustum = Frustum::default();
    towards_light(&points, r.direction, &mut frustum);

    let (dir, up) = light_axes(r.direction);
    let view = Matrix::camera_dir(r.position, dir, up);
    let nearest = points.iter().fold(f32::MAX, |least, &p| {
        let z = view.transform(p).z;
        if z < least {
            z
        } else {
            least
        }
    }) - EPS;
    const DEPTH: f32 = 1000.0;
    let sides = [-radius + ahead.x, radius + ahead.x, -radius + ahead.z, radius + ahead.z, nearest - DEPTH, nearest + 2.0 * DEPTH];
    let xform = Matrix::projection_box(sides).mul(&view);

    // The middle of the world onto a whole pixel
    let to_pixels = viewport(r.used, r.texel_offset);
    let middle = xform.transform(Vec3::default());
    let mut pixel = to_pixels.transform(middle);
    pixel.x = pixel.x.floor();
    pixel.y = pixel.y.floor();
    let diff = inverse(&to_pixels).transform(pixel).sub(middle);
    Volume { frustum, from, xform: Matrix::translate(diff).mul(&xform) }
}

/// The sides of what a projection shows, as corners.
const FACES: [[usize; 4]; 6] = [[0, 3, 5, 7], [1, 2, 3, 0], [6, 7, 5, 4], [4, 2, 1, 6], [3, 2, 4, 5], [1, 0, 7, 6]];

/// `DumbConvexVolume::_poly`
struct Face {
    points: [usize; 4],
    plane: Plane,
}

/// `DumbConvexVolume`
struct Hull {
    points: Vec<Vec3>,
    faces: Vec<Face>,
    middle: Vec3,
}

impl Hull {
    /// `compute_planes`: faces that are too thin to have one disappear.
    fn compute_planes(&mut self) {
        let points = &self.points;
        self.faces.retain_mut(|f| {
            let [a, b, c, _] = f.points.map(|i| points[i]);
            let n = a.sub(b).cross(a.sub(c));
            let len = n.magnitude();
            if len > f32::MIN_POSITIVE {
                f.plane = Plane::from_point_unit_normal(a, n.mul(1.0 / len));
                return true;
            }
            false
        });
    }
    /// Then no plane has the middle in front of it.
    fn turn_outwards(&mut self) {
        self.compute_planes();
        for f in &mut self.faces {
            if f.plane.classify(self.middle) > 0.0 {
                f.points.reverse();
            }
        }
        self.compute_planes();
    }
}

/// `compute_caster_model`: the planes around a view and everything between it and the light.
fn towards_light(points: &[Vec3; 8], direction: Vec3, planes: &mut Frustum) {
    let middle = points.iter().fold(Vec3::default(), |sum, &p| sum.add(p)).div(points.len() as f32);
    let faces = FACES.iter().map(|&points| Face { points, plane: Plane::default() }).collect();
    let mut hull = Hull { points: points.to_vec(), faces, middle };
    hull.turn_outwards();

    // Without the faces that look to the light. An edge between one of them and one that stays has 0.
    let mut edges: Vec<([usize; 2], i32)> = Vec::with_capacity(12);
    hull.faces.retain(|f| {
        let sign = if f.plane.n.dot(direction) <= 0.0 { -1 } else { 1 };
        for i in 0..4 {
            let (a, b) = (f.points[i], f.points[(i + 1) % 4]);
            let edge = [a.min(b), a.max(b)];
            match edges.iter_mut().find(|e| e.0 == edge) {
                Some(e) => e.1 += sign,
                None => edges.push((edge, sign)),
            }
        }
        sign > 0
    });
    // From these edges on it goes to the light without end.
    for ([a, b], sum) in edges {
        if sum == 0 {
            let next = hull.points.len();
            hull.points.push(hull.points[a].sub(direction));
            hull.points.push(hull.points[b].sub(direction));
            hull.faces.push(Face { points: [a, b, next + 1, next], plane: Plane::default() });
        }
    }
    hull.turn_outwards();
    for f in &hull.faces {
        planes.add(f.plane);
    }
}
