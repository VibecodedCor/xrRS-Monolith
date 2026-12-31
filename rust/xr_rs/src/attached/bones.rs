//! The bones of something attached, as scripts ask for them, and those that follow a bone of its parent or a function of a script.

use super::host::{self, Bones, Name};
use crate::game_settings::print_bone_warnings;
use crate::scripts::engine::engine;
use super::{body, family, place as at, show, HUD, NO_BONE, T};
use crate::text_and_console::settings::say;
use crate::graphics::animation::walk::Instance;
use crate::graphics::hands as models;
use crate::math::Matrix;
use crate::scripts::bind::offer::{ByValue, New, Text};
use crate::scripts::calls::Function;
use core::ffi::CStr;
use core::ops::Bound;
use core::ptr::null_mut;

/// `script_attachment_bone_cb`: what a bone follows. The engine has its place, and asks when it works out the bones.
pub struct Follow {
    /// Null once it is gone
    pub of: T,
    /// Whose bone it is that asks. Its own model, or that of the object it stood for then
    pub on: Bones,
    pub on_other: bool,
    pub own: u16,
    /// Of the parent. [`NO_BONE`] with a function
    pub bone: u16,
    pub function: Option<Function>,
    pub overwrites: bool,
    pub place: Matrix,
}

pub unsafe fn bones(t: T) -> Bones {
    let look = host::look(t);
    if look.is_null() { null_mut() } else { models::bones(look) }
}

pub unsafe fn find(t: T, name: Text) -> u16 {
    if name.0.is_null() || *name.0 == 0 {
        NO_BONE
    } else {
        models::find(bones(t), name.0)
    }
}

unsafe fn is_there(t: T, bone: u16) -> bool {
    bone < models::bone_count(bones(t))
}

pub unsafe fn is_visible(t: T, bone: u16) -> bool {
    is_there(t, bone) && models::is_seen(bones(t), bone)
}

pub unsafe fn show_bone(t: T, bone: u16, on: bool) {
    if is_there(t, bone) && models::is_seen(bones(t), bone) != on {
        models::show(bones(t), bone, on, true);
        show::refresh(t, (*t).whole.seen.kind);
        body::renew_all(t);
    }
}

/// Where it is in the world, or was in the frame before. For a bone that it has not got, the first one
pub unsafe fn world(t: T, bone: u16, before: bool) -> Matrix {
    let (b, mut bone) = (bones(t), bone);
    if bone == NO_BONE || !is_there(t, bone) {
        if print_bone_warnings.get() != 0 && engine().is_debug() {
            let [name, model] = [(*t).name, (*t).model].map(Name::shown);
            say(format!("![bone_position] Incorrect bone_id provided for {name} ({model}), fallback to root bone"));
            engine().print_stack();
        }
        bone = models::root(b);
    }
    let at = if before { (*t).whole.seen.place_before } else { *(*t).at };
    at.mul_43(&*models::bone(b, bone))
}

pub unsafe fn parent(t: T, bone: u16) -> u16 {
    if bone == models::root(bones(t)) || !is_there(t, bone) {
        NO_BONE
    } else {
        models::parent(bones(t), bone)
    }
}

pub unsafe fn name(t: T, bone: u16) -> Text {
    if bone == NO_BONE {
        Text(c"".as_ptr())
    } else {
        Text(models::bone_name(bones(t), bone))
    }
}

/// Whether it can follow something
unsafe fn can_follow(t: T, bone: u16) -> bool {
    let can = is_there(t, bone);
    if !can {
        say(format!("![SetBoneCallback]: Attachment has no bone with id {bone}").into_bytes());
    }
    can
}

unsafe fn follow(t: T, own: u16, bone: u16, function: Option<Function>, overwrites: bool) -> *mut Follow {
    let (on, on_other) = (bones(t), show::stands_for_another(t));
    let follow = Box::into_raw(Box::new(Follow { of: t, on, on_other, own, bone, function, overwrites, place: Matrix::IDENTITY }));
    stop(t, own);
    (*t).follows.insert(own, follow);
    tie(bones(t), own, follow, overwrites);
    follow
}

