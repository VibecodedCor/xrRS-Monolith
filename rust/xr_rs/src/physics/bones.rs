//! An object and the bones of its model: `CPHShell` and `CPHElement`, as far as they set and read `CBoneInstance`.
//!
//! While an object is simulated, each bone that has a part gets its place from it: the model calls [`xr_rs_ph_bone_moved`] for it. The
//! bones without a part of their own only know which part they belong to.

#![allow(clippy::missing_safety_doc)] // All of it works on objects of C++ that point to each other.

use super::breaking::NONE;
use super::elements::bone_pose;
use super::holders::holders;
use super::parts::{flag as part_flag, history, xr_rs_ph_part_set_pose, xr_rs_ph_part_trace, Part};
use super::shells::{flag, xr_rs_ph_shell_explode, Shell};
use crate::graphics::animation::walk::Instance;
use crate::graphics::skeleton::body::Bones;
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// `bctPhysics`: the parameter of the callback is a `CPhysicsElement`, which begins where its `CPHElement` does.
pub(super) const PHYSICS: u32 = 1;

/// Where a `CPHElement` has its [`Part`]. The same for all
static PART_AT: AtomicUsize = AtomicUsize::new(0);

pub(super) fn know_where_parts_are(at: usize) {
    PART_AT.store(at, Relaxed);
}

pub(super) unsafe fn part_of(element: *mut c_void) -> *mut Part {
    element.cast::<u8>().add(PART_AT.load(Relaxed)).cast()
}

/// Its place comes from a part.
unsafe fn follows_part(bone: *const Instance) -> bool {
    Instance::calls(bone).is_some_and(|c| c as usize == xr_rs_ph_bone_moved as *const () as usize)
}

/// The part that a bone belongs to, or null
unsafe fn element_of(bone: *const Instance) -> *mut c_void {
    if (*bone).callback_type() == PHYSICS {
        (*bone).callback_param()
    } else {
        null_mut()
    }
}

/// `CPHShell::BonesCallback`: the bone goes where its part is. If the part has just begun, it goes where the bone is.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_bone_moved(bone: *mut Instance) {
    let part = &mut *part_of((*bone).callback_param());
    let shell = part.shell;
    if part.is(part_flag::ACTIVATING) {
        let now = *(*bone).transform();
        part.to_bone(&now, history::NOWHERE);
        part.set_flag(part_flag::ACTIVATING, false);
        if !part.is(part_flag::HAS_PARENT) {
            (*shell).root_is_at(&now);
        }
        Instance::set_overwrite(bone, true);
    }
    let mut pose = bone_pose(&*(*shell).pose, &*part.pose);
    let scale = (*shell).scale;
    if scale.x != 1.0 || scale.y != 1.0 || scale.z != 1.0 {
        pose = pose.mul_43(&Matrix::scale(scale));
    }
    Instance::put(bone, &pose);
}

/// Which pose of a bone
pub(super) enum Pose {
    /// `mTransform`: where it is
    Now,
    /// `LL_GetTransform`: the same, or where it would be if it were seen
    Known,
    /// `LL_GetBindTransform`: before anything moved it
    Bind,
}

impl Part {
    /// Of a bone in the model of its object, if it has one
    pub(super) unsafe fn bone(&self, id: u16, which: Pose) -> Option<Matrix> {
        (*self.shell).bone(id, which)
    }

    /// `ToBonePos`: to where its bone is in the model
    unsafe fn to_bone(&mut self, bone: &Matrix, history: i32) {
        let pose = (*(*self.shell).pose).mul_43(bone);
        *self.pose = pose;
        xr_rs_ph_part_set_pose(self, &pose, history);
        self.jump();
    }

    /// `AnimToVel`: see [`Part::follow`]. The bone is where the animation has it, not where this part has put it.
    unsafe fn follow_animation(&self, bones: &Bones, dt: f32, max_speed: f32, max_turn: f32) -> bool {
        let shell = &*self.shell;
        let id = self.bone_id();
        let bone = bones.at(id).expect("a part has a bone");
        let mut goal = *(*bone).transform();
        if Instance::calls(bone).is_some() {
            ((*shell.game).animated)(shell.face, id, &mut goal);
        }
        let object = (holders().pose)((*self.shapes).holder.cast());
        self.follow(&*object, &goal, dt, max_speed, max_turn)
    }
}

