//! Objects that can break: what `CPHFracturesHolder`, `CPHShellSplitterHolder` and `CPHJointDestroyInfo` have, and what they do in a
//! step of the world. When something breaks, and the arithmetic of it, is in `breaking.rs`.
//!
//! * [`PartFractures`]: a part has them if it can break between its shapes
//! * [`Places`]: all places where an object can break, inside a part or at a joint
//!
//! What becomes of the object then is in `splitting.rs`.

use super::breaking::*;
use super::contacts::xr_rs_ph_feedback;
use super::geometry::GameShape;
use super::joints::GameJoint;
use super::objects::{xr_rs_ph_updated_set, Own, Updated};
use super::ode::bodies::{dBodyGetJoint, dBodyGetNumJoints, dBodyIsEnabled};
use super::ode::joints::{contact_of, dJointGetData, dJointSetFeedback};
use super::ode::mass;
use super::ode::objects::{Body, Feedback, Joint, Known};
use super::ode::shapes::retrieve;
use super::ode::spaces::Geom;
use super::parts::{xr_rs_ph_part_shown_place, Part};
use super::shapes::own_data;
use super::shells::{flag, Shell};
use super::world::world;
use crate::math::Vec3;
use std::collections::BTreeMap;

/// `CPHFracturesHolder`
#[derive(Default)]
pub struct PartFractures {
    /// Parents first
    pub(super) list: Vec<Fracture>,
    /// Hits since the last step
    pub(super) impacts: Vec<Impact>,
    has_breaks: bool,
}

/// `CPHJointDestroyInfo`: a joint has one if it can break
pub struct JointStrength {
    /// What the last step did to the joint. ODE has a pointer to it.
    pub(super) feedback: Feedback,
    /// The square of the force that it takes
    sqr_strength: f32,
    /// The numbers after the last part and joint that hang on it
    pub(super) end_element: u16,
    pub(super) end_joint: u16,
}

impl JointStrength {
    pub(super) fn new(force: f32) -> JointStrength {
        JointStrength { feedback: Feedback::default(), sqr_strength: force * force, end_element: 0, end_joint: 0 }
    }
}

unsafe fn joints_of(body: *mut Body) -> impl Iterator<Item = *mut Joint> {
    (0..dBodyGetNumJoints(body)).map(move |i| dBodyGetJoint(body, i))
}

unsafe fn is_contact(joint: *const Joint) -> bool {
    matches!((*(*joint).kind).known, Known::Contact | Known::SpecialContact)
}

impl Part {
    /// Whether a shape is one of this part that comes off with `split`
    unsafe fn comes_off(&self, split: &Split, shape: *mut Geom) -> bool {
        let shape = retrieve(shape);
        if (*shape).data.is_null() {
            return false;
        }
        let at = own_data(shape).element;
        (split.start_geom..split.end_geom).contains(&at) && (*self.shapes).shape(at) == Some(shape)
    }

    /// What joints and contacts do to the part if it breaks there
    unsafe fn loads(&mut self, split: &Split) -> Vec<Load> {
        let mut loads = Vec::new();
        for joint in joints_of(self.body) {
            let mut at = Vec3::ZERO;
            let on_second = if is_contact(joint) {
                let (place, shapes) = contact_of(joint);
                at = place;
                self.comes_off(split, shapes[0]) || self.comes_off(split, shapes[1])
            } else {
                let Some(joint) = dJointGetData(joint).cast::<GameJoint>().as_ref() else {
                    continue; // not one of an object
                };
                let [first, second] = joint.parts;
                xr_rs_ph_part_shown_place(&mut *second, &mut at);
                let hangs_here = !joint.first_shape.is_null() && std::ptr::eq(first, self);
                let shape = if hangs_here { (*joint.first_shape).number() } else { NONE };
                shape < (*self.shapes).count() && (split.start_geom..split.end_geom).contains(&shape)
            };
            let feedback = &*(*joint).feedback;
            let [x, y, z, _] = if (*joint).node[1].body == self.body { feedback.force2 } else { feedback.force1 };
            loads.push(Load { force: Vec3::new(x, y, z), at, on_second: on_second.into() });
        }
        loads
    }

    /// `CPHFracturesHolder::PhDataUpdate`. Fractures that are broken already are strained again.
    unsafe fn breaks(&mut self) -> bool {
        let w = &*world();
        let body = &*self.body;
        let [x, y, z, _] = body.pos;
        let PartFractures { list, impacts, has_breaks } = &mut *self.fractures;
        for f in list {
            let strain = Strain {
                position: Vec3::new(x, y, z),
                rotation: &body.r,
                inverse_inertia: &body.inverse_inertia,
                first: &f.first,
                second: &f.second,
                loads: &self.loads(&f.split),
                impacts,
                geoms: [f.split.start_geom, f.split.end_geom],
                gravity: w.gravity,
                weapon_factor: *(*w.settings).weapon_factor,
                common_factor: *(*w.settings).common_factor,
                mass: self.mass.mass,
            };
            if let Some(broken) = cracks(&strain, &f.strength) {
                f.strength = broken;
                f.is_broken = true;
            }
            *has_breaks |= f.is_broken;
        }
        if !*has_breaks {
            impacts.clear();
        }
        *has_breaks
    }
}

/// What a `CPHShellSplitterHolder` has
pub struct Places {
    pub(super) updated: Updated,
    pub(super) shell: *mut Shell,
    /// `m_unbreakable`
    pub(super) is_blocked: bool,
    pub(super) has_breaks: bool,
    /// In the order of the parts and joints
    pub(super) list: Vec<Splitter>,
    /// The shape of each bone, from when the object was made
    pub(super) shapes: BTreeMap<u16, *mut GameShape>,
}