pub unsafe fn follow_bone(t: T, own: u16, bone: u16, overwrites: bool) {
    if can_follow(t, own) {
        follow(t, own, bone, None, overwrites);
    }
}

pub unsafe fn follow_named(t: T, own: u16, bone: Text, overwrites: bool) {
    if (*t).parent_object.is_null() && (*t).parent.is_null() {
        let name = if bone.0.is_null() { b"(null)" } else { CStr::from_ptr(bone.0).to_bytes() };
        return say([b"![SetBoneCallback]: Parent has no bone with name ", name].concat());
    }
    let bone = family::bone_of_parent(t, bone);
    follow_bone(t, own, bone, overwrites);
}

pub unsafe fn follow_function(t: T, own: u16, function: Function, overwrites: bool) {
    if !can_follow(t, own) {
        return;
    }
    let follow = follow(t, own, NO_BONE, Some(function), overwrites);
    let b = bones(t);
    (*follow).place = if is_visible(t, own) { *models::bone_before(b, own) } else { *models::bone(b, own) };
}

pub unsafe fn stop(t: T, own: u16) {
    if let Some(follow) = (*t).follows.remove(&own) {
        if is_there(t, own) {
            models::untie(bones(t), own);
        }
        // Its own function may have asked for this, and a bone of another model may still do.
        if (*follow).on == bones(t) {
            (*t).gone.push(follow);
        } else {
            (*t).lost.push(follow);
        }
    }
}

unsafe fn free(follow: *mut Follow) {
    (*follow).function = None;
    drop(Box::from_raw(follow));
}

/// `t` goes, and its own model is gone already.
pub unsafe fn free_all(t: T) {
    while let Some(follow) = (*t).gone.pop() {
        free(follow);
    }
    while let Some(follow) = (*t).follows.pop_first().map(|(_, follow)| follow).or_else(|| (*t).lost.pop()) {
        if (*follow).on_other {
            (*follow).of = null_mut(); // that model may still ask
        } else {
            free(follow);
        }
    }
}

pub unsafe fn tie(b: Bones, own: u16, follow: *mut Follow, overwrites: bool) {
    models::tie(b, own, models::CUSTOM, follows, follow.cast(), overwrites);
}

/// The engine makes the matrix of a bone, which goes where its [`Follow`] says.
unsafe extern "C-unwind" fn follows(bone: *mut Instance) {
    let follow = &*(*bone).callback_param().cast::<Follow>();
    if follow.of.is_null() {
        return;
    }
    let (now, hidden) = Instance::matrices(bone);
    *if is_visible(follow.of, follow.own) { now } else { hidden } = follow.place;
}

/// The bones of what it hangs on, among which is `bone`
unsafe fn bones_of_parent(t: T, bone: u16) -> Bones {
    let object = (*t).parent_object;
    if object.is_null() {
        let parent = (*t).parent;
        return if parent.is_null() { null_mut() } else { bones(parent) };
    }
    let mut found = null_mut();
    if (*t).whole.seen.kind == HUD {
        if let Some(item) = super::host::item_of(object) {
            found = super::host::item_bones(item);
        } else if host::is_player(object) {
            found = at::arm(bone).0;
        }
    }
    if found.is_null() {
        show::bones_of(host::object_look(object))
    } else {
        found
    }
}

pub unsafe fn update_follows(t: T) {
    while let Some(follow) = (*t).gone.pop() {
        free(follow);
    }
    let mut last = None;
    while let Some((&own, &follow)) = {
        let from = last.map_or(Bound::Unbounded, Bound::Excluded);
        (*t).follows.range((from, Bound::Unbounded)).next()
    } {
        last = Some(own);
        if let Some(function) = &(*follow).function {
            let b = bones(t);
            if !is_there(t, own) {
                continue; // it has another model now
            }
            // Where it would be without this
            let ByValue(place) = function.ask((New(*models::bone_before(b, own)), Text(models::bone_name(b, own))));
            (*follow).place = place;
            continue;
        }
        let bone = (*follow).bone;
        let parent = bones_of_parent(t, bone);
        if !parent.is_null() {
            let is_there = bone < models::bone_count(parent);
            (*follow).place = if is_there { *models::bone(parent, bone) } else { Matrix::IDENTITY };
        }
    }
}
