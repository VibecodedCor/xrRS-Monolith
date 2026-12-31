//! An object is made from the bones of a model: `CPHShell::AddElementRecursive` and `PHShellBuildJoint.h`.
//!
//! A bone becomes a part of its own with a joint to the part above it, or, if it is fixed to that, one more shape of it. Where a bone
//! can break off, the numbers of all that hangs on it are kept: see `breaking.rs`. Parents come before their children in all lists.

#![allow(clippy::missing_safety_doc)] // All of it works on objects of C++ that point to each other.

use super::breaking::{Fracture, Split, Splitter, Strength, INSIDE, NONE};
use super::fractures::PartFractures;
use super::geometry::{xr_rs_ph_geoms_set_material, GameShape};
use super::joints::*;
use super::parts::{flag as part_flag, xr_rs_ph_part_weigh, Part, NO_MASS};
use super::shells::Shell;
use crate::graphics::hands as models;
use crate::collide_form::{kind, BoneShape};
use crate::graphics::skeleton::body::Bones;
use crate::math::scalar::similar;
use crate::math::{Matrix, Vec3, EPS};
use std::ptr::{null, null_mut};

/// `CPHShellSplitter::splJoint`
const AT_JOINT: i32 = 1;

/// `SJointLimit`
#[repr(C)]
#[derive(Clone, Copy)]
struct Limit {
    /// As they are in the file. Of a turn, [`Bone::low`] and [`Bone::high`] count.
    low: f32,
    high: f32,
    spring: f32,
    damping: f32,
}

/// `SJointIKData`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct JointData {
    kind: u32,
    limits: [Limit; 3],
    spring: f32,
    damping: f32,
    flags: u32,
    break_force: f32,
    break_torque: f32,
    friction: f32,
}

/// `EJointType`
mod hangs {
    pub const RIGID: u32 = 0;
    pub const CLOTH: u32 = 1;
    pub const JOINT: u32 = 2;
    pub const WHEEL: u32 = 3;
    pub const SLIDER: u32 = 5;
}

/// `SJointIKData::flBreakable`
const BREAKABLE: u32 = 1 << 0;

/// `XrRsPhBoneData`: a bone of the model
#[repr(C)]
pub struct Bone {
    /// Both need not be aligned.
    shape: *const BoneShape,
    joint: *const JointData,
    /// `get_bind_transform`: in its parent
    pub(super) bind: Matrix,
    pub(super) center: Vec3,
    pub(super) mass: f32,
    material: u16,
    /// `lo_limit`, `hi_limit`
    low: [f32; 3],
    high: [f32; 3],
}

impl Bone {
    pub(super) unsafe fn of(model: models::Bones, id: u16) -> Bone {
        let (joint, mass, center) = models::physics(model, id);
        let joint: *const JointData = joint.cast();
        let limits = (*joint).limits;
        Bone {
            shape: models::shape(model, id),
            joint,
            bind: *models::bind(model, id),
            center,
            mass,
            material: models::material(model, id),
            low: limits.map(|l| l.low),
            high: limits.map(|l| l.high),
        }
    }
}

const _: () = assert!(size_of::<JointData>() == 76 && size_of::<Bone>() == 128);

impl Bone {
    unsafe fn read(&self) -> (BoneShape, JointData) {
        (self.shape.read_unaligned(), self.joint.read_unaligned())
    }

    /// It has a part of its own, and is not fixed to the bone before.
    pub(super) unsafe fn stands_alone(&self) -> bool {
        let (shape, joint) = self.read();
        has_shape(&shape) && joint.kind != hangs::RIGID
    }
}

/// `shape_is_physic`
fn has_shape(shape: &BoneShape) -> bool {
    shape.kind != kind::NONE && !shape.is_no_physics()
}

/// What becomes of a bone
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Becomes {
    Nothing,
    ShapeOfRoot,
    NewPart,
}

fn becomes(has_root: bool, has_shape: bool, is_rigid: bool) -> Becomes {
    match (has_root, has_shape, is_rigid) {
        (true, false, _) => Becomes::Nothing,
        (true, true, true) => Becomes::ShapeOfRoot,
        _ => Becomes::NewPart,
    }
}

const AXES: [Vec3; 3] = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)];

/// Makes the joint between two parts as the bone of the second one says
struct Hinges<'a> {
    bone: &'a Bone,
    data: &'a JointData,
    world: &'a Springs,
}

