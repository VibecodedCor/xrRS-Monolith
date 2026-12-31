//! What the game's things do with models, for Rust that knows them as C++ does: by `IRenderVisual`, `IKinematics` for its bones and
//! `IKinematicsAnimated` for its motions. All of them are Rust's, so nothing here goes through C++.
//!
//! A handle must be of something that is still there, and a bone or a motion one that it has, unless it says something else.
//!
//! The rigs of those things have made-up models, and say with `xr_rs_model_rig_hand` what each of these functions does with them.

#![allow(clippy::missing_safety_doc)]

use super::animation::moves::{xr_rs_moves_definition, xr_rs_moves_find, xr_rs_moves_has, xr_rs_moves_motion, xr_rs_moves_name, xr_rs_moves_part_count, xr_rs_moves_part_of, xr_rs_moves_replace_marks, xr_rs_moves_set, NO_MOTION};
use super::animation::plays::{xr_rs_plays_close, xr_rs_plays_keys, xr_rs_plays_look_ahead, xr_rs_plays_matrix, xr_rs_plays_need, xr_rs_plays_step, xr_rs_plays_update, Plays, MAX_PARTS, ON_TOP};
pub use super::animation::walk::{Callback, Instance};
use super::animation::KeyTable;
pub use super::animation::{Blend, PlayCallback};
use super::model::ffi::*;
use super::model::{kind, Visual};
pub use super::skeleton::body::Callback as Calculated;
use super::skeleton::body::*;
use super::skeleton::Bone;
use super::motion_file::Interval;
use super::skin::xr_rs_skin_corners;
use crate::collide_form::BoneShape;
use crate::math::obb::Obb;
use crate::math::{Box3, Matrix, Quat, Sphere, Vec2, Vec3};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};

/// `IRenderVisual`: a model or a part of one
pub type Look = *mut Visual;
/// `IKinematics`: the bones of a model
pub type Bones = *mut Body;
/// `IKinematicsAnimated`: its motions
pub type Moves = *mut Plays;

/// `bctCustom`: whose callback a bone has
pub const CUSTOM: u32 = 2;
const CYCLES: u32 = 1;
const EFFECTS: u32 = 2;

/// Who is called for a bone. `set_callback`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Tie {
    pub kind: u32,
    pub call: Option<Callback>,
    pub whom: *mut c_void,
    pub overwrites: bool,
}

use super::animation::store::Definition;
pub use super::animation::store::Marks;
/// The marks of a motion. Not to be kept: scripts may replace them.
pub(crate) unsafe fn all_marks<'a>(m: Moves, motion: u32) -> &'a [Marks] {
    (*xr_rs_moves_definition(Plays::known(m), motion)).all_marks()
}
/// Of all models with this motion
pub(crate) unsafe fn set_marks(m: Moves, motion: u32, marks: &[Marks]) {
    xr_rs_moves_replace_marks(Plays::known(m), motion, marks.as_ptr(), marks.len() as u32);
}

unsafe fn data<'a>(b: Bones, bone: u16) -> &'a Bone {
    &*(*b).data.add(bone.into())
}

pub(crate) unsafe fn instance(b: Bones, bone: u16) -> *mut Instance {
    (**b).first().add(bone.into())
}

