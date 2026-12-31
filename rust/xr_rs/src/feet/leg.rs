//! `ik/IKLimb.cpp`: what the model has, in the axes that the joints are worked out in, and back.

use super::shape::{Foot, Shape};
use crate::ikan::Limb;
use crate::math::{scalar, Matrix, Vec2, Vec3, EPS_S};
use core::f32::consts::PI;

/// `xm2im`: x and z change places. It is its own inverse.
const AXES: Matrix = Matrix::from_axes(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);

/// `XM2IM`
fn in_axes(m: &Matrix) -> Matrix {
    AXES.mul_43(m).mul_43(&AXES)
}

/// `m_bones`: numbers in the model
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bones {
    pub hip: u16,
    pub knee: u16,
    pub foot: u16,
    pub toe: u16,
}

/// `XrRsLegsMade`: the leg as the model has it
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Made {
    pub bones: Bones,
    /// Bind poses of hip, knee, foot and toe
    pub binds: [Matrix; 4],
    /// Of the joints of hip, knee and foot, about x, y and z
    pub limits: [[Vec2; 3]; 3],
    /// Only `normal`, `direction` and the bone in charge
    pub foot: Shape,
}

/// `CIKLimb::Create`: the leg in the bind pose, and how far the joints turn.
pub fn joints(made: &Made) -> Limb {
    let [hip, knee, foot, _] = &made.binds;
    let mut limb = Limb { upper: in_axes(&hip.invert().mul_43(knee)), lower: in_axes(&knee.invert().mul_43(foot)), ..Limb::NEW };

    let limits = |l: Vec2| {
        let turned = |v: f32| scalar::clamp(-v + PI, 0.0, 2.0 * PI);
        (turned(l.y), turned(l.x))
    };
    let [hip, _, foot] = &made.limits;
    // The hip uses the limits about y twice, and the knee is free, whatever the model says.
    let of_joints = [limits(hip[0]), limits(hip[1]), limits(hip[1]), (0.0, 2.0 * PI), limits(foot[0]), limits(foot[1]), limits(foot[2])];
    for (i, l) in of_joints.into_iter().enumerate() {
        (limb.least[i], limb.most[i]) = l;
    }
    limb.least[1] += 1.0;
    limb.least[2] += 1.0;
    limb.most[0] = 2.0 * PI - PI * 2.0 / 3.0;
    for i in 4..7 {
        limb.least[i] -= 1.0;
        limb.most[i] += 1.0;
    }
    limb
}

/// `SCalculateData::goal`: where the foot goes, in the object. `goal` is that of the bone in charge in the world.
pub fn in_object(foot: &Foot, object: &Matrix, goal: &Matrix) -> Matrix {
    foot.to_foot(&object.invert().mul_43(goal))
}

/// `ObjShiftDown`: how far down the hip has to go for the leg to reach the foot.
pub fn down(hip: Vec3, foot: Vec3, length: f32) -> f32 {
    let g = foot.sub(hip);
    -g.y - (length * length - g.x * g.x - g.z * g.z).sqrt()
}

/// `Goal`, `GetKnee`: what the joints are worked out from.
#[derive(Clone, Copy, Debug)]
pub struct Bend {
    /// The bone above the hip, and the bind pose of the hip
    pub parent: Matrix,
    pub bind: Matrix,
    /// Now, in the object
    pub hip: Vec3,
    pub knee: Vec3,
    pub foot: Vec3,
    /// [`in_object`]
    pub place: Matrix,
    /// Answer
    pub goal: Matrix,
    /// Answer: the knee stays as far to the side as the animation has it.
    pub to_knee: Vec3,
}

impl Bend {
    pub fn new(parent: Matrix, bind: Matrix, [hip, knee, foot]: [Vec3; 3], place: Matrix) -> Bend {
        Bend { parent, bind, hip, knee, foot, place, goal: Matrix::IDENTITY, to_knee: Vec3::ZERO }
    }
    pub fn decide(&mut self) {
        // `GetHipInvert`
        let mut hip = self.parent.mul_43(&self.bind);
        hip.c = self.hip;
        let hip = hip.invert();
        self.goal = in_axes(&hip.mul_43(&self.place));
        self.to_knee = AXES.transform_tiny(hip.transform_tiny(self.moved_knee()));
    }
    fn moved_knee(&self) -> Vec3 {
        let leg = self.foot.sub(self.hip);
        let new_leg = self.place.c.sub(self.hip);
        let length = leg.magnitude();
        if scalar::is_zero(length, EPS_S) {
            return self.knee;
        }
        let along = leg.mul(1.0 / length);
        let knee = self.knee.sub(self.hip);
        let dot = along.dot(knee);
        let side = knee.sub(along.mul(dot));
        new_leg.mul(1.0 / length * dot).add(side).add(self.hip)
    }
}

/// `BonesCallback0` to `2`: a bone with the angles of its joint.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bone {
    pub parent: Matrix,
    pub bind: Matrix,
    /// About y, z and x. A knee has only the first.
    pub angles: [f32; 3],
    pub is_knee: u32,
    /// Answer
    pub pose: Matrix,
}

impl Bone {
    pub fn new(bind: Matrix, angles: [f32; 3], is_knee: bool) -> Bone {
        Bone { parent: Matrix::IDENTITY, bind, angles, is_knee: is_knee.into(), pose: Matrix::IDENTITY }
    }
    pub fn decide(&mut self) {
        let [y, z, x] = self.angles;
        let turn = if self.is_knee != 0 {
            Matrix::rotate_y(y)
        } else {
            Matrix::rotate_y(-y).mul_43(&Matrix::rotate_z(-z)).mul_43(&Matrix::rotate_x(-x))
        };
        self.pose = self.parent.mul_43(&self.bind).mul_43(&turn);
    }
}