impl Shell {
    /// Those of its model, if it has one
    pub(super) unsafe fn bones(&self) -> Option<&Bones> {
        ((*self.game).bones)(self.face).as_ref()
    }

    pub(super) unsafe fn bone(&self, id: u16, which: Pose) -> Option<Matrix> {
        let bones = self.bones()?;
        let bone = bones.at(id)?;
        Some(match which {
            Pose::Known if !bones.is_seen(id) => *(*bone).hidden(),
            Pose::Now | Pose::Known => *(*bone).transform(),
            Pose::Bind => {
                let way: Vec<u16> = bones.up(id).collect();
                way.iter().rev().fold(Matrix::IDENTITY, |pose, &id| pose.mul_43(&self.bone_data(id).bind))
            }
        })
    }

    /// `SetObjVsShellTransform`: the root part is at `bone` in the model.
    unsafe fn root_is_at(&mut self, bone: &Matrix) {
        self.object_in_root = bone.invert();
        self.flags &= !flag::ACTIVATING;
    }

    /// `SetCallbacks`, if it has a model
    pub(super) unsafe fn tell_bones(&self) {
        let Some(bones) = self.bones() else { return };
        self.each(|part| Instance::set_callback(bones.of(part), PHYSICS, Some(xr_rs_ph_bone_moved), part.face, false));
        for id in 0..bones.count() {
            let bone = bones.first().add(id as usize);
            if Instance::calls(bone).is_some() && (*bone).callback_type() == PHYSICS {
                continue;
            }
            let above = bones.up(id).map(|id| element_of(bones.first().add(id as usize))).find(|element| !element.is_null());
            if let Some(element) = above.filter(|_| bones.is_seen(id)) {
                Instance::set_callback(bone, PHYSICS, None, element, false);
            }
        }
    }

    /// `ZeroCallbacks`: the bones move without it again.
    pub(super) unsafe fn leave_bones(&self) {
        let Some(bones) = self.bones() else { return };
        let mut left = vec![bones.root()];
        while let Some(id) = left.pop() {
            let bone = bones.first().add(id as usize);
            if (*bone).callback_type() == PHYSICS {
                Instance::set_callback(bone, 0, None, null_mut(), false);
            }
            left.extend(bones.below(id));
        }
    }

    /// `ResetCallbacksRecursive`: of a model whose parts have come from another one. `mask`: the bones that are told, `above`: the
    /// number of the part that the bone before belongs to
    unsafe fn tell_branch(&self, bones: &Bones, id: u16, above: u16, mask: u64) {
        let mut own = above;
        if mask >> (id & 63) & 1 != 0 {
            let bone = bones.first().add(id as usize);
            if above != NONE && !self.bone_data(id).stands_alone() {
                Instance::set_callback(bone, PHYSICS, None, (*self.parts[above as usize]).face, false);
            } else {
                own = own.wrapping_add(1);
                let part = *self.parts.get(own as usize).expect("Out of elements!!");
                Instance::set_callback(bone, PHYSICS, Some(xr_rs_ph_bone_moved), (*part).face, true);
            }
        }
        for child in bones.below(id) {
            self.tell_branch(bones, child, own, mask);
        }
    }

    /// `get_Element`: the `CPHElement` of a bone, or null
    unsafe fn element(&self, id: u16) -> *mut c_void {
        if self.is(flag::ACTIVE) {
            if let Some(bone) = self.bones().and_then(|bones| bones.at(id)) {
                if follows_part(bone) {
                    return element_of(bone);
                }
            }
        }
        self.parts.iter().find(|&&part| (*part).bone_id() == id).map_or(null_mut(), |&part| (*part).face)
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_shell.h -----------------------------------------------

/// `get_Element`
pub(crate) unsafe fn xr_rs_ph_shell_element(s: &Shell, id: u16) -> *mut c_void {
    s.element(id)
}

/// `get_PhysicsParrentElement`: that of the bone, or of the next one above it that has one. 0 and `BI_NONE` stand for bone 0 alone.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_element_above(s: &Shell, id: u16) -> *mut c_void {
    if id == 0 || id == NONE {
        return s.element(0);
    }
    let bones = s.bones().expect("it has a model");
    bones.up(id).map(|id| s.element(id)).find(|element| !element.is_null()).unwrap_or(null_mut())
}

/// What a bone that is seen has become: the `CPHElement` that has its shape, or that of the next bone above it with one. Null for a bone
/// that was hidden when the object was made.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_built(s: &Shell, id: u16) -> *mut c_void {
    let bones = s.bones().expect("it has a model");
    if id >= bones.count() || !bones.is_seen(id) {
        return null_mut();
    }
    let part = |id: u16| s.parts.iter().find(|&&part| (*part).bone_id() == id);
    bones.up(id).find_map(part).map_or(null_mut(), |&part| (*part).face)
}