crate::hands! {
    xr_rs_model_rig_hand
    // ---- bones
    fn bone_count(b: Bones) -> u16 { (**b).count() }
    fn root(b: Bones) -> u16 { (**b).root() }
    /// `BI_NONE` if there is none with this name, and for null
    fn find(b: Bones, name: *const c_char) -> u16 { xr_rs_bones_find(&*b, name) }
    /// `LL_BoneName_dbg`: null if there is no such bone
    fn bone_name(b: Bones, bone: u16) -> *const c_char {
        if bone < (**b).count() { data(b, bone).name } else { null() }
    }
    /// Or `BI_NONE`
    fn parent(b: Bones, bone: u16) -> u16 { data(b, bone).parent }
    /// The bone in this place, if they are sorted by name
    fn by_name(b: Bones, place: u16) -> u16 { *(*b).by_name.add(place.into()) }
    fn shape(b: Bones, bone: u16) -> *const BoneShape { (&raw const data(b, bone).shape).cast() }
    /// `game_mtl_idx`: the number of its material
    fn material(b: Bones, bone: u16) -> u16 { data(b, bone).material_number() }
    fn set_material(b: Bones, bone: u16, material: u16) { (*(*b).data.add(bone.into())).set_material(material) }
    fn material_name(b: Bones, bone: u16) -> *const c_char { data(b, bone).material_name() }
    /// `LL_GetBox`: around all that it moves, against it
    fn cube(b: Bones, bone: u16) -> *const Obb { data(b, bone).bounds() }
    /// Its four parameters: how much a hit on it does, see `world_things.rs`
    fn weakness(b: Bones, bone: u16) -> *mut [f32; 4] { Instance::params(instance(b, bone)) }
    fn is_seen(b: Bones, bone: u16) -> bool { (**b).is_seen(bone) }
    /// `LL_GetTransform`: where it is in the model. If it can not be seen, where it would be
    fn bone(b: Bones, bone: u16) -> *mut Matrix {
        let (now, hidden) = Instance::matrices(instance(b, bone));
        if (**b).is_seen(bone) { now } else { hidden }
    }
    /// `mTransform`
    fn bone_now(b: Bones, bone: u16) -> *mut Matrix { Instance::matrices(instance(b, bone)).0 }
    /// `mTransformHidden`: where it would be if nothing moved it by hand
    fn bone_before(b: Bones, bone: u16) -> *mut Matrix { Instance::matrices(instance(b, bone)).1 }
    /// `mRenderTransform`: what moves the vertices
    fn bone_drawn(b: Bones, bone: u16) -> *mut Matrix { Instance::drawn(instance(b, bone)) }
    /// Where it is on the bone above it before anything moves it
    fn bind(b: Bones, bone: u16) -> *const Matrix { data(b, bone).bind() }
    /// The same in the model, for each bone
    fn binds(b: Bones, out: *mut Matrix) { xr_rs_bones_bind(&*b, out) }
    /// `EJointType`
    fn joint_kind(b: Bones, bone: u16) -> u32 { data(b, bone).joint_kind() }
    /// `set_param`: how much hits on it do, see [`crate::items::bones`]
    fn set_param(b: Bones, bone: u16, which: u32, to: f32) { Instance::set_param(instance(b, bone), which as usize, to) }
    fn param(b: Bones, bone: u16, which: u32) -> f32 { Instance::param_of(instance(b, bone), which as usize) }
    /// How far its joint turns about each axis
    fn limits(b: Bones, bone: u16, out: *mut [Vec2; 3]) { *out = data(b, bone).limits() }
    /// The corners of all that it moves
    fn corners(b: Bones, bone: u16, give: unsafe extern "C-unwind" fn(*mut c_void, *const Vec3), whom: *mut c_void) { xr_rs_skin_corners(&*b, bone, give, whom) }
    /// `CInifile` that came with the model. Null for none
    fn settings(b: Bones) -> *mut c_void { (*b).settings }
    fn set_root(b: Bones, bone: u16) { Body::set_root(b, bone) }
    /// `Bone_Calculate`: this one and all below it, from where the one above is
    fn branch(b: Bones, bone: u16, above: *const Matrix) { xr_rs_bones_branch(&*b, bone, &*above) }
    /// `Bone_GetAnimPos`: where it is if only these channels count. It stays as it is.
    fn alone(b: Bones, bone: u16, channels: u8, without_calls: bool, out: *mut Matrix) { xr_rs_bones_alone(&*b, bone, channels, without_calls, &mut *out) }
    /// `LL_SetBoneVisible`, with those that hang on it if `all`
    fn show(b: Bones, bone: u16, on: bool, all: bool) { xr_rs_bones_show(&*b, bone, on, all) }
    /// `LL_SetBonesVisible`: one bit for each, of those that are to be seen
    fn show_only(b: Bones, bones: u64) { xr_rs_bones_show_only(&*b, bones) }
    /// Whose matrix it gets from now on, called when the bones are calculated. If it `overwrites`, no motion moves it.
    fn tie(b: Bones, bone: u16, kind: u32, call: Callback, whom: *mut c_void, overwrites: bool) {
        Instance::set_callback(instance(b, bone), kind, Some(call), whom, overwrites)
    }
    /// Who is called for it now, to give it back with [`tie_as`]
    fn tie_of(b: Bones, bone: u16, out: *mut Tie) { *out = Instance::tie(instance(b, bone)) }
    fn tie_as(b: Bones, bone: u16, tie: *const Tie) {
        let Tie { kind, call, whom, overwrites } = *tie;
        Instance::set_callback(instance(b, bone), kind, call, whom, overwrites)
    }
    /// Whether no motion moves it, whoever is called for it
    fn hold(b: Bones, bone: u16, on: bool) { Instance::set_overwrite(instance(b, bone), on) }
    /// Calls whoever is called for it, if there is one.
    fn call(b: Bones, bone: u16) {
        let bone = instance(b, bone);
        if let Some(call) = Instance::calls(bone) {
            call(bone)
        }
    }
    fn untie(b: Bones, bone: u16) { Instance::set_callback(instance(b, bone), 0, None, core::ptr::null_mut(), false) }
    /// `Callback`: who is called at the end of [`calculate`], when they were calculated anew, still with their lock. That is [`watcher`].
    fn watch(b: Bones, call: Calculated, whom: *mut c_void) {
        (*b).callback.set(Some(call));
        (*b).callback_param.set(whom);
    }
    fn watch_none(b: Bones) {
        (*b).callback.set(None);
        (*b).callback_param.set(core::ptr::null_mut());
    }
    fn watch_no_more(b: Bones) {
        (*b).callback.set(None);
        (*b).callback_param.set(core::ptr::null_mut());
    }
    /// The same as for another one
    fn watch_as(b: Bones, other: Bones) {
        (*b).callback.set((*other).callback.get());
        (*b).callback_param.set((*other).callback_param.get());
    }
    fn watcher(b: Bones) -> *mut c_void { (*b).callback_param.get() }
    /// `NeedUCalc`: the bounds were made anew the last time.
    fn is_range_new(b: Bones) -> bool { (*b).is_bounds_new.get() }
    /// `has_physics_collision_shapes`: one that is seen has a shape for the physics.
    fn is_solid(b: Bones) -> bool {
        (0..(**b).count()).any(|bone| {
            let shape = &*(&raw const data(b, bone).shape).cast::<BoneShape>();
            (**b).is_seen(bone) && shape.kind != 0 && !shape.is_no_physics()
        })
    }
    /// `LL_GetBonesVisible`: one bit for each
    fn seen(b: Bones) -> u64 { (**b).seen() }
    /// `CalculateBones`. Nothing if they are new enough, see [`forget`]
    fn calculate(b: Bones, exact: bool) { (*b).calculate(exact) }
    /// `CalculateBones_Invalidate`
    fn forget(b: Bones) { (*b).invalidate() }

    /// `GetUpdateCallback`: who is called when the bones have been calculated anew
    fn on_ready(b: Bones) -> Option<Calculated> { (*b).callback.get() }
    fn set_on_ready(b: Bones, call: Option<Calculated>) { (*b).callback.set(call) }

    // ---- the model
    fn look(b: Bones) -> Look { (*b).visual }
    /// Null for one without
    fn moves(b: Bones) -> Moves { (*b).plays }
    /// The bones that these motions move
    fn body(m: Moves) -> Bones { Plays::body(m).cast_mut() }
    /// Null for one without
    fn bones(l: Look) -> Bones { (*l).bones }
    fn range(l: Look) -> *mut Box3 { &raw mut (*l).vis.bounds }
    fn ball(l: Look) -> *mut Sphere { &raw mut (*l).vis.sphere }
    fn seen_last(l: Look) -> u32 { (*l).vis.hom_frame }
    /// `hom_frame`: it is seen in this picture, without asking
    fn seen_in(l: Look, frame: u32) { (*l).vis.hom_frame = frame }
    /// `skip_marker`, of its own: whether it may be drawn more than once in a picture
    fn draws_often(l: Look, on: bool) { (*l).vis.skip_marker = on }
    /// The parts that are drawn, or those whose bones are all hidden. Null for a kind that has none
    fn parts(l: Look, hidden: bool, count: *mut u32) -> *const Look {
        if !matches!((*l).kind, kind::GROUP | kind::MOVING_BONES | kind::FAR | kind::BONES) {
            return null();
        }
        let all = if hidden { (*l).hidden } else { (*l).parts }.all();
        *count = all.len() as u32;
        all.as_ptr()
    }
    /// Among the parts of a model, from 1 on
    fn number(l: Look) -> u32 { (*l).number }
    /// 0: the name of the model, 1 and 2: its shader and texture, 3 and 4: those that it had at first. Null if there is none
    fn text(l: Look, which: u32) -> *const c_char { xr_rs_model_text(&*l, which) }
    /// A name that is null or empty stays as it is.
    fn set_shader(l: Look, shader: *const c_char, texture: *const c_char) { xr_rs_model_set_shader(&mut *l, shader, texture) }
    fn reset_shader(l: Look) { xr_rs_model_reset_shader(&mut *l) }
    /// `SetHudShaders`
    fn set_hud(l: Look, on: bool) { xr_rs_model_set_hud(&mut *l, on) }
    /// `MarkIgnoreOptimization`
    fn keep_near(l: Look, on: bool) { xr_rs_model_ignore_optimization(&mut *l, on) }

    // ---- motions, by the number of `MotionID`
    /// `ID_Cycle_Safe`: `u32::MAX` if there is none with this name
    fn motion(m: Moves, name: *const c_char) -> u32 { xr_rs_moves_find(Plays::known(m), name, CYCLES) }
    /// `ID_Cycle`: the game stops if there is none.
    fn needed_motion(m: Moves, name: *const c_char) -> u32 { xr_rs_plays_need(&*m, name, CYCLES) }
    /// `ID_FX_Safe`: the same for what is played on top of cycles
    fn effect(m: Moves, name: *const c_char) -> u32 { xr_rs_moves_find(Plays::known(m), name, EFFECTS) }
    /// `ID_FX`
    fn needed_effect(m: Moves, name: *const c_char) -> u32 { xr_rs_plays_need(&*m, name, EFFECTS) }
    /// `CMotionDef::bone_or_part`: where it belongs
    fn part_of(m: Moves, motion: u32) -> u16 { (*xr_rs_moves_definition(Plays::known(m), motion)).bone_or_part() }
    /// `esmRootMover`: it wants to move who plays it.
    fn leads(m: Moves, motion: u32) -> bool { (*xr_rs_moves_definition(Plays::known(m), motion)).leads() }
    /// `esmSyncPart`: it wants to be in step with those of other parts.
    fn keeps_step(m: Moves, motion: u32) -> bool { (*xr_rs_moves_definition(Plays::known(m), motion)).keeps_step() }
    /// `LL_MotionsSlot`: a file that its motions are from, the same for all models that have it. Null after the last one
    fn motion_file(m: Moves, i: u32) -> *const c_void { xr_rs_moves_set(Plays::known(m), i).cast() }
    /// `PlayFX`. It may be missing, or the game stops then.
    fn play_effect(m: Moves, name: *const c_char, amount: f32, may_be_missing: bool) {
        let motion = if may_be_missing { xr_rs_moves_find(Plays::known(m), name, EFFECTS) } else { xr_rs_plays_need(&*m, name, EFFECTS) };
        Plays::play_usual_effect(m, motion, amount);
    }
    /// A cycle of a part, in the part that its file says or in "default". `call` hears of its end.
    fn play_part(m: Moves, motion: u32, call: PlayCallback, whom: *mut c_void) -> *mut Blend {
        let part = (*xr_rs_moves_definition(Plays::known(m), motion)).bone_or_part();
        let part = if part == u16::MAX { xr_rs_moves_part_of(Plays::known(m), c"default".as_ptr()) } else { part };
        Plays::play_told(m, Some(part), motion, true, 1.0, Some(call), whom)
    }
    fn has_motion(m: Moves, motion: u32) -> bool { xr_rs_moves_has(Plays::known(m), motion) }
    /// `PlayFX` by its number
    fn play_effect_known(m: Moves, motion: u32, amount: f32) { Plays::play_usual_effect(m, motion, amount); }
    fn part_count(m: Moves) -> u16 { xr_rs_moves_part_count(Plays::known(m)) as u16 }
    /// `PlayCycle` in a part of the body, `speed` as a part of the usual one
    /// `PlayCycle`, in the part that it is for
    fn play_all(m: Moves, motion: u32, mixes: bool) { Plays::play_usual(m, None, motion, mixes, 1.0); }
    fn play(m: Moves, part: u16, motion: u32, mixes: bool, speed: f32) { Plays::play_usual(m, Some(part), motion, mixes, speed); }
    /// `PlayCycle` where the motion belongs. The game stops if there is no such one.
    fn play_needed(m: Moves, name: *const c_char) { Plays::play_usual(m, None, xr_rs_plays_need(&*m, name, CYCLES), true, 1.0); }
    /// The same with a number
    fn play_known(m: Moves, motion: u32) { Plays::play_usual(m, None, motion, true, 1.0); }
    /// The same, and it may begin at once instead of mixing with what played before
    fn play_mixing(m: Moves, motion: u32, mixes: bool) { Plays::play_usual(m, None, motion, mixes, 1.0); }
    /// `call` hears when it has come to its end.
    fn play_told(m: Moves, motion: u32, mixes: bool, call: PlayCallback, whom: *mut c_void) {
        Plays::play_told(m, None, motion, mixes, 1.0, Some(call), whom);
    }
    /// `LL_MotionID`: also one of the effects. `u32::MAX` if there is none with this name
    fn any_motion(m: Moves, name: *const c_char) -> u32 { xr_rs_moves_find(Plays::known(m), name, 0) }
    /// `LL_PlayCycle` in another channel. Null if there is no room
    fn play_beside(m: Moves, part: u16, motion: u32, mixes: bool, channel: u8) -> *mut Blend { Plays::play_in(m, Some(part), motion, mixes, 1.0, None, core::ptr::null_mut(), channel) }
    /// `LL_PlayCycle`, of whose end somebody is told
    fn play_in(m: Moves, part: u16, motion: u32, mixes: bool, call: Option<PlayCallback>, whom: *mut c_void) -> *mut Blend {
        Plays::play_told(m, Some(part), motion, mixes, 1.0, call, whom)
    }
    /// `LL_CloseCycle`: all of these channels in a part of the body
    fn close(m: Moves, part: u16, channels: u8) { xr_rs_plays_close(m, part, channels) }
    /// `PlayMotionByParts`: one that is for the whole body plays in each part of it. The first of them that plays, or null
    fn play_whole(m: Moves, motion: u32, mixes: bool, call: Option<PlayCallback>, whom: *mut c_void) -> *mut Blend {
        const WHOLE: u16 = u16::MAX;
        let play = |part| Plays::play_told(m, Some(part), motion, mixes, 1.0, call, whom);
        match (*xr_rs_moves_definition(Plays::known(m), motion)).bone_or_part() {
            WHOLE => (0..MAX_PARTS as u16).map(play).fold(core::ptr::null_mut(), |first, blend| if first.is_null() { blend } else { first }),
            only => play(only),
        }
    }
    /// All that play, effects too, see [`playing`]
    fn each_blend(m: Moves, call: unsafe extern "C" fn(*mut c_void, *mut Blend), whom: *mut c_void) { Plays::all(m, |blend| call(whom, blend)) }
    /// `SetUpdateTracksCalback`: the `IUpdateTracksCallback` that moves the motions on instead, or null
    fn set_instead(m: Moves, whom: *mut c_void) { Plays::set_instead(m, whom) }
    /// What the motions make of a bone on none, with this turn of `blend`
    fn turned(m: Moves, bone: *mut Instance, id: u16, blend: *const Blend, turn: *const Quat) {
        let mut keys = KeyTable::EMPTY;
        xr_rs_plays_keys(m, id, u8::MAX, &mut keys);
        keys.turn(blend, *turn);
        xr_rs_plays_matrix(m, id, &keys, &Matrix::IDENTITY, bone);
    }
    /// `SetBlendDestroyCallback`: the `IBlendDestroyCallback` that hears of motions that have faded out, or null
    fn set_ended(m: Moves, whom: *mut c_void) { Plays::set_ended(m, whom) }
    /// What one motion of the first channel would make of a bone on none if it were alone. Stays as it is if this one does not play
    fn alone_with(m: Moves, bone: u16, blend: *mut Blend, out: *mut Matrix) {
        const FIRST: u8 = 1;
        let mut keys = KeyTable::EMPTY;
        xr_rs_plays_keys(m, bone, FIRST, &mut keys);
        if keys.keep_only(blend) {
            let amount = core::mem::replace(&mut (*blend).amount, 1.0);
            let mut copy = core::mem::MaybeUninit::<Instance>::uninit();
            core::ptr::copy_nonoverlapping((*Plays::body(m)).first().add(bone.into()), copy.as_mut_ptr(), 1);
            xr_rs_plays_matrix(m, bone, &keys, &Matrix::IDENTITY, copy.as_mut_ptr());
            *out = *(*copy.as_ptr()).transform();
            (*blend).amount = amount;
        }
    }
    /// `UpdateTracks`: to this moment
    fn go_on(m: Moves) { xr_rs_plays_update(m) }
    /// `LL_UpdateTracks`: so far on
    fn step(m: Moves, seconds: f32, always: bool, leaves: bool) { xr_rs_plays_step(m, seconds, always, leaves) }
    /// `LL_IsBlendInPool`: this one is a place for motions of this model.
    fn has_blend(m: Moves, blend: *const Blend) -> bool { Plays::has(m, blend) }
    fn blend_count(m: Moves, part: u32) -> u32 { Plays::count(m, part) }
    /// Null after the last one
    fn blend(m: Moves, part: u32, i: u32) -> *mut Blend { Plays::blend(m, part as usize, i as usize) }
    /// One of them goes on by itself, and nobody hears of it. True if it has faded out
    fn go_on_alone(blend: *mut Blend, seconds: f32) -> bool { xr_rs_plays_look_ahead(blend, seconds) }
    /// `esmIdle`: who plays it stands.
    fn stands(m: Moves, motion: u32) -> bool { (*xr_rs_moves_definition(Plays::known(m), motion)).stands() }
    /// Of how many feet the motion says when they are on the ground
    fn marked_feet(m: Moves, motion: u32) -> u32 { (*xr_rs_moves_definition(Plays::known(m), motion)).marked_feet() }
    /// The times of one foot on the ground. Null if the motion says nothing about this foot
    fn marks(m: Moves, motion: u32, foot: u32, count: *mut u32) -> *const Interval {
        let marks = (*xr_rs_moves_definition(Plays::known(m), motion)).marks(foot);
        *count = marks.map_or(0, |marks| marks.len() as u32);
        marks.map_or(null(), <[_]>::as_ptr)
    }
    /// Its name, and the file it is from. Both may be null.
    fn motion_name(m: Moves, motion: u32, file: *mut *const c_char) -> *const c_char { xr_rs_moves_name(Plays::known(m), motion, &mut *file) }
    /// It stops at its end, and does not begin again.
    fn stops(m: Moves, motion: u32) -> bool { (*xr_rs_moves_definition(Plays::known(m), motion)).stops() }
    fn usual_speed(m: Moves, motion: u32) -> f32 { (*xr_rs_moves_definition(Plays::known(m), motion)).speed() }
    /// In seconds at speed 1
    fn length(m: Moves, motion: u32) -> f32 { (*xr_rs_moves_motion(Plays::known(m), motion, (*Plays::body(m)).root())).length() }
}

