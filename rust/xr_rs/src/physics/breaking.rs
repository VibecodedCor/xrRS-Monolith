//! Objects that break, ported from `src/xrPhysics`: when they do, and what the parts are called
//! afterwards.
//!
//! An object ("shell") is a list of bodies ("elements") held together by a list of joints. A body
//! has shapes ("geoms"), and may break between two of them: those places are its fractures. All of
//! them are stored parents first, so what comes off is a run of neighbours in each list, and a
//! fracture notes the runs that go with it: a [`Split`]. When a run leaves, every number after it
//! moves down, both in what stays and in what goes.
//!
//! * [`cracks`]: whether a body breaks at a fracture (`CPHFracture::Update`)
//! * [`joint_breaks`]: whether a joint does (`CPHJointDestroyInfo::Update`)
//! * [`leave_with_part`]: the fractures of a body that has lost a part (`PassEndFractures`)
//! * [`mass_to_take`]: which mass a fracture loses with that part (`SubFractureMass`)
//! * [`Cut`]: the numbers in a whole object that has lost a part (`PassEndSplitters`)
//! * [`leave_one_by_one`]: several parts coming off a body at once (`correct_diapasones`)
//!
//! Numbers are 16 bits and wrap around like the C++'s. [`NONE`] stands for "not there".

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::ode::objects::Feedback;
use crate::math::Vec3;
use std::ops::Range;

/// `u16(-1)`
pub const NONE: u16 = u16::MAX;

/// A 3x3 matrix of ODE: three rows of four numbers, the last one unused.
pub type Matrix3 = [f32; 12];

// ---- when things break -------------------------------------------------------------------

/// `torque_factor`: what the strength against twisting is multiplied with.
const TORQUE_FACTOR: f32 = 10_000_000.0;

/// `dMass`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mass {
    pub mass: f32,
    /// Fourth number unused
    pub center: [f32; 4],
    pub inertia: Matrix3,
}

/// What a joint or contact does to the body.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Load {
    pub force: Vec3,
    pub at: Vec3,
    /// 1 if it pulls at the part that would come off
    pub on_second: u32,
}

/// `SPHImpact`: a hit. Packed because the engine's vectors need no alignment.
#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Impact {
    pub force: Vec3,
    pub point: Vec3,
    pub geom: u16,
}

/// Everything [`cracks`] looks at.
pub struct Strain<'a> {
    pub position: Vec3,
    pub rotation: &'a Matrix3,
    pub inverse_inertia: &'a Matrix3,
    /// What stays and what comes off
    pub first: &'a Mass,
    pub second: &'a Mass,
    pub loads: &'a [Load],
    pub impacts: &'a [Impact],
    /// Shapes that come off: from, and the one after the last
    pub geoms: [u16; 2],
    pub gravity: f32,
    /// `phRigidBreakWeaponFactor`
    pub weapon_factor: f32,
    /// `phBreakCommonFactor`
    pub common_factor: f32,
    pub mass: f32,
}

/// The numbers of a fracture that change when it breaks. Before: how strong it is. After: what the
/// part that came off gets.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Strength {
    /// After: force
    pub position: Vec3,
    /// After: torque x
    pub force: f32,
    /// After: torque y
    pub torque: f32,
    /// After: torque z
    pub torque_z: f32,
}

