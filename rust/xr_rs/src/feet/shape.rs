//! `IKFoot.cpp`. A foot is the bones 2 (foot) and 3 (toe) of a leg. One of them, the bone in charge, is the one
//! that is put on the ground.

use super::ground::{Hit, HEEL, REACH, SIDE};
use crate::math::{crt, scalar, Matrix, Vec3, EPS_S};
use core::f32::consts::PI;

/// `m_bones` of a leg
pub const FOOT: u32 = 2;
pub const TOE: u32 = 3;

/// `ik_goal_matrix::e_collide_state`
pub mod state {
    pub const FREE: u32 = 0;
    pub const ROTATIONAL: u32 = 1;
    pub const TRANSLATIONAL: u32 = 2;
    pub const MIXED: u32 = 3;
    pub const ALIGNED: u32 = 4;
    pub const UNDEFINED: u32 = 5;
}

/// `ik_goal_matrix`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// [`state`]
    pub state: u32,
    pub m: Matrix,
}

impl Place {
    pub const NONE: Place = Place { state: state::UNDEFINED, m: Matrix::IDENTITY };
}

/// What `CIKFoot` knows about a foot. Every vector is in the space of the bone that is named with it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub toe: Vec3,
    pub toe_bone: u32,
    pub heel: Vec3,
    pub heel_bone: u32,
    /// Out of the sole
    pub normal: Vec3,
    pub normal_bone: u32,
    pub direction: Vec3,
    pub direction_bone: u32,
    /// `m_bind_b2_to_b3`: from the toe bone to the foot bone in the bind pose
    pub link: Matrix,
    pub width: f32,
    /// The bone in charge
    pub bone: u32,
}

/// The point of a bone that is furthest along `along`, if it is further than `pos`.
pub(super) fn furthest(to_bone: &Matrix, along: Vec3, vertices: &[Vec3], pos: Vec3) -> Vec3 {
    let start = Vec3::ZERO;
    vertices.iter().fold(pos, |pos, &v| {
        let v = to_bone.transform_tiny(v);
        if v.sub(start).dot(along) > pos.sub(start).dot(along) {
            v
        } else {
            pos
        }
    })
}

impl Shape {
    /// What a model says of a sole, in the space of the bone in charge. The rest is measured.
    pub fn of(bone: u32, normal: Vec3, direction: Vec3) -> Shape {
        let (toe, heel, link) = (Vec3::ZERO, Vec3::ZERO, Matrix::IDENTITY);
        Shape { toe, toe_bone: 0, heel, heel_bone: 0, normal, normal_bone: bone, direction, direction_bone: bone, link, width: 0.0, bone }
    }
    /// `get_local_vector`. C++ also turns directions with `transform_tiny`, as if they were points.
    fn local(&self, bone: u32, v: Vec3, of: u32) -> Vec3 {
        match (bone, of) {
            _ if bone == of => v,
            (FOOT, TOE) => self.link.transform_tiny(v),
            (TOE, FOOT) => self.link.invert().transform_tiny(v),
            _ => Vec3::ZERO,
        }
    }
    /// `set_toe`: finds toe, heel and width in the vertices of the two bones. `binds` are their bind poses.
    pub fn measure(&mut self, binds: &[Matrix; 2], foot: &[Vec3], toe: &[Vec3]) {
        let bind = binds[(self.bone == TOE) as usize];
        let (to_foot, to_toe, to_bone) = (binds[0].invert(), binds[1].invert(), bind.invert());
        self.link = to_foot.mul_43(&binds[1]);
        let normal = self.local(FOOT, self.normal, self.normal_bone);
        let direction = self.local(FOOT, self.direction, self.direction_bone);

        let pos = furthest(&to_toe, normal.add(direction).normalize(), toe, Vec3::ZERO);
        let pos = to_foot.transform_tiny(binds[1].transform_tiny(pos));
        self.toe = pos;
        let pos = furthest(&to_foot, normal, foot, pos);
        self.toe.x = scalar::max(pos.x, self.toe.x);

        let pos = furthest(&to_foot, normal.sub(direction).normalize(), foot, Vec3::ZERO);
        self.heel = pos.add(direction.mul(self.toe.sub(pos).dot(direction) * 0.2));
        self.heel_bone = FOOT;

        self.toe = to_bone.transform_tiny(binds[0].transform_tiny(self.toe));
        self.toe_bone = self.bone;
        let foot_in_bone = to_bone.mul_43(&binds[0]);
        self.width = self.toe.sub(foot_in_bone.c).dot(self.local(self.bone, self.normal, self.normal_bone));
    }
    /// `get_ref_bone`: the toe is in charge once it is bent.
    pub fn in_charge(&self, foot: &Matrix, toe: &Matrix) -> u32 {
        let n0 = foot.transform_tiny(self.local(FOOT, self.normal, self.normal_bone)).normalize();
        let n1 = toe.transform_tiny(self.local(TOE, self.normal, self.normal_bone)).normalize();
        if n0.dot(n1) < 0.99 {
            TOE
        } else {
            FOOT
        }
    }
}

/// A foot in a pose of the model. The two poses only count if the toe is in charge.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Foot {
    pub shape: Shape,
    pub foot: Matrix,
    pub toe: Matrix,
}

/// Which way the plane is moved to, at most
const LEAST_DOT: f32 = 0.9;

