//! What the hands do with their models and those of the items in them: motions and bones. The models themselves are
//! [`crate::graphics`].

use crate::graphics::animation::plays::Plays;
use crate::graphics::animation::walk::Instance;
use crate::graphics::animation::Blend;
use crate::graphics::skeleton::body;
use crate::math::{Matrix, Vec3};
use core::ffi::{c_char, c_void, CStr};

/// `IKinematicsAnimated*`
pub type Model = *mut c_void;

/// `MotionID::invalidate`
pub const NO_MOTION: u32 = u16::MAX as u32;
/// `BI_NONE`
pub const NO_BONE: u16 = u16::MAX;

/// `CBoneCallback`
pub type BoneCall = unsafe extern "C-unwind" fn(*mut Instance);

/// What a motion is like
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MotionInfo {
    /// `CMotionDef*`
    pub definition: *const c_void,
    /// `esmStopAtEnd`
    pub stops: bool,
    /// Without what the item says
    pub speed: f32,
    /// Seconds
    pub length: f32,
}

/// `XrRsHandModels`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Models {
    /// `IKinematics` of it
    pub bones: unsafe extern "C-unwind" fn(Model) -> *mut c_void,
    /// `PlayCycle`: the blend may be null
    pub cycle: unsafe extern "C-unwind" fn(Model, part: u16, motion: u32, mix: bool, speed: f32) -> *mut Blend,
    /// In the part that the motion is for
    pub cycle_named: unsafe extern "C-unwind" fn(Model, *const c_char),
    /// [`NO_MOTION`] if there is none
    pub find: unsafe extern "C-unwind" fn(Model, *const c_char) -> u32,
    pub info: unsafe extern "C-unwind" fn(Model, motion: u32, &mut MotionInfo),
    /// `LL_PartBlend`: null after the last one
    pub blend: unsafe extern "C-unwind" fn(Model, part: u32, n: u32) -> *mut Blend,
    pub parts: unsafe extern "C-unwind" fn(Model) -> u16,
    /// Motions go on.
    pub tracks: unsafe extern "C-unwind" fn(Model),
    /// Its bones are to be moved anew.
    pub changed: unsafe extern "C-unwind" fn(Model),
    pub calculate: unsafe extern "C-unwind" fn(Model),
    /// [`NO_BONE`] if there is none
    pub bone: unsafe extern "C-unwind" fn(Model, *const c_char) -> u16,
    pub place: unsafe extern "C-unwind" fn(Model, bone: u16) -> *const Matrix,
    /// As the motions have it, without what is called for a bone
    pub alone: unsafe extern "C-unwind" fn(Model, bone: u16, &mut Matrix),
    /// As it was made
    pub bind: unsafe extern "C-unwind" fn(Model, bones: &[u16; 3], &mut [Matrix; 3]),
    pub show: unsafe extern "C-unwind" fn(Model, bone: u16, bool),
    pub is_shown: unsafe extern "C-unwind" fn(Model, bone: u16) -> bool,
    pub call: unsafe extern "C-unwind" fn(Model, bone: u16, Option<BoneCall>, *mut c_void),
    /// From now on the root stays where it is, as large as this.
    pub root: unsafe extern "C-unwind" fn(Model, scale: f32),
}

/// Those of the game
pub static GAME: Models = Models { bones, cycle, cycle_named, find, info, blend, parts, tracks, changed, calculate, bone, place, alone, bind, show, is_shown, call, root };

/// `bctCustom`
const CUSTOM: u32 = 2;

// SAFETY of all of these: a model is there as long as the hands have it, and has the bones that it is asked for.

fn plays(m: Model) -> *mut Plays {
    m.cast()
}

unsafe fn body<'a>(m: Model) -> &'a body::Body {
    unsafe { &*Plays::body(plays(m)) }
}

unsafe extern "C-unwind" fn bones(m: Model) -> *mut c_void {
    unsafe { Plays::body(plays(m)).cast_mut().cast() }
}

unsafe extern "C-unwind" fn cycle(m: Model, part: u16, motion: u32, mix: bool, speed: f32) -> *mut Blend {
    unsafe { Plays::play_usual(plays(m), Some(part), motion, mix, speed) }
}

