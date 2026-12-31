//! An object breaks apart: `SplitProcess` of `CPHShell`, `CPHShellSplitterHolder` and `CPHFracturesHolder`. What comes off becomes a
//! new object, with the parts and joints that hang on it.
//!
//! Where it can break and when it does is in `fractures.rs`, the new numbers of what stays and leaves are in `breaking.rs`.

#![allow(clippy::missing_safety_doc)] // All of it works on objects of C++ that point to each other.

use super::bones::Pose;
use super::breaking::*;
use super::fractures::{last_broken, PartFractures};
use super::geometry::*;
use super::ode::bodies::{dBodySetPosition, dBodySetQuaternion};
use super::ode::shapes::{dSpaceAdd, dSpaceRemove};
use super::parts::{flag as part_flag, history, xr_rs_ph_part_set_pose, Part};
use super::shells::{flag, Shell};
use crate::math::{Matrix, Vec3};
use std::ffi::c_void;
use std::ptr::null_mut;

impl Part {
    /// `get_mc_kinematics`: mass and mass center of all bones whose shapes it has. None without a model
    unsafe fn mass_of_bones(&self) -> Option<(f32, Vec3)> {
        (*self.shell).bones()?;
        let shell = &*self.shell;
        let (mut mass, mut center) = (0.0, Vec3::ZERO);
        for i in 0..(*self.shapes).count() {
            let bone = shell.bone_data((*self.shapes).bone(i));
            mass += bone.mass;
            center = center.add(bone.center.mul(bone.mass));
        }
        Some((mass, center.mul(1.0 / mass)))
    }

    /// `SplitFromEnd`: makes a part of what comes off at fracture `at`.
    unsafe fn split_at(&mut self, at: usize) -> (*mut Part, Split) {
        let fractures = &mut *self.fractures;
        let split = fractures.list[at].split;
        fractures.lose_mass(at);

        let shell = &mut *self.shell;
        let new = &mut *((*shell.game).new_part)(split.bone);
        *new.pose = *self.pose;
        xr_rs_ph_geoms_pass(&mut *self.shapes, split.start_geom, split.end_geom, &mut *new.shapes);
        let bone = |id| self.bone(id, Pose::Now).expect("what can break has a model");
        let way = bone(split.bone).invert().mul_43(&bone(self.bone_id()));

        let density = self.mass.mass / (*self.shapes).volume;
        new.belong_to(shell);
        let own = self.pose_now();
        new.take_over(&way, new.mass_of_bones(), density);
        let pose = shell.now().mul_43(&own);
        xr_rs_ph_part_set_pose(new, &pose, history::NOWHERE);

        new.set_flag(part_flag::ACTIVE, true); // so that hits can move it
        for &hit in &fractures.impacts {
            new.hit_again(hit);
        }
        new.set_flag(part_flag::ACTIVE, false);
        new.fractures = Box::into_raw(Box::new(fractures.leave_with(at)));
        (new, split)
    }

    /// Everything that comes off this part now. It has no fractures any more if none is left.
    unsafe fn split(&mut self) -> Vec<(*mut Part, Split)> {
        let mut off = Vec::new();
        let mut before = usize::MAX;
        while let Some(at) = last_broken(&(*self.fractures).list, before, |f| f.is_broken) {
            off.push(self.split_at(at));
            before = at;
        }
        if (*self.fractures).list.is_empty() {
            self.drop_fractures();
        }
        off
    }

    /// `ClearDestroyInfo`
    pub(super) unsafe fn drop_fractures(&mut self) {
        if !self.fractures.is_null() {
            drop(Box::<PartFractures>::from_raw(self.fractures));
            self.fractures = null_mut();
        }
    }
}