impl Foot {
    /// `foot_to_ref_bone_transform`
    fn bone_in_foot(&self) -> Matrix {
        if self.shape.bone == FOOT {
            Matrix::IDENTITY
        } else {
            self.foot.invert().mul_43(&self.toe)
        }
    }
    /// `foot_to_ref_bone`
    fn to_bone(self, foot: &Matrix) -> Matrix {
        if self.shape.bone == FOOT {
            *foot
        } else {
            foot.mul_43(&self.bone_in_foot())
        }
    }
    /// `ref_bone_to_foot`: where the foot is if the bone in charge is there.
    pub fn to_foot(&self, bone: &Matrix) -> Matrix {
        if self.shape.bone == FOOT {
            *bone
        } else {
            bone.mul_43(&self.bone_in_foot().invert())
        }
    }
    fn toe_point(&self) -> Vec3 {
        self.shape.local(self.shape.bone, self.shape.toe, self.shape.toe_bone)
    }

    /// `CollideFoot`: how far the foot can turn about the point that touches: not into the ground.
    fn turn(&self, angle: f32, point: Vec3, normal: Vec3, foot: Vec3, hit: &Hit, axis: Vec3) -> (u32, f32) {
        let n = hit.plane.n;
        let foot_height = -hit.plane.d - n.dot(foot);
        let to_point = point.sub(foot);
        let point_below = n.dot(to_point);
        if foot_height < self.shape.width * normal.dot(n).abs() {
            return (state::ALIGNED, angle);
        }
        let radius = to_point.sub(axis.mul(to_point.dot(axis))).magnitude();
        if radius < EPS_S || point_below > radius - EPS_S || point_below < foot_height {
            return (state::FREE, 0.0);
        }
        let now = crt::acosf(point_below / radius);
        let touching = crt::acosf(foot_height / radius);
        (state::ROTATIONAL, -(touching - now))
    }

    /// `rotate`: the sole turned to the plane, by 30 degrees at most.
    fn aligned(&self, m: &Matrix, hit: &Hit, normal: Vec3, point: Vec3, collide: bool) -> (u32, Matrix) {
        let axis = hit.plane.n.cross(normal);
        let sin = scalar::clamp(axis.magnitude(), 0.0, 1.0);
        let mut angle = scalar::clamp(crt::asinf(-sin), -PI / 6.0, PI / 6.0);
        if scalar::is_zero(sin, EPS_S) {
            return (state::UNDEFINED, *m);
        }
        let axis = axis.mul(1.0 / sin);
        let mut foot = self.to_foot(m);
        let mut state = state::ALIGNED;
        if collide {
            (state, angle) = self.turn(angle, point, normal, foot.c, hit, axis);
        }
        let c = foot.c;
        foot = Matrix::from_axis_angle(axis, angle).mul_43(&foot);
        foot.c = c;
        (state, self.to_bone(&foot))
    }

    /// `GetFootStepMatrix`: the bone in charge put on the ground. `collide`: only if it is in there. False if
    /// there is no ground near.
    pub fn step(&self, anim: &Matrix, hit: &Hit, collide: bool, rotate: bool, shift: bool) -> (Place, bool) {
        let mut local_point = self.toe_point();
        let mut point = anim.transform_tiny(local_point);
        let normal = anim.transform_dir(self.shape.local(self.shape.bone, self.shape.normal, self.shape.normal_bone));
        if hit.point == HEEL || hit.point == SIDE {
            point = self.to_foot(anim).transform_tiny(self.shape.heel);
            local_point = self.bone_in_foot().invert().transform_tiny(self.shape.heel);
        }
        let height = -hit.plane.d - hit.plane.n.dot(point);
        if hit.collided == 0 || height.abs() > REACH {
            return (Place { state: state::FREE, m: *anim }, false);
        }
        let (mut state, mut m) = (state::UNDEFINED, *anim);
        if rotate {
            (state, m) = self.aligned(&m, hit, normal, point, collide);
        }
        match if shift { shifted(&m, local_point, collide, hit) } else { None } {
            Some(c) => {
                m.c = c;
                state = match state {
                    state::UNDEFINED | state::FREE => state::TRANSLATIONAL,
                    state::ROTATIONAL => state::MIXED,
                    other => other,
                };
            }
            None if state == state::UNDEFINED => state = state::FREE,
            None => {}
        }
        (Place { state, m }, true)
    }

    /// `SetFootGeom`: toe, heel and side in the world.
    pub fn points(&self, bone: &Matrix, object: &Matrix) -> [Vec3; 3] {
        let shape = &self.shape;
        let in_world = object.mul_43(bone);
        let toe = in_world.transform_tiny(self.toe_point());
        let heel = object.mul_43(&self.to_foot(bone)).transform_tiny(shape.heel);
        let middle = toe.add(heel).mul(0.5);
        let normal = shape.local(shape.bone, shape.normal, shape.normal_bone);
        let direction = shape.local(shape.bone, shape.direction, shape.direction_bone);
        let side = in_world.transform_dir(normal.cross(direction));
        let side = side.mul(toe.sub(heel).magnitude() / side.magnitude());
        [toe, heel, middle.add(side)]
    }
}

/// `make_shift`: moved along the ray until the point is on the plane. `None` if it is above and may stay there.
fn shifted(m: &Matrix, point: Vec3, collide: bool, hit: &Hit) -> Option<Vec3> {
    let n = hit.plane.n;
    let mut along = hit.pick;
    let point = m.transform_tiny(point);
    let mut dot = n.dot(along);
    if dot.abs() < LEAST_DOT {
        along = along.add(n.mul(LEAST_DOT - dot.abs()));
        dot = n.dot(along);
    }
    let way = (-hit.plane.d - n.dot(point)) / dot;
    if collide && way > 0.0 {
        return None;
    }
    Some(m.c.add(along.mul(scalar::clamp(way, -REACH, REACH))))
}