pub(crate) unsafe fn xr_rs_ph_shell_tell_bones(s: &Shell) {
    s.tell_bones();
}

/// `ResetCallbacks`
pub(crate) unsafe fn xr_rs_ph_shell_tell_branch(s: &Shell, id: u16, mask: u64) {
    s.tell_branch(s.bones().expect("it has a model"), id, NONE, mask);
}

/// `EnabledCallbacks`: also, the animation leaves the bones that have a part alone.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_hold_bones(s: &Shell, is: bool) {
    if !is {
        s.leave_bones();
        return;
    }
    s.tell_bones();
    let bones = s.bones().expect("it has a model");
    s.each(|part| Instance::set_overwrite(bones.of(part), true));
}

/// `ForgetBone` of all its parts
pub(crate) unsafe fn xr_rs_ph_shell_forget_bones(s: &Shell) {
    s.each(|part| xr_rs_ph_part_forget_bone(part));
}

/// `ForgetBone`: its bone moves without it again.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_forget_bone(p: &Part) {
    let Some(bones) = (*p.shell).bones() else { return };
    let bone = bones.of(p);
    if (*bone).callback_type() == PHYSICS {
        Instance::set_callback(bone, 0, None, null_mut(), false);
    }
}

/// `SetBoneCallback`, if there is a model
pub(crate) unsafe fn xr_rs_ph_part_tell_bone(p: &Part) {
    if let Some(bones) = (*p.shell).bones() {
        Instance::set_callback(bones.of(p), PHYSICS, Some(xr_rs_ph_bone_moved), p.face, false);
    }
}

/// `ToAnimBonesPositions`: the parts go to where the bones are.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_to_bones(s: &Shell, history: i32) {
    let bones = s.bones().expect("it has a model");
    s.each(|part| {
        let bone = *(*bones.of(part)).transform();
        part.to_bone(&bone, history);
    });
}

/// `AnimToVelocityState`: whether all parts get there in time
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_follow(s: &Shell, dt: f32, max_speed: f32, max_turn: f32) -> bool {
    let bones = s.bones().expect("it has a model");
    let mut in_time = true;
    s.each(|part| in_time &= part.follow_animation(bones, dt, max_speed, max_turn));
    in_time
}

/// `applyImpulseTrace`: a hit at a point of a bone, which its part gets. `id`: null for the root part
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_trace(s: &Shell, point: &Vec3, dir: &Vec3, size: f32, id: Option<&u16>) {
    if !s.is(flag::ACTIVE) {
        return;
    }
    let (part, id) = match id {
        None => (s.parts[0], 0),
        Some(&id) => {
            let element = s.bones().and_then(|bones| bones.at(id)).map_or(null_mut(), |bone| element_of(bone));
            if element.is_null() {
                return;
            }
            (part_of(element), id)
        }
    };
    xr_rs_ph_part_trace(&mut *part, point, dir, size, id);
    s.wake();
}

/// `applyHit`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_get_hit(s: &Shell, point: &Vec3, dir: &Vec3, size: f32, id: u16, explodes: bool, random: &Shared) {
    if id == NONE {
    } else if s.bones().is_none() {
        xr_rs_ph_shell_trace(s, point, dir, size, None);
    } else if explodes {
        xr_rs_ph_shell_explode(s, point, dir, size, random);
    } else {
        xr_rs_ph_shell_trace(s, point, dir, size, Some(&id));
    }
}