impl Shell {
    unsafe fn new_like(&self) -> &'static mut Shell {
        let new = &mut *((*self.game).new_shell)();
        *new.pose = *self.pose;
        new
    }

    /// `InitNewShell`: the new object also does not collide with the others of its group.
    unsafe fn found(&self, new: &mut Shell) {
        new.make_space();
        (*new.object).join_group_of(&*self.object);
    }

    /// `PureActivate`
    unsafe fn activate(&mut self) {
        if self.is(flag::ACTIVE) {
            return;
        }
        self.flags |= flag::ACTIVE;
        // In the C++ its shapes went on leading to the object that it was part of, also when that was gone.
        for &part in &self.parts {
            xr_rs_ph_geoms_set_ph_object(&*(*part).shapes, (*self.object).game);
        }
        self.start_showing();
        self.wake();
        self.object_in_root = Matrix::IDENTITY;
        self.enter();
    }

    /// `PassEndElements`
    unsafe fn pass_parts(&mut self, from: u16, to: u16, new: &mut Shell) {
        let has_parent = !new.parts.is_empty();
        for (i, part) in self.parts.drain(from as usize..to as usize).enumerate() {
            let part = &mut *part;
            if i == 0 {
                part.set_flag(part_flag::HAS_PARENT, has_parent);
            }
            let shapes = &*part.shapes;
            if shapes.is_built && !shapes.space.is_null() {
                dSpaceRemove(self.space, shapes.space.cast());
                dSpaceAdd(new.space, shapes.space.cast());
            }
            part.belong_to(new);
            new.parts.push(part);
        }
    }

    /// `PassEndJoints`
    unsafe fn pass_joints(&mut self, from: u16, to: u16, new: &mut Shell) {
        for joint in self.joints.drain(from as usize..to as usize) {
            (*joint).belong_to(new);
            new.joints.push(joint);
        }
    }

    /// Nobody is told about contacts of the new object, and it is no object of the game yet.
    unsafe fn belong_to_nobody(&self) {
        if self.parts.first().is_some_and(|&part| !(*(*part).shapes).holder.is_null()) {
            for &part in &self.parts {
                xr_rs_ph_geoms_set_ref_object(&mut *(*part).shapes, null_mut());
            }
        }
    }

    unsafe fn forget_callbacks(&self) {
        for &part in &self.parts {
            xr_rs_ph_geoms_set_object_contact(&mut *(*part).shapes, None);
        }
        self.belong_to_nobody();
    }

    /// `SplitJoint`: a joint breaks. What hangs on it is a new object.
    unsafe fn split_joint(&mut self, at: usize) -> (*mut Shell, u16) {
        let new = self.new_like();
        new.object_in_root = self.object_in_root;
        let Splitter { element: start_element, joint: start_joint, .. } = (*self.places).list.remove(at);
        let joint = &*self.joints[start_joint as usize];
        let strength = joint.strength.as_ref().expect("a joint that can break");
        let (bone, end_element, end_joint) = (joint.bone, strength.end_element, strength.end_joint);

        let cut = Cut { start_element, end_element, start_joint, end_joint, new_elements: 0, lost_joints: 1 };
        (*self.places).pass(&cut, new);
        self.found(new);
        self.pass_parts(start_element, end_element, new);
        self.pass_joints(start_joint + 1, end_joint, new);
        new.belong_to_nobody();
        new.activate();
        self.delete_joint(start_joint as usize);
        new.forget_callbacks();
        (new, bone)
    }

    /// `ElementSingleSplit`: a new object of a part that has come off `source`, and all that hangs on it
    unsafe fn split_part(&mut self, part: &mut Part, split: &Split, source: *mut Part) -> *mut Shell {
        let new = self.new_like();
        for i in split.start_joint..split.end_joint {
            let joint = &mut *self.joints[i as usize];
            if joint.parts[0] != source {
                continue;
            }
            // Joints are made of parts that are where they are in the model.
            let second = &mut *joint.parts[1];
            let places = [&*part, &*second].map(|part| ((*part.body).pos, (*part.body).q));
            let poses = [&*part, &*second].map(|part| part.bone(part.bone_id(), Pose::Bind).expect("what can break has a model"));
            xr_rs_ph_part_set_pose(part, &poses[0], history::NOWHERE);
            xr_rs_ph_part_set_pose(second, &poses[1], history::NOWHERE);
            joint.hang_on(part);
            for (body, ([x, y, z, _], turn)) in [part.body, second.body].into_iter().zip(places) {
                dBodySetPosition(body, x, y, z);
                dBodySetQuaternion(body, &turn);
            }
        }

        if !part.fractures.is_null() {
            new.places().list.push(Splitter { broken: false, kind: INSIDE, element: 0, joint: NONE });
        }
        new.add_part(part);
        (*self.places).pass(&Cut::with_part(split), new);
        self.found(new);
        self.pass_parts(split.start_element, split.end_element, new);
        self.pass_joints(split.start_joint, split.end_joint, new);
        new.belong_to_nobody();
        self.activate_new(new);
        new.forget_callbacks();
        new
    }

    /// `AfterSetActive`: its parts get their poses from the model of this object, for the new one has none yet.
    unsafe fn activate_new(&self, new: &mut Shell) {
        if new.is(flag::ACTIVE) {
            return;
        }
        new.activate();
        for i in 0..new.parts.len() {
            let part = &mut *new.parts[i];
            if !part.is_active() {
                let pose = self.bone(part.bone_id(), Pose::Now).expect("what can break has a model");
                part.enter_as_drawn(pose);
            }
        }
    }
}

/// `SplitProcess`: all that is broken comes off. `came_off` is told of each new object, a `CPHShell`, and the bone at its root.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_split(
    s: &mut Shell,
    came_off: unsafe extern "C-unwind" fn(*mut c_void, *mut c_void, u16),
    out: *mut c_void,
) {
    if s.places.is_null() {
        return;
    }
    // From the end, for what hangs on something comes behind it.
    let mut before = usize::MAX;
    while let Some(at) = last_broken(&(*s.places).list, before, |place| place.broken) {
        before = at;
        let places = &mut *s.places;
        let place = places.list[at];
        if place.kind != INSIDE {
            let (new, bone) = s.split_joint(at);
            came_off(out, (*new).face, bone);
            continue;
        }
        let source = s.parts[place.element as usize];
        let mut off = (*source).split();
        assert!(leave_one_by_one(&mut off), "parts of a broken object overlap");
        for (i, (part, split)) in off.iter().enumerate() {
            let new = s.split_part(&mut **part, split, source);
            came_off(out, (*new).face, split.bone);
            // What comes off next has lost this one's parts and joints too. The C++ forgot that: once such a part broke again, it
            // looked for them behind the end of its lists.
            for (later, _) in &off[i + 1..] {
                for f in (**later).fractures.as_mut().into_iter().flat_map(|fractures| &mut fractures.list) {
                    Cut::with_part(split).fracture(Some(place.element.into()), &mut f.split);
                }
            }
        }
        if (*source).fractures.is_null() {
            places.list.remove(at);
        } else {
            places.list[at].broken = false;
        }
    }
    // The C++ went on tracing shapes that belong to a new object now, also when that was gone.
    let Shell { parts, traced, .. } = s;
    traced.retain(|&shape| parts.iter().any(|&part| (*(*part).shapes).has(shape)));

    (*s.places).has_breaks = false;
    if (*s.places).list.is_empty() {
        s.drop_places();
    }
}
