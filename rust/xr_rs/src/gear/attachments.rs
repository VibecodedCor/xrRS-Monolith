//! What hangs on something else: items worn on a belt or a head (`CInventoryItem`,
//! `CAttachmentOwner`), and what scripts attach to people, weapons and places
//! (`script_attachment`). Also the numbers that upgrades change in a weapon.

use crate::math::scalar::{deg2rad, i_floor, similar};
use crate::math::{Box3, Cylinder, Matrix, Obb, Sphere, Vec3, PI};

/// `RecalcOffset`, `RecalcScriptUIOffset`: where something is on what it hangs on.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Offset {
    pub position: Vec3,
    /// In degrees
    pub rotation: Vec3,
    /// What it is turned around. If it is not 0, the position is not scaled.
    pub origin: Vec3,
    pub scale: Vec3,
    pub is_scaled: u32,
    /// Answer
    pub place: Matrix,
}

impl Offset {
    pub fn decide(&mut self) {
        let turned = {
            let r = self.rotation.mul(PI / 180.0);
            Matrix::from_hpb(r.x, r.y, r.z)
        };
        let scale = (self.is_scaled != 0).then(|| Matrix::scale(self.scale));
        let origin = self.origin;
        self.place = if origin.x != 0.0 || origin.y != 0.0 || origin.z != 0.0 {
            let mut m = turned.mul_43(&Matrix::translate(origin.neg()));
            if let Some(scale) = scale {
                m = scale.mul_43(&m);
            }
            Matrix::translate(self.position).mul_43(&m)
        } else {
            let m = Matrix { c: self.position, ..turned };
            scale.map_or(m, |scale| m.mul_43(&scale))
        };
    }
}

/// `load_attach_position`: the same for something worn. Its angles are in radians.
pub fn hung(angles: Vec3, position: Vec3) -> Matrix {
    Matrix { c: position, ..Matrix::from_hpb(angles.x, angles.y, angles.z) }
}

/// Where something is in the world: `bone` is that of its parent, if it hangs on one.
pub fn placed(parent: &Matrix, bone: Option<&Matrix>, offset: &Matrix) -> Matrix {
    bone.map_or(*parent, |bone| parent.mul_43(bone)).mul_43(offset)
}

/// `AttachmentCallback`: the same, but multiplied in another order, which rounds in another way.
pub fn worn(owner: &Matrix, bone: &Matrix, offset: &Matrix) -> Matrix {
    owner.mul_43(&bone.mul_43(offset))
}

/// The light and the screen of an attachment
pub fn seen(world: &Matrix, bone: &Matrix, offset: Option<&Matrix>) -> Matrix {
    let m = world.mul(bone);
    offset.map_or(m, |offset| m.mul_43(offset))
}

/// `spatial_update`: whether it has to be put to another place in the tree of the level. The middle is
/// in the model and what the tree knows is in the world, so it nearly always has to. Kept.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Moves {
    pub position: Vec3,
    pub has_last: u32,
    pub last: Vec3,
    pub middle: Vec3,
    pub known_middle: Vec3,
    pub radius: f32,
    pub known_radius: f32,
    pub eps_position: f32,
    pub eps_radius: f32,
    /// Answers
    pub is_same_place: u32,
    pub moves: u32,
}

impl Moves {
    pub fn decide(&mut self) {
        let is_same_place = self.has_last != 0 && self.last.similar(self.position, self.eps_position);
        self.is_same_place = is_same_place as u32;
        self.moves = (!is_same_place
            || !similar(self.radius, self.known_radius, self.eps_radius)
            || !self.middle.similar(self.known_middle, self.eps_position)) as u32;
    }
}

/// `fmaxf`
fn largest(v: Vec3) -> f32 {
    v.x.max(v.y.max(v.z))
}

/// `spatial_move`: the ball around it in the world.
pub fn bounds(world: &Matrix, scale: Vec3, model: &Sphere) -> Sphere {
    Sphere { p: world.transform_tiny(model.p), r: model.r * largest(scale) }
}

/// `update_visbox`: what is seen of something grows by what hangs on it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Grown {
    pub other: Box3,
    pub bone: Matrix,
    pub offset: Matrix,
    /// Answers. The box is a question too.
    pub all: Box3,
    pub ball: Sphere,
}

impl Grown {
    pub fn decide(&mut self) {
        let other = self.other.xform(&self.bone.mul(&self.offset));
        self.all = self.all.merge(&other);
        let (p, r) = self.all.sphere();
        self.ball = Sphere { p, r };
    }
}

/// `Center`: some models say that their middle is very far away.
pub fn middle(p: Vec3) -> Vec3 {
    let is_far = p.x.abs() > 1e4 || p.y.abs() > 1e4 || p.z.abs() > 1e4;
    if !p.is_valid() || is_far { Vec3::ZERO } else { p }
}

pub fn angles(m: &Matrix, in_degrees: bool) -> Vec3 {
    let (h, p, b) = m.hpb();
    let angles = Vec3::new(h, p, b);
    if in_degrees { angles.mul(180.0 / PI) } else { angles }
}