/// The entry before which something is, from the end
pub(super) fn last_broken<T>(list: &[T], before: usize, is_broken: impl Fn(&T) -> bool) -> Option<usize> {
    list[..list.len().min(before)].iter().rposition(is_broken)
}

impl PartFractures {
    /// `AddImpact`
    pub(super) fn hit(&mut self, impact: Impact) {
        self.impacts.push(impact);
    }

    /// `DistributeAdditionalMass`: the part gets another shape. A fracture that has no end yet has it behind it.
    pub(super) fn add_mass(&mut self, more: &Mass) {
        for f in &mut self.list {
            mass::add(if f.split.end_geom == NONE { &mut f.second } else { &mut f.first }, more);
        }
    }

    /// `SubFractureMass`: the part has broken at fracture `at`.
    pub(super) fn lose_mass(&mut self, at: usize) {
        let broken = self.list[at];
        for (i, f) in self.list.iter_mut().enumerate().filter(|&(i, _)| i != at) {
            assert!(f.split.start_geom != broken.split.start_geom, "fractures {at} and {i} are the same");
            match mass_to_take(&broken.split, &f.split) {
                MassToTake::SecondFromSecond => mass::sub(&mut f.second, &broken.second),
                MassToTake::SecondFromFirst => mass::sub(&mut f.first, &broken.second),
                MassToTake::FirstFromFirst => mass::sub(&mut f.first, &broken.first),
                MassToTake::Odd => panic!("fractures {at} and {i} overlap"),
            }
        }
    }

    /// `PassEndFractures`: the fractures inside what comes off at fracture `from` leave with it, and that one is used up.
    pub(super) fn leave_with(&mut self, from: usize) -> PartFractures {
        let to = leave_with_part(&mut self.list, from);
        PartFractures { list: self.list.drain(from..to).skip(1).collect(), ..Default::default() }
    }
}

static OWN: Own = Own { tune: |p| unsafe { (*p.cast::<Places>()).tune() }, update: |p| unsafe { (*p.cast::<Places>()).strain() }, forget: |_, _| {} };

impl Places {
    /// None yet
    pub(super) unsafe fn new(shell: *mut Shell) -> *mut Places {
        let places = Box::into_raw(Box::new(Places {
            updated: Updated::of(&OWN),
            shell,
            is_blocked: false,
            has_breaks: false,
            list: Vec::new(),
            shapes: BTreeMap::new(),
        }));
        (*places).updated.game = places.cast();
        places
    }

    /// `Activate`: strained from the next step on
    pub(super) unsafe fn wake(&mut self) {
        if self.is_blocked {
            return;
        }
        xr_rs_ph_updated_set(&mut self.updated, true);
        if (*self.shell).is(flag::ACTIVE) {
            self.tune();
        }
    }

    pub(super) unsafe fn sleep(&mut self) {
        xr_rs_ph_updated_set(&mut self.updated, false);
    }

    /// `PhTune`: before a step. All that pulls at a part that can break has to say how much.
    unsafe fn tune(&self) {
        let parts = &(*self.shell).parts;
        for s in self.list.iter().filter(|s| s.kind == INSIDE) {
            for joint in joints_of((*parts[s.element as usize]).body) {
                let own = dJointGetData(joint).cast::<GameJoint>();
                if is_contact(joint) || own.is_null() || (*own).strength.is_none() {
                    dJointSetFeedback(joint, xr_rs_ph_feedback());
                }
            }
        }
    }

    /// `PhDataUpdate`: after a step. A part that sleeps ends it for all that come behind it, as in the C++.
    unsafe fn strain(&mut self) {
        let shell = &*self.shell;
        for s in &mut self.list {
            let breaks = if s.kind == INSIDE {
                let part: *mut Part = shell.parts[s.element as usize];
                if dBodyIsEnabled((*part).body) == 0 {
                    break;
                }
                (*part).breaks()
            } else {
                let joint = (*shell.joints[s.joint as usize]).strength.as_ref().expect("a joint that can break");
                joint_breaks(&joint.feedback, joint.sqr_strength, *(*(*world()).settings).common_factor)
            };
            s.broken |= breaks;
            self.has_breaks |= s.broken;
        }
    }

    /// `FindRootGeom`: the number that the shape of a bone has in its part now
    pub(super) unsafe fn shape(&self, bone: u16) -> u16 {
        self.shapes.get(&bone).map_or(NONE, |&shape| (*shape).number())
    }

    /// `PassEndSplitters`: a run of parts and joints leaves for a new object. Gives all that stays or leaves its new numbers.
    pub(super) unsafe fn pass(&mut self, cut: &Cut, new: &mut Shell) {
        let old = &*self.shell;
        let all = |parts: &[*mut Part], is_new: bool| {
            for (i, &part) in parts.iter().enumerate() {
                for f in (*part).fractures.as_mut().into_iter().flat_map(|fractures| &mut fractures.list) {
                    cut.fracture((!is_new).then_some(i as u32), &mut f.split);
                }
            }
        };
        all(&old.parts, false);
        all(&new.parts, true);
        for (i, &joint) in old.joints.iter().enumerate() {
            if let Some(strength) = &mut (*joint).strength {
                cut.joint(i as u32, &mut strength.end_element, &mut strength.end_joint);
            }
        }
        let leaving = cut.splitters(&mut self.list);
        new.places().list.extend(self.list.drain(leaving));
    }
}