#[inline(always)]
fn dot(a: &[f32], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `dMULTIPLY0_331`
#[inline]
pub fn transform(m: &Matrix3, v: Vec3) -> Vec3 {
    let v = [v.x, v.y, v.z];
    Vec3::new(dot(&m[0..], v), dot(&m[4..], v), dot(&m[8..], v))
}

/// `dMULTIPLY0_331` with the result written over the vector while it is still being read: the second
/// and third row already see new numbers. The engine does that, so no inertia is applied correctly
/// here, and the strengths in the game's files are tuned to it.
#[inline]
fn transform_in_place(m: &Matrix3, v: Vec3) -> Vec3 {
    let mut v = [v.x, v.y, v.z];
    v[0] = dot(&m[0..], v);
    v[1] = dot(&m[4..], v);
    v[2] = dot(&m[8..], v);
    Vec3::new(v[0], v[1], v[2])
}

/// `r * m * r^T`: an inertia tensor in the directions of the world.
pub fn to_world(m: &Matrix3, r: &Matrix3) -> Matrix3 {
    let mut half = [0.0; 12]; // m * r^T
    let mut out = [0.0; 12];
    for row in (0..12).step_by(4) {
        for column in 0..3 {
            half[row + column] = dot(&m[row..], [r[column * 4], r[column * 4 + 1], r[column * 4 + 2]]);
        }
    }
    for row in (0..12).step_by(4) {
        for column in 0..3 {
            out[row + column] = dot(&r[row..], [half[column], half[4 + column], half[8 + column]]);
        }
    }
    out
}

/// `CPHFracture::Update`: whether the body breaks now, and if so what its fracture turns into.
///
/// Kept from the C++: the twist of a hit on the part that stays counts for the other part, only hits
/// on the part that comes off are scaled by `weapon_factor`, and the weight of the part that stays
/// pulls at both.
pub fn cracks(s: &Strain, old: &Strength) -> Option<Strength> {
    let [cx, cy, cz, _] = s.first.center;
    let to_first = Vec3::new(cx, cy, cz);
    let [cx, cy, cz, _] = s.second.center;
    let to_second = Vec3::new(cx, cy, cz);

    let (mut first_force, mut first_torque) = (Vec3::ZERO, Vec3::ZERO);
    let (mut second_force, mut second_torque) = (Vec3::ZERO, Vec3::ZERO);
    for load in s.loads {
        let to_joint = load.at.sub(s.position);
        let (center, force, torque) = if load.on_second != 0 {
            (to_second, &mut second_force, &mut second_torque)
        } else {
            (to_first, &mut first_force, &mut first_torque)
        };
        *force = force.add(load.force);
        *torque = torque.add(to_joint.sub(center).cross(load.force));
    }
    for &Impact { force, point, geom } in s.impacts {
        if geom >= s.geoms[0] && geom < s.geoms[1] {
            let force = force.mul(s.weapon_factor);
            second_force = second_force.add(force);
            second_torque = second_torque.add(to_second.sub(point).cross(force));
        } else {
            first_force = first_force.add(force);
            second_torque = second_torque.add(to_first.sub(point).cross(force));
        }
    }
    let weight = Vec3::new(0.0, -s.gravity * s.first.mass, 0.0);
    first_force = first_force.add(weight);
    second_force = second_force.add(weight);

    let broken = |force: Vec3| {
        Some(Strength { position: force, force: second_torque.x, torque: second_torque.y, torque_z: second_torque.z })
    };

    let inverse = to_world(s.inverse_inertia, s.rotation);
    let first_inertia = to_world(&s.first.inertia, s.rotation);
    let second_inertia = to_world(&s.second.inertia, s.rotation);
    let twist = transform_in_place(&second_inertia, transform(&inverse, first_torque))
        .sub(transform_in_place(&first_inertia, transform(&inverse, second_torque)));
    if twist.magnitude() * s.common_factor > old.torque * TORQUE_FACTOR {
        return broken(second_force);
    }

    let pull = first_force.mul(s.second.mass).sub(second_force.mul(s.first.mass)).mul(1.0 / s.mass);
    let pull = pull.magnitude() * s.common_factor;
    if old.force < pull {
        return broken(second_force.mul(pull / old.force));
    }
    None
}

/// `CPHJointDestroyInfo::Update`. Torques are held against the strength for forces, as in the C++.
pub fn joint_breaks(feedback: &Feedback, sqr_strength: f32, common_factor: f32) -> bool {
    let limit = sqr_strength / common_factor;
    let Feedback { force1, torque1, force2, torque2 } = feedback;
    [force1, torque1, force2, torque2].into_iter().any(|v| dot(v, [v[0], v[1], v[2]]) > limit)
}

// ---- new numbers for the parts -----------------------------------------------------------

/// `CShellSplitInfo`: runs of bodies, joints and shapes that come off together. Each has the number
/// of its first and of the one after its last.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Split {
    pub start_element: u16,
    pub end_element: u16,
    pub start_joint: u16,
    pub end_joint: u16,
    pub start_geom: u16,
    pub end_geom: u16,
    pub bone: u16,
}

fn down(n: &mut u16, by: u16) {
    *n = n.wrapping_sub(by);
}

/// `CPHFracture`: a place where a body can break
#[derive(Clone, Copy)]
pub struct Fracture {
    /// What comes off
    pub split: Split,
    pub is_broken: bool,
    /// What stays and what comes off
    pub first: Mass,
    pub second: Mass,
    pub strength: Strength,
}

/// `PassEndFractures`: the shapes of fracture `from` leave the body for a new one, together with the
/// fractures inside. Gives all of them new numbers and returns the one after the last that leaves.
/// The fracture itself is used up and keeps its numbers.
pub fn leave_with_part(fractures: &mut [Fracture], from: usize) -> usize {
    let Split { start_geom: begin, end_geom: end, .. } = fractures[from].split;
    let gone = end.wrapping_sub(begin);
    for Fracture { split, .. } in &mut fractures[..from] {
        if split.end_geom > begin {
            down(&mut split.end_geom, gone);
        }
    }
    let behind = fractures[from + 1..].iter().take_while(|f| f.split.start_geom < end).count();
    let to = from + 1 + behind;
    for (i, Fracture { split, .. }) in fractures.iter_mut().enumerate().skip(from + 1) {
        let by = if i < to { begin } else { gone };
        down(&mut split.end_geom, by);
        down(&mut split.start_geom, by);
    }
    to
}