const _: () = assert!(size_of::<BoneShape>() == 112);

/// `PlayCycle` in the channel on top of all others. Its number there, 0 if it does not play
pub unsafe fn play_on_top(m: Moves, part: u16, motion: u32, mixes: bool, speed: f32) -> u16 {
    let blend = Plays::play_in(m, Some(part), motion, mixes, speed, None, null_mut(), ON_TOP);
    if blend.is_null() { 0 } else { (*blend).add_id }
}

/// `CloseAddCycles`: the one with this number, or all of them for 0
pub unsafe fn stop_on_top(m: Moves, part: u16, number: u16) {
    if usize::from(part) < MAX_PARTS {
        Plays::close_added(m, part, number);
    }
}

/// `ListCycles`: the names of all its cycles
pub unsafe fn cycles(m: Moves) -> impl Iterator<Item = &'static CStr> {
    Plays::known(m).cycles()
}

unsafe fn cycle_like<'a>(m: Moves, name: *const c_char) -> Option<&'a Definition> {
    let motion = xr_rs_moves_find(Plays::known(m), name, CYCLES);
    (motion != NO_MOTION).then(|| &*xr_rs_moves_definition(Plays::known(m), motion))
}

/// `CMotionDef::flags` of the cycle with this name, if there is one
pub unsafe fn flags_of(m: Moves, name: *const c_char) -> Option<u16> {
    cycle_like(m, name).map(Definition::flags)
}

