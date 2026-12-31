//! `CPhysicsShellAnimator`: an animation moves an object. Its parts are fixed to where their bones are.

use super::islands::{active, add_joint, remove_joint};
use super::ode::bodies::dJointAttach;
use super::ode::joints::{dJointCreateFixed, dJointSetFixed, dJointSetFixedQuaternionPos, Fixed};
use super::ode::making::dJointDestroy;
use super::ode::rotation::quaternion_from_matrix;
use super::ode::step::array;
use super::parts::{ode_matrix, Part};
use super::shells::{xr_rs_ph_shell_enable, Shell};
use crate::graphics::animation::walk::Instance;
use crate::math::Matrix;
use std::ptr::null_mut;

pub struct Animator {
    shell: *mut Shell,
    /// Where the thing was when it began
    start: Matrix,
    held: Vec<(*mut Fixed, *mut Part)>,
}

pub(crate) fn xr_rs_ph_animator_new(shell: *mut Shell, start: &Matrix) -> *mut Animator {
    Box::into_raw(Box::new(Animator { shell, start: *start, held: Vec::new() }))
}

/// `CreateJoint`: from now on the animation moves this part.
///
/// # Safety
/// The object and its part are active and outlive the animator.
pub(crate) unsafe fn xr_rs_ph_animator_hold(a: &mut Animator, part: *mut Part) {
    let joint = dJointCreateFixed(null_mut(), null_mut());
    add_joint(active((*a.shell).island()), joint.cast());
    dJointAttach(joint.cast(), (*part).body, null_mut());
    dJointSetFixed(joint);
    a.held.push((joint, part));
}

/// The joints of the object go. As it always was, every second one of them stays.
///
/// # Safety
/// The object is alive.
pub(crate) unsafe fn xr_rs_ph_animator_free_parts(a: &Animator) {
    let shell = &mut *a.shell;
    let mut i = 0;
    while i < shell.joints.len() {
        shell.delete_joint(i);
        i += 1;
    }
}

/// `OnFrame`: its parts go to where the animation has their bones. `poses`: calculates the model before each one
///
/// # Safety
/// The object is alive, and has a model.
pub(crate) unsafe fn xr_rs_ph_animator_frame(a: &Animator, poses: bool) {
    let shell = &*a.shell;
    xr_rs_ph_shell_enable(shell);
    for &(joint, part) in &a.held {
        let bone = shell.bones().expect("it has a model").of(&*part);
        Instance::set_callback(bone, (*bone).callback_type(), None, (*bone).callback_param(), false);
        if poses {
            ((*shell.game).pose_model)(shell.face);
        }
        let pose = a.start.mul_43((*bone).transform());
        let turn = quaternion_from_matrix(&ode_matrix(pose.i, pose.j, pose.k));
        let mut at = [0.0; 4];
        at[..3].copy_from_slice(&array((*(*part).shapes).mass_center_at(&pose)));
        dJointSetFixedQuaternionPos(joint, &turn, &at);
    }
}

/// # Safety
/// `a` is from [`xr_rs_ph_animator_new`], and its object is alive.
pub(crate) unsafe fn xr_rs_ph_animator_drop(a: *mut Animator) {
    let a = Box::from_raw(a);
    for (joint, _) in a.held {
        remove_joint(active((*a.shell).island()), joint.cast());
        dJointDestroy(joint.cast());
    }
}