unsafe extern "C-unwind" fn cycle_named(m: Model, name: *const c_char) {
    unsafe {
        let motion = crate::graphics::animation::plays::xr_rs_plays_need(&*plays(m), name, 1);
        Plays::play_usual(plays(m), None, motion, true, 1.0);
    }
}

unsafe extern "C-unwind" fn find(m: Model, name: *const c_char) -> u32 {
    unsafe { crate::graphics::animation::moves::xr_rs_moves_find(Plays::known(plays(m)), name, 1) }
}

unsafe extern "C-unwind" fn info(m: Model, motion: u32, to: &mut MotionInfo) {
    unsafe {
        let moves = Plays::known(plays(m));
        let definition = crate::graphics::animation::moves::xr_rs_moves_definition(moves, motion);
        let length = moves.length(motion, body(m).root().into()).unwrap_or(0.0);
        *to = MotionInfo { definition: definition.cast(), stops: (*definition).stops(), speed: (*definition).speed(), length };
    }
}

unsafe extern "C-unwind" fn blend(m: Model, part: u32, n: u32) -> *mut Blend {
    unsafe { Plays::blend(plays(m), part as usize, n as usize) }
}

unsafe extern "C-unwind" fn parts(m: Model) -> u16 {
    unsafe { crate::graphics::animation::moves::xr_rs_moves_part_count(Plays::known(plays(m))) as u16 }
}

unsafe extern "C-unwind" fn tracks(m: Model) {
    unsafe { crate::graphics::animation::plays::xr_rs_plays_update(plays(m)) }
}

unsafe extern "C-unwind" fn changed(m: Model) {
    unsafe { body::xr_rs_bones_invalidate(body(m)) }
}

unsafe extern "C-unwind" fn calculate(m: Model) {
    unsafe { body::xr_rs_bones_calculate(body(m), true) }
}

unsafe extern "C-unwind" fn bone(m: Model, name: *const c_char) -> u16 {
    unsafe { body::xr_rs_bones_find(body(m), name) }
}

unsafe extern "C-unwind" fn place(m: Model, bone: u16) -> *const Matrix {
    unsafe {
        let body = body(m);
        let at = body.first().add(bone.into());
        if body::Bones::is_seen(body, bone) { (*at).transform() } else { (*at).hidden() }
    }
}

unsafe extern "C-unwind" fn alone(m: Model, bone: u16, to: &mut Matrix) {
    unsafe { body::xr_rs_bones_alone(body(m), bone, u8::MAX, true, to) }
}

unsafe extern "C-unwind" fn bind(m: Model, bones: &[u16; 3], to: &mut [Matrix; 3]) {
    unsafe {
        let body = body(m);
        let mut all = vec![Matrix::IDENTITY; body::Bones::count(body).into()];
        body::xr_rs_bones_bind(body, all.as_mut_ptr());
        *to = bones.map(|bone| all[bone as usize]);
    }
}

unsafe extern "C-unwind" fn show(m: Model, bone: u16, on: bool) {
    unsafe { body::xr_rs_bones_show(body(m), bone, on, true) }
}

unsafe extern "C-unwind" fn is_shown(m: Model, bone: u16) -> bool {
    unsafe { body::Bones::is_seen(body(m), bone) }
}

unsafe extern "C-unwind" fn call(m: Model, bone: u16, call: Option<BoneCall>, param: *mut c_void) {
    unsafe { Instance::set_callback(body(m).first().add(bone.into()), if call.is_some() { CUSTOM } else { 0 }, call, param, false) }
}

unsafe extern "C-unwind" fn root(m: Model, scale: f32) {
    unsafe {
        let at = body(m).first().add(body(m).root().into());
        Instance::set_overwrite(at, true);
        *(&raw mut *at).cast() = Matrix::scale(Vec3::new(scale, scale, scale)); // the matrix comes first
    }
}

/// What a text of C++ says, nothing if there is none
///
/// # Safety
/// `text` is null or a text that outlives the answer.
pub unsafe fn text<'a>(text: *const c_char) -> &'a CStr {
    if text.is_null() { c"" } else { unsafe { CStr::from_ptr(text) } }
}
