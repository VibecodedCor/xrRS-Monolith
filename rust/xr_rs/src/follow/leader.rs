//! `animation_movement_controller`: the animation that leads an object, with its model. How it leads is in [`led`](super::led).

use super::led::{self, Led};
use crate::graphics::hands::{self as models, Blend, Bones, Instance, Moves, CUSTOM};
use crate::math::Matrix;
use core::ffi::c_void;
use core::ptr::null_mut;

/// How the renderer tells that a motion has faded out: the table of an `IBlendDestroyCallback`, whose only function this is
type Ended = unsafe extern "C-unwind" fn(*mut Leader, *const Blend);
static HEARS: [Ended; 1] = [ended];
unsafe extern "C-unwind" fn ended(leader: *mut Leader, blend: *const Blend) {
    xr_rs_leader_ended(&mut *leader, blend);
}

/// `XrRsLeader`. It is an `IBlendDestroyCallback` itself.
#[repr(C)]
pub struct Leader {
    hears: &'static [Ended; 1],
    object: *mut Matrix,
    model: Bones,
    moves: Moves,
    /// Null if it is gone, and nothing leads any more
    blend: *mut Blend,
    led: Led,
}

/// The animation moves the object instead of the first bone.
unsafe extern "C-unwind" fn stay(bone: *mut Instance) {
    Instance::put(bone, &Matrix::IDENTITY);
}

impl Leader {
    /// See [`xr_rs_leader_new`]. It hears itself of the end of its animation.
    pub unsafe fn begin(object: *mut Matrix, start: &Matrix, model: Bones, blend: *mut Blend) -> *mut Leader {
        Box::into_raw(xr_rs_leader_new(object, start, model, blend, null_mut()))
    }
    pub unsafe fn end(leader: *mut Leader) {
        xr_rs_leader_delete(Box::from_raw(leader));
    }
    pub unsafe fn next(&mut self, blend: *mut Blend, start: &Matrix, is_local: bool) {
        xr_rs_leader_next(self, blend, start, is_local);
    }
    pub unsafe fn frame(&self) {
        xr_rs_leader_frame(self);
    }
    pub fn leads(&self) -> bool {
        xr_rs_leader_leads(self)
    }

    /// `animation_root_position`: where the animation alone has the root at that time
    unsafe fn root_at(&self, time: f32) -> Matrix {
        let mut root = Matrix::IDENTITY;
        let now = core::mem::replace(&mut (*self.blend).time_current, time);
        models::alone_with(self.moves, 0, self.blend, &mut root);
        (*self.blend).time_current = now;
        root
    }
    /// `SetPosesBlending`: the object comes from where it stands
    unsafe fn come(&mut self) {
        let time = led::coming((*self.blend).time_total);
        self.led.come(&*self.object, &self.root_at(time), time);
    }
    /// `deinitialize`
    unsafe fn stop_leading(&mut self) {
        models::untie(self.model, models::root(self.model));
        models::set_ended(self.moves, null_mut());
        self.blend = null_mut();
    }
}

/// # Safety
/// `object` is the place of what `model` shows, and `blend` plays on it. All of them stay until [`xr_rs_leader_delete`], but for the
/// animation, of which `ended`, an `IBlendDestroyCallback`, tells [`xr_rs_leader_ended`]. Null: the leader itself.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_leader_new(
    object: *mut Matrix, start: &Matrix, model: Bones, blend: *mut Blend, ended: *mut c_void,
) -> Box<Leader> {
    let mut leader = Box::new(Leader { hears: &HEARS, object, model, moves: models::moves(model), blend, led: Led::new(start) });
    let root = models::root(model);
    models::tie(model, root, CUSTOM, stay, null_mut(), true);
    *models::bone_now(model, root) = Matrix::IDENTITY;
    models::set_ended(leader.moves, if ended.is_null() { (&raw mut *leader).cast() } else { ended });
    models::calculate_anew(model);
    leader.come();
    leader
}

/// # Safety
/// See [`xr_rs_leader_new`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_leader_delete(mut leader: Box<Leader>) {
    if !leader.blend.is_null() {
        leader.stop_leading();
    }
}

/// `OnFrame`
///
/// # Safety
/// It leads.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_leader_frame(leader: &Leader) {
    let time = (*leader.blend).time_current;
    *leader.object = leader.led.pose(&leader.root_at(time), time);
}

/// `NewBlend`: another animation leads on, from where this one ends if it is local, or from `start`.
///
/// # Safety
/// It leads, and `blend` plays on the same model.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_leader_next(leader: &mut Leader, blend: *mut Blend, start: &Matrix, is_local: bool) {
    let next = leader.led.next((*leader.blend).time_current, (*leader.blend).time_total, is_local, start);
    if next.goes_on {
        let root = leader.root_at(next.end);
        leader.led.go_on_from(&root);
    }
    leader.blend = blend;
    if next.comes {
        leader.come();
    }
}

/// `BlendDestroy`
///
/// # Safety
/// See [`xr_rs_leader_new`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_leader_ended(leader: &mut Leader, blend: *const Blend) {
    if core::ptr::eq(leader.blend, blend) {
        leader.stop_leading();
    }
}

/// `stop`: the next animation starts anew.
#[no_mangle]
pub extern "C" fn xr_rs_leader_stop(leader: &mut Leader) {
    leader.led.stopped = true;
}

#[no_mangle]
pub extern "C" fn xr_rs_leader_leads(leader: &Leader) -> bool {
    !leader.blend.is_null()
}

/// `IsBlending`: whether the animation is not fully there yet
///
/// # Safety
/// It leads.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_leader_is_starting(leader: &Leader) -> bool {
    let blend = &*leader.blend;
    led::is_starting(blend.grows(), blend.power, blend.amount)
}

/// Where the animation starts
#[no_mangle]
pub extern "C" fn xr_rs_leader_start(leader: &Leader) -> &Matrix {
    &leader.led.start
}

/// Only for the rig `oracle/rules`
#[no_mangle]
pub extern "C" fn xr_rs_leader_peek<'a>(leader: &'a Leader, blend: &mut *mut Blend) -> &'a led::Path {
    *blend = leader.blend;
    &leader.led.path
}