impl Hinges<'_> {
    unsafe fn new_joint(&self, shell: &Shell, kind: i32, parts: [*mut Part; 2]) -> &'static mut GameJoint {
        let j = &mut *((*shell.game).new_joint)(kind, (*parts[0]).face, (*parts[1]).face);
        xr_rs_ph_joint_hold(j, SECOND, 0.0, 0.0, 0.0);
        xr_rs_ph_joint_springs(j, self.data.spring, self.data.damping, self.world);
        j
    }

    unsafe fn aim(&self, j: &mut GameJoint, along: Vec3, axis: i32) {
        xr_rs_ph_joint_aim(j, SECOND, along.x, along.y, along.z, axis);
    }

    /// `SetJointLimit`: `axis` gets limit `which` of the bone.
    unsafe fn limit(&self, j: &mut GameJoint, which: usize, axis: i32) {
        let limit = &self.data.limits[which];
        xr_rs_ph_joint_limits(j, self.bone.low[which], self.bone.high[which], axis);
        xr_rs_ph_joint_axis_springs(j, limit.spring, limit.damping, axis, self.world);
    }

    /// `BuildGenericJoint`: a hinge if it can turn around one axis only
    unsafe fn turning(&self, shell: &Shell, parts: [*mut Part; 2]) -> &'static mut GameJoint {
        let stuck = self.data.limits.map(|limit| similar(limit.low, limit.high, EPS));
        let around = match stuck {
            [true, true, _] => 2,
            [true, false, true] => 1,
            [false, true, true] => 0,
            _ => {
                let j = self.new_joint(shell, CONTROL, parts);
                let limits = match stuck {
                    [false, true, _] => [2, 1, 0],
                    [false, false, true] => [0, 2, 1],
                    _ => [2, 0, 1],
                };
                // ODE finds the second axis itself.
                self.aim(j, AXES[limits[0]], 0);
                self.aim(j, AXES[limits[2]], 2);
                for (axis, &which) in (0..).zip(&limits) {
                    self.limit(j, which, axis);
                }
                return j;
            }
        };
        let j = self.new_joint(shell, HINGE, parts);
        self.aim(j, AXES[around], 0);
        self.limit(j, around, 0);
        j
    }

    /// `BuildJoint`
    unsafe fn hang(&self, shell: &Shell, parts: [*mut Part; 2]) -> *mut GameJoint {
        let j = match self.data.kind {
            hangs::CLOTH => self.new_joint(shell, BALL, parts),
            hangs::JOINT => self.turning(shell, parts),
            hangs::WHEEL => {
                let j = self.new_joint(shell, WHEEL, parts);
                self.aim(j, AXES[0], 0);
                self.aim(j, AXES[2], 1);
                self.limit(j, 0, 0);
                j
            }
            hangs::SLIDER => {
                let j = self.new_joint(shell, SLIDER, parts);
                let slides = &self.data.limits[0];
                xr_rs_ph_joint_limits(j, slides.low, slides.high, 0);
                xr_rs_ph_joint_axis_springs(j, slides.spring, slides.damping, 0, self.world);
                self.limit(j, 1, 1);
                j
            }
            _ => return null_mut(),
        };
        xr_rs_ph_joint_motor(j, false, self.data.friction, -1);
        xr_rs_ph_joint_motor(j, true, 0.0, -1);
        j
    }
}

/// The last shape of a part
unsafe fn last_shape(part: *mut Part) -> Option<*mut GameShape> {
    let shapes = &*(*part).shapes;
    shapes.count().checked_sub(1).and_then(|last| shapes.game_shape(last))
}

impl Shell {
    fn part_count(&self) -> u16 {
        self.parts.len() as u16
    }

    fn joint_count(&self) -> u16 {
        self.joints.len() as u16
    }

    /// Of the model
    pub(super) unsafe fn bone_data(&self, id: u16) -> Bone {
        let mut bone = std::mem::MaybeUninit::uninit();
        ((*self.game).bone_data)(self.face, id, bone.as_mut_ptr());
        bone.assume_init()
    }

