//! Where something attached is, from frame to frame.

use crate::camera_lists;
use crate::scripts::lights::xr_rs_script_light_put;
use super::host::{self, item_bones, item_of, Bones};
use super::{body, bones, family, show, CAMERA, HUD, T, WORLD};
use crate::gear::attachments::seen;
use crate::graphics::hands as models;
use crate::items::hand_calls::Hand;
use crate::items::on_screen::Hands;
use crate::math::{Matrix, Vec3};
use crate::physics::hands;
use core::ptr::null_mut;

/// The bone of `parent` that it hangs on
pub unsafe fn bone_of(t: T, parent: Bones) -> *mut Matrix {
    bone_or_root(parent, (*t).whole.seen.bone)
}

pub unsafe fn bone_or_root(b: Bones, bone: u16) -> *mut Matrix {
    models::bone(b, if models::bone_count(b) > bone { bone } else { models::root(b) })
}

/// Where it is on something at `parent`. A script may have tied its first bone to one of the parent's, then it does not go with the
/// bone that it hangs on.
pub unsafe fn placed(t: T, model: Bones, parent: &Matrix) -> Matrix {
    let is_tied = (*t).follows.get(&0).is_some_and(|&f| (*f).bone != super::NO_BONE);
    let bone = (!model.is_null() && !is_tied).then(|| *bone_of(t, model));
    (*t).whole.place(parent, bone.as_ref())
}

unsafe fn has_free_body(t: T) -> bool {
    let body = (*t).body;
    !body.is_null() && hands::is_active(body) && !(*t).whole.seen.is_frozen
}

/// In the level it goes with its body.
unsafe fn follow_body(t: T) {
    hands::place((*t).body, (*t).at);
    (*t).whole.body_moved(&*(*t).at);
}

pub unsafe fn update(t: T, model: Bones, parent: *const Matrix) {
    (*t).whole.seen.place_before = *(*t).at;
    if (*t).whole.seen.on_level {
        if has_free_body(t) {
            follow_body(t);
            moved(t);
            host::tree_updated(t);
        }
        return;
    }
    *(*t).at = placed(t, model, &*parent);
    moved(t);
    family::each(t, |child| update(child, bones::bones(t), (*t).at));
}

/// What stands on it goes with it.
unsafe fn moved(t: T) {
    let light = (*t).light;
    if !light.is_null() {
        let bone = bone_or_root(bones::bones(t), (*t).whole.seen.light_bone);
        xr_rs_script_light_put(light.cast(), &seen(&*(*t).at, &*bone, None));
    }
    show::each_of_owner(t, |other| update(other, bones::bones(t), (*t).at));
}

/// The left arm has the first bones of the hands.
pub const LEFT_ARM_ENDS: u16 = 21;

/// The arm that a bone of the hands is in
pub unsafe fn arm(bone: u16) -> (Bones, Matrix) {
    let hand = usize::from(bone < LEFT_ARM_ENDS);
    Hands::now().map_or((null_mut(), Matrix::IDENTITY), |hands| (hands.bones(hand), hands.seen().place[hand]))
}

unsafe fn in_hands(item: Hand) -> Matrix {
    let by = item.it().shown_by;
    if by.is_null() {
        (*item.on_screen()).place
    } else {
        *(*by).at
    }
}

/// Puts it where it belongs at once, instead of when what it hangs on is updated.
pub unsafe fn force(t: T, with_children: bool) {
    (*t).whole.seen.place_before = *(*t).at;
    let object = (*t).parent_object;
    if (*t).whole.seen.on_level {
        if has_free_body(t) {
            follow_body(t);
            host::tree_updated(t);
        }
    } else if !object.is_null() {
        let (mut model, mut parent) = (null_mut(), Matrix::IDENTITY);
        match (*t).whole.seen.kind {
            HUD if host::is_player(object) => (model, parent) = arm((*t).whole.seen.bone),
            HUD => {
                if let Some(item) = item_of(object) {
                    (model, parent) = (item_bones(item), in_hands(item));
                }
            }
            WORLD => {
                model = show::bones_of(host::object_look(object));
                let by = *host::object_shown_by(object);
                parent = if by.is_null() { host::known(object).place() } else { *(*by).at };
            }
            CAMERA => {
                parent = *(*t).at;
                if host::is_player(object) {
                    parent = camera_lists::of_player().map_or(parent, |cameras| cameras.place());
                }
            }
            _ => {}
        }
        *(*t).at = placed(t, model, &parent);
    } else if !(*t).parent.is_null() {
        let parent = (*t).parent;
        let bone = *bone_of(t, bones::bones(parent));
        *(*t).at = (*t).whole.place(&*(*parent).at, Some(&bone));
    } else {
        *(*t).at = (*t).whole.place(&Matrix::IDENTITY, None);
    }
    if with_children {
        family::each(t, |child| force(child, true));
    }
}

/// It hangs differently now.
pub unsafe fn settle(t: T) {
    (*t).whole.settle();
    if (*t).whole.seen.on_level {
        *(*t).at = (*t).whole.seen.hung.place;
        if !(*t).body.is_null() {
            body::put(t);
        }
        host::tree_moved(t);
    }
    // Its shapes in the body of the object are made for the place where it hangs.
    if !(*t).top.is_null() {
        family::leave_body(t);
        family::join_body(t);
    }
    show::refresh(t, (*t).whole.seen.kind);
}

pub unsafe fn set_scale(t: T, scale: Vec3) {
    (*t).whole.seen.hung.scale = scale;
    if !(*t).whole.seen.on_level {
        return settle(t);
    }
    let body = (*t).body;
    if body.is_null() {
        return;
    }
    hands::stretch(body, &scale);
    if (*t).whole.seen.is_frozen {
        settle(t);
    } else {
        hands::wake(body, true);
        host::tree_moved(t);
    }
}

/// What the owner of its screen sees it on: for a script that asks where a shape is from there
pub unsafe fn owner_place(t: T) -> Matrix {
    let top = (*t).top;
    if top.is_null() {
        return *(*family::root(t)).at;
    }
    if (*t).whole.seen.kind == HUD {
        if let Some(item) = item_of(top) {
            return in_hands(item);
        }
        if host::is_player(top) {
            return arm((*family::root(t)).whole.seen.bone).1;
        }
    }
    host::known(top).place()
}