/// `motion_length`, in ms
pub fn motion_length(length: f32, speed: f32, by: f32) -> u32 {
    i_floor(0.5 + 1000.0 * length / (speed * by)) as u32
}

/// `AddToParentShell`: physics can't do with a place that is scaled.
pub fn unscaled(m: &Matrix) -> Matrix {
    Matrix { i: m.i.normalize(), j: m.j.normalize(), k: m.k.normalize(), ..*m }
}

/// The kinds of [`Shape`] and [`Solid`]. `SBoneShape::EShapeType`
pub const BOX: u32 = 1;
pub const SPHERE: u32 = 2;
pub const CYLINDER: u32 = 3;

/// `AddToParentShell`: one shape that becomes part of the body it hangs on.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Solid {
    /// [`BOX`], [`SPHERE`], [`CYLINDER`] or something else, and only the sizes of that one are there.
    pub kind: u32,
    /// With that of all it hangs on. Only boxes and places get that. Kept.
    pub scale: Vec3,
    pub own_scale: Vec3,
    pub center: Vec3,
    pub mass_center: Vec3,
    /// Answers. The sizes are questions too.
    pub size: Vec3,
    pub radius: f32,
    pub height: f32,
    pub place: Vec3,
}

/// Boxes of bones have y and z the other way round.
fn swapped(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.z, v.y)
}

impl Solid {
    pub fn decide(&mut self) {
        let own = self.own_scale;
        match self.kind {
            BOX => self.size = self.size.mul_v(swapped(self.scale)),
            SPHERE => self.radius *= largest(own),
            CYLINDER => {
                self.radius *= own.x.max(own.y);
                self.height *= own.z;
            }
            _ => {}
        }
        self.place = self.center.mul_v(self.scale).sub(self.mass_center);
    }
}

/// `BoneShape`: the shape of a bone, for scripts.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shape {
    /// [`BOX`], [`SPHERE`] or [`CYLINDER`], and only that one is there.
    pub kind: u32,
    pub scale: Vec3,
    pub bone: Matrix,
    pub world: Matrix,
    /// Then it is told where the shape is seen from `owner`.
    pub is_local: u32,
    pub owner: Matrix,
    /// Answers. The shapes are questions too.
    pub cube: Obb,
    pub ball: Sphere,
    pub cylinder: Cylinder,
    pub place: Matrix,
}

impl Shape {
    pub fn decide(&mut self) {
        let mut bone = self.world.mul_43(&self.bone);
        if self.is_local != 0 {
            bone = self.owner.invert().mul_43(&bone);
        }
        let scale = self.scale;
        let is_scaled = scale.x != 1.0 || scale.y != 1.0 || scale.z != 1.0;
        let back = Vec3::splat(1.0).div_v(scale);
        match self.kind {
            BOX => {
                self.cube = self.cube.transform(&bone);
                if is_scaled {
                    self.cube.halfsize = self.cube.halfsize.mul_v(swapped(scale));
                    let axes = &mut self.cube.rotate;
                    (axes.i, axes.j, axes.k) = (axes.i.mul_v(back), axes.j.mul_v(back), axes.k.mul_v(back));
                }
                self.place = self.cube.xform();
            }
            SPHERE => {
                self.ball.p = bone.transform_tiny(self.ball.p);
                self.ball.r *= largest(scale);
                self.place = bone;
            }
            CYLINDER => {
                let c = &mut self.cylinder;
                let (k, i) = c.direction.orthonormal_basis();
                let mut place = bone.mul_43(&Matrix::from_axes(i, c.direction, k, c.center));
                if is_scaled {
                    c.height *= scale.z;
                    c.radius *= scale.x.max(scale.y);
                    (place.i, place.j, place.k) = (place.i.mul_v(back), place.j.mul_v(back), place.k.mul_v(back));
                }
                c.center = bone.transform_tiny(c.center);
                c.direction = bone.transform_dir(c.direction);
                self.place = place;
            }
            _ => {}
        }
    }
}

/// `process_if_exists_deg2rad`: upgrades add degrees to an angle in radians.
pub fn more_degrees(angle: f32, degrees: f32) -> f32 {
    angle + deg2rad(degrees)
}

/// From the time of a shot to shots in a minute, and back.
pub fn per_minute(x: f32) -> f32 {
    60.0 / x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_around_its_origin() {
        let mut o = Offset {
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation: Vec3::new(90.0, 0.0, 0.0),
            origin: Vec3::new(0.5, 0.0, 0.0),
            scale: Vec3::splat(2.0),
            is_scaled: 1,
            place: Matrix::IDENTITY,
        };
        o.decide();
        assert!(o.place.transform_tiny(o.origin).similar(o.position, 1e-5));
        o.origin = Vec3::ZERO;
        o.decide();
        assert!(o.place.c == o.position && (o.place.i.magnitude() - 2.0).abs() < 1e-5);
    }
}