/// For all models that have it. `instead`: of the flags that it has. False if there is no such cycle
pub unsafe fn set_flags_of(m: Moves, name: *const c_char, flags: u16, instead: bool) -> bool {
    cycle_like(m, name).map(|motion| motion.set_flags(flags, instead)).is_some()
}

/// Nobody is called any more when its bones were calculated.
pub unsafe fn watch_nobody(b: Bones) {
    (*b).callback.set(None);
    (*b).callback_param.set(core::ptr::null_mut());
}

/// The names of all bones and their numbers, sorted by name
pub unsafe fn each_name(b: Bones, mut each: impl FnMut(*const c_char, u16)) {
    for place in 0..bone_count(b) {
        let bone = by_name(b, place);
        each(bone_name(b, bone), bone);
    }
}

/// The parts of a model that are drawn, or those whose bones are all hidden, one after the other as they are then. `None` for a kind that has none
pub unsafe fn all_parts<'a>(l: Look, hidden: bool) -> Option<&'a [Look]> {
    let mut count = 0;
    let first = parts(l, hidden, &mut count);
    (!first.is_null()).then(|| core::slice::from_raw_parts(first, count as usize))
}

/// `skip_marker` of a model and of the parts that it shows
pub unsafe fn draw_often(l: Look, on: bool) {
    draws_often(l, on);
    for &part in all_parts(l, false).unwrap_or_default() {
        draws_often(part, on);
    }
}