/// Which mass goes from which side of a fracture. 
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MassToTake {
    /// What came off, from the second part
    SecondFromSecond = 0,
    /// What came off, from the first part
    SecondFromFirst = 1,
    /// What stayed, from the first part
    FirstFromFirst = 2,
    /// The two fractures overlap. The engine stops.
    Odd = 3,
}

/// `SubFractureMass`: the body broke at `broken`. What another of its fractures loses.
pub fn mass_to_take(broken: &Split, other: &Split) -> MassToTake {
    if broken.start_geom > other.start_geom {
        if broken.end_geom <= other.end_geom {
            MassToTake::SecondFromSecond
        } else if broken.start_geom >= other.end_geom {
            MassToTake::SecondFromFirst
        } else {
            MassToTake::Odd
        }
    } else if broken.end_geom >= other.end_geom {
        MassToTake::FirstFromFirst
    } else if broken.end_geom <= other.start_geom {
        MassToTake::SecondFromFirst
    } else {
        MassToTake::Odd
    }
}

/// `CPHShellSplitter::splElement`
pub const INSIDE: i32 = 0;

/// `CPHShellSplitter`: a place where an object can break
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Splitter {
    pub broken: bool,
    /// [`INSIDE`] a body, or 1 at a joint
    pub kind: i32,
    pub element: u16,
    pub joint: u16,
}

/// A run of bodies and joints leaves an object for a new one.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub start_element: u16,
    pub end_element: u16,
    /// Both joint numbers can be [`NONE`].
    pub start_joint: u16,
    pub end_joint: u16,
    /// Bodies that are in the new object already
    pub new_elements: u16,
    /// 1 if the first joint is what broke, so it goes nowhere
    pub lost_joints: u16,
}

/// Where a body or joint is in the old object's list
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Before,
    Leaves,
    After,
}

impl Cut {
    /// What hangs on a part that comes off a body. The part is in the new object already.
    pub fn with_part(split: &Split) -> Cut {
        let &Split { start_element, end_element, start_joint, end_joint, .. } = split;
        Cut { start_element, end_element, start_joint, end_joint, new_elements: 1, lost_joints: 0 }
    }

    fn gone_elements(&self) -> u16 {
        self.end_element.wrapping_sub(self.start_element)
    }
    fn gone_joints(&self) -> u16 {
        self.end_joint.wrapping_sub(self.start_joint)
    }
    /// How far the numbers of what leaves move down
    fn passed_elements(&self) -> u16 {
        self.start_element.wrapping_sub(self.new_elements)
    }
    fn passed_joints(&self) -> u16 {
        self.start_joint.wrapping_add(self.lost_joints)
    }

    /// New numbers for a fracture of body number `element`, or of one that is in the new object
    /// already.
    pub fn fracture(&self, element: Option<u32>, f: &mut Split) {
        let place = match element {
            Some(i) if i < self.start_element as u32 => Place::Before,
            Some(i) if i >= self.end_element as u32 => Place::After,
            _ => Place::Leaves,
        };
        let elements = [&mut f.end_element, &mut f.start_element];
        let joints = [&mut f.end_joint, &mut f.start_joint];
        let (by_elements, by_joints) = match place {
            Place::Leaves => (self.passed_elements(), self.passed_joints()),
            _ => (self.gone_elements(), self.gone_joints()),
        };
        for n in elements {
            if place != Place::Before || *n >= self.end_element {
                down(n, by_elements);
            }
        }
        for n in joints {
            if place != Place::Before || *n >= self.end_joint {
                down(n, by_joints);
            }
        }
    }

    /// New numbers for the end of what hangs on joint number `joint`.
    pub fn joint(&self, joint: u32, end_element: &mut u16, end_joint: &mut u16) {
        if self.start_joint != NONE && joint < self.start_joint as u32 {
            if *end_element >= self.end_element {
                down(end_element, self.gone_elements());
            }
            if *end_joint >= self.end_joint {
                down(end_joint, self.gone_joints());
            }
        } else if self.end_joint != NONE && joint < self.end_joint as u32 {
            down(end_element, self.passed_elements());
            down(end_joint, self.passed_joints());
        } else {
            if *end_element > self.end_element {
                down(end_element, self.gone_elements());
            }
            if *end_joint > self.end_joint {
                down(end_joint, self.gone_joints());
            }
        }
    }