    /// `AddElementRecursive`. `root`: the part that the bone hangs on, `number` in the list. `parent`: the pose of its parent
    unsafe fn add_bone(&mut self, bones: &Bones, root: *mut Part, id: u16, parent: &Matrix, number: u16, world: &Springs) {
        let game = &*self.game;
        let bone = &self.bone_data(id);
        let pose = parent.mul_43(&bone.bind);
        if !bones.is_seen(id) {
            for child in bones.below(id) {
                self.add_bone(bones, root, child, &pose, number, world);
            }
            return;
        }

        let (shape, data) = bone.read();
        let has_shape = has_shape(&shape);
        let is_rigid = data.kind == hangs::RIGID;
        let breaks = data.flags & BREAKABLE != 0 && !root.is_null() && (has_shape || !is_rigid);
        let becomes = becomes(!root.is_null(), has_shape, is_rigid);

        let (mut part, mut joint, mut number, mut fracture) = (root, null_mut(), number, None);
        let mut place = 0;
        match becomes {
            Becomes::Nothing => {}
            Becomes::ShapeOfRoot => {
                let root = &mut *root;
                let offset = (*root.pose).invert().mul_43(&pose);
                let new = breaks.then(|| {
                    assert!(id < 64, "ower 64 bones in breacable are not supported");
                    Fracture {
                        split: Split {
                            start_element: self.part_count(),
                            start_joint: self.joint_count(),
                            start_geom: (*root.shapes).count(),
                            end_geom: NONE,
                            bone: id,
                            ..Default::default()
                        },
                        is_broken: false,
                        first: root.mass,
                        second: NO_MASS,
                        strength: Strength { position: offset.c, force: data.break_force, torque: data.break_torque, torque_z: 0.0 },
                    }
                });
                (game.add_shape)(root.face, bone.shape, &offset);
                let more = root.add_bone_mass(&shape, &offset, bone.center, bone.mass);
                fracture = new.map(|mut new| {
                    super::ode::mass::add(&mut new.second, &more);
                    root.fractures().add(new)
                });
            }
            Becomes::NewPart => {
                let new = &mut *(game.new_part)(id);
                *new.pose = pose;
                xr_rs_ph_geoms_set_material(&mut *new.shapes, bone.material);
                new.set_flag(part_flag::HAS_PARENT, !root.is_null());
                if has_shape {
                    (game.add_shape)(new.face, bone.shape, null());
                    xr_rs_ph_part_weigh(new, bone.mass, false, &bone.center);
                }
                number = self.part_count();
                part = new;
                self.add_part(part);
                if !root.is_null() {
                    joint = Hinges { bone, data: &data, world }.hang(self, [root, part]);
                }
                if let Some(j) = joint.as_mut() {
                    j.find_shape();
                    j.bone = id;
                    self.add_joint(j);
                    if breaks {
                        let at = Splitter { broken: false, kind: AT_JOINT, element: self.part_count() - 1, joint: self.joint_count() - 1 };
                        self.places().list.push(at);
                        xr_rs_ph_joint_set_breakable(j, data.break_force);
                    }
                }
                place = self.places().list.len();
            }
        }

        let last = last_shape(part);
        if let Some(last) = last {
            if has_shape {
                (*last).belong_to_bone(id, &shape);
            }
            self.places().shapes.entry(id).or_insert(last);
        }

        for child in bones.below(id) {
            self.add_bone(bones, part, child, &pose, number, world);
        }

        // All that has come since then hangs on this bone.
        let (parts, joints) = (self.part_count(), self.joint_count());
        if let Some(fracture) = fracture {
            let end_geom = (*(*part).shapes).count();
            let split = &mut (*part).fractures().list[fracture].split;
            (split.end_geom, split.end_element, split.end_joint) = (end_geom, parts, joints);
        } else if let Some(strength) = joint.as_mut().and_then(|j| j.strength.as_mut()) {
            (strength.end_element, strength.end_joint) = (parts, joints);
        }
        if becomes == Becomes::NewPart && !(*part).fractures.is_null() {
            let at = Splitter { broken: false, kind: INSIDE, element: number, joint: number.wrapping_sub(1) };
            self.places().list.insert(place, at);
        }
    }

    /// `ClearBreakInfo`, if there is no place where it can break
    unsafe fn cannot_break(&mut self) {
        for &part in &self.parts {
            (*part).drop_fractures();
        }
        for &joint in &self.joints {
            (*joint).strength = None;
        }
        self.drop_places();
    }
}

impl GameJoint {
    /// `SetJointRootGeom`: it hangs on the shape at the last fracture of its first part.
    unsafe fn find_shape(&mut self) {
        let first = &*self.parts[0];
        if let Some(fractures) = first.fractures.as_ref() {
            let last = fractures.list.last().expect("a part that can break has a fracture");
            self.first_shape = (*first.shapes).game_shape(last.split.start_geom).expect("a fracture has a shape");
        }
    }
}

impl PartFractures {
    /// `AddFracture`: gives its number.
    fn add(&mut self, fracture: Fracture) -> usize {
        self.list.push(fracture);
        self.list.len() - 1
    }
}

/// `build_FromKinematics`
pub(crate) unsafe fn xr_rs_ph_shell_build(s: &mut Shell, world: &Springs) {
    let bones = &*((*s.game).bones)(s.face);
    s.places();
    s.add_bone(bones, null_mut(), bones.root(), &Matrix::IDENTITY, 0, world);
    if s.places().list.is_empty() {
        s.cannot_break();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bones_become_parts() {
        assert_eq!(becomes(false, false, true), Becomes::NewPart);
        assert_eq!(becomes(true, false, true), Becomes::Nothing);
        assert_eq!(becomes(true, false, false), Becomes::Nothing);
        assert_eq!(becomes(true, true, true), Becomes::ShapeOfRoot);
        assert_eq!(becomes(true, true, false), Becomes::NewPart);
    }
}