/// All motions that play, effects too
pub unsafe fn playing(m: Moves) -> Vec<*mut Blend> {
    unsafe extern "C" fn one(all: *mut c_void, blend: *mut Blend) {
        (*all.cast::<Vec<*mut Blend>>()).push(blend);
    }
    let mut all = Vec::new();
    each_blend(m, one, (&raw mut all).cast());
    all
}

/// Where all bones are in the model before anything moves them
pub unsafe fn all_binds(b: Bones) -> Vec<Matrix> {
    let mut all = vec![Matrix::IDENTITY; bone_count(b).into()];
    binds(b, all.as_mut_ptr());
    all
}

/// Exactly, and now
pub(crate) unsafe fn physics(b: Bones, bone: u16) -> (*const c_void, f32, Vec3) {
    data(b, bone).physics()
}

pub unsafe fn calculate_anew(b: Bones) {
    forget(b);
    calculate(b, true);
}

/// `PlayCycle` in another channel, where the motion belongs. Null if there is no room
pub unsafe fn play_in_channel(m: Moves, motion: u32, channel: u8) -> *mut Blend {
    Plays::play_in(m, None, motion, true, 1.0, None, core::ptr::null_mut(), channel)
}

/// `LL_SetChannelFactor`: how much a channel counts
pub unsafe fn set_channel(m: Moves, channel: u32, factor: f32) {
    Plays::set_factor(m, channel as usize, factor);
}