    /// New numbers for the places where the object can break. Returns which of them leave.
    pub fn splitters(&self, list: &mut [Splitter]) -> Range<usize> {
        // Whether a splitter is at or after that body or that joint
        let reaches = |s: &Splitter, element: u16, joint: u16| {
            if s.kind == INSIDE {
                s.element != NONE && s.element >= element
            } else {
                s.joint != NONE && s.joint >= joint
            }
        };
        let both_down = |s: &mut Splitter, elements: u16, joints: u16| {
            if s.element != NONE {
                down(&mut s.element, elements);
            }
            if s.joint != NONE {
                down(&mut s.joint, joints);
            }
        };

        let mut i = 0;
        while i < list.len() && !reaches(&list[i], self.start_element, self.start_joint) {
            let s = &mut list[i];
            if s.element != NONE && s.element > self.end_element {
                down(&mut s.element, self.gone_elements());
            }
            if s.joint != NONE && s.joint > self.end_joint {
                down(&mut s.joint, self.gone_joints());
            }
            i += 1;
        }
        let from = i;
        while i < list.len() && !reaches(&list[i], self.end_element, self.end_joint) {
            both_down(&mut list[i], self.passed_elements(), self.passed_joints());
            i += 1;
        }
        for s in &mut list[i..] {
            both_down(s, self.gone_elements(), self.gone_joints());
        }
        from..i
    }
}

/// `sub_diapasones`: the run `from..to` after the run `gone` has left it. False if `gone` reaches
/// outside.
fn leave_run(from: u16, to: &mut u16, gone: [u16; 2]) -> bool {
    if gone[0] == gone[1] || from == *to || *to <= gone[0] || *to == NONE {
        return true;
    }
    if gone[0] < from || gone[1] > *to {
        return false;
    }
    down(to, gone[1].wrapping_sub(gone[0]));
    true
}

/// `correct_diapasones`: the parts come off one after the other, so each has to do without those
/// that left before it. False if two parts overlap: the engine stops.
pub fn leave_one_by_one<T>(parts: &mut [(T, Split)]) -> bool {
    for i in 0..parts.len() {
        let gone = parts[i].1;
        for (_, split) in &mut parts[i + 1..] {
            if !leave_run(split.start_element, &mut split.end_element, [gone.start_element, gone.end_element])
                || !leave_run(split.start_joint, &mut split.end_joint, [gone.start_joint, gone.end_joint])
            {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geoms(start_geom: u16, end_geom: u16) -> Split {
        Split { start_geom, end_geom, ..Default::default() }
    }

    #[test]
    fn a_part_takes_the_fractures_inside_it() {
        // Shapes 2..6 leave; 3..5 is inside them, 1..6 around them, 7..8 behind them.
        let mass = Mass { mass: 0.0, center: [0.0; 4], inertia: [0.0; 12] };
        let strength = Strength { position: Vec3::ZERO, force: 0.0, torque: 0.0, torque_z: 0.0 };
        let mut f = [geoms(1, 6), geoms(2, 6), geoms(3, 5), geoms(7, 8)]
            .map(|split| Fracture { split, is_broken: false, first: mass, second: mass, strength });
        assert_eq!(leave_with_part(&mut f, 1), 3);
        assert_eq!(f.map(|f| f.split), [geoms(1, 2), geoms(2, 6), geoms(1, 3), geoms(3, 4)]);
    }

    #[test]
    fn a_joint_takes_its_bodies_along() {
        // Joint 1 breaks: bodies 2 and 3 and joint 2 leave, body 4 and joint 3 stay.
        let cut = Cut { start_element: 2, end_element: 4, start_joint: 1, end_joint: 3, new_elements: 0, lost_joints: 1 };
        let at = |element, joint| Splitter { broken: false, kind: 1, element, joint };
        let mut s = [at(1, 0), at(3, 2), at(4, 3)];
        assert_eq!(cut.splitters(&mut s), 1..2);
        assert_eq!(s, [at(1, 0), at(1, 0), at(2, 1)]);
    }

    #[test]
    fn a_strong_body_holds_and_a_weak_one_breaks() {
        let one = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let half = Mass { mass: 1.0, center: [0.0; 4], inertia: one };
        let load = [Load { force: Vec3::new(0.0, 100.0, 0.0), at: Vec3::ZERO, on_second: 1 }];
        let strain = Strain {
            position: Vec3::ZERO,
            rotation: &one,
            inverse_inertia: &one,
            first: &half,
            second: &half,
            loads: &load,
            impacts: &[],
            geoms: [1, 2],
            gravity: 0.0,
            weapon_factor: 1.0,
            common_factor: 1.0,
            mass: 2.0,
        };
        let strength = |force| Strength { position: Vec3::ZERO, force, torque: 1.0, torque_z: 0.0 };
        assert_eq!(cracks(&strain, &strength(50.0)), None);
        assert_eq!(cracks(&strain, &strength(25.0)).unwrap().position, Vec3::new(0.0, 200.0, 0.0));
    }
}