// ---- src/xrEngine/models.h ----

crate::rules::ffi::exports! {
    fn xr_rs_look_bones(look: Look) -> Bones { (*look).bones }
    fn xr_rs_look_moves(look: Look) -> Moves { if (*look).bones.is_null() { null_mut() } else { moves((*look).bones) } }
    fn xr_rs_look_particles(look: Look) -> *mut c_void { (*look).particles.cast() }
    fn xr_rs_look_is_drawn(look: Look, frame: u32) { seen_in(look, frame) }
    fn xr_rs_bones_settings(bones: Bones) -> *mut c_void { settings(bones) }
    fn xr_rs_bones_look(bones: Bones) -> Look { look(bones) }
    fn xr_rs_moves_bones(moves: Moves) -> Bones { body(moves) }
    fn xr_rs_bones_range(bones: Bones) -> *const Box3 { range(look(bones)) }
    fn xr_rs_bones_ball(bones: Bones) -> *const Sphere { ball(look(bones)) }
    fn xr_rs_bones_watch(bones: Bones, moved: Option<Calculated>, whom: *mut c_void) {
        set_on_ready(bones, moved);
        (*bones).callback_param.set(whom);
    }
    fn xr_rs_bones_watcher(bones: Bones) -> *mut c_void { watcher(bones) }
    fn xr_rs_moves_play(moves: Moves, motion: u32) { Plays::play_usual(moves, None, motion, true, 1.0); }
}
