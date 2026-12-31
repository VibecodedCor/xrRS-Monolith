//! What hangs on what.

use crate::creatures;
use crate::graphics::light_track::xr_rs_track_copy;
use crate::scripts::models::xr_rs_script_bone;
use super::host::{self, Name, Object};
use super::{body, bones, life, owner, show, T, WORLD};
use crate::math::Vec3;
use crate::scripts::bind::offer::Text;
use core::ptr::null_mut;

/// Does something with all children, also if some come or go meanwhile.
pub unsafe fn each(t: T, what: impl FnMut(T)) {
    owner::each(&raw const (*t).children, what);
}

/// What it hangs on in the end, or itself
pub unsafe fn root(t: T) -> T {
    let mut root = t;
    while !(*root).parent.is_null() {
        root = (*root).parent;
    }
    root
}

/// Its scale together with that of all it hangs on
pub unsafe fn whole_scale(t: T) -> Vec3 {
    let mut scale = Vec3::splat(1.0);
    let mut parent = (*t).parent;
    while !parent.is_null() {
        scale = scale.mul_v((*parent).whole.seen.hung.scale);
        parent = (*parent).parent;
    }
    scale.mul_v((*t).whole.seen.hung.scale)
}

/// In whose place it is drawn in the world: the object that its top hangs on, or its top. A chain that goes round has no top, and
/// nothing draws it.
pub unsafe fn drawn_with(t: T) -> Option<Result<*mut Object, T>> {
    let (mut top, mut ahead) = (t, t);
    while !(*top).parent.is_null() {
        top = (*top).parent;
        for _ in 0..2 {
            if !ahead.is_null() {
                ahead = (*ahead).parent;
            }
        }
        if ahead == top {
            return None;
        }
    }
    if (*top).whole.seen.kind != WORLD {
        return None;
    }
    if !(*top).parent_object.is_null() {
        return Some(Ok((*top).parent_object));
    }
    (top != t).then_some(Err(top))
}

/// Without deleting it
unsafe fn leave_parent(t: T) {
    if !(*t).top.is_null() {
        leave_body(t);
    }
    if !(*t).parent.is_null() {
        remove((*t).parent, (*t).name, false);
    }
    if !(*t).parent_object.is_null() {
        owner::remove((*t).parent_object, (*t).name, false);
    }
    if (*t).whole.seen.on_level {
        owner::remove(null_mut(), (*t).name, false);
        host::tree_out(t);
    }
    (*t).whole.seen.on_level = false;
    (*t).parent_object = null_mut();
    (*t).parent = null_mut();
}

pub unsafe fn set_parent(t: T, parent: T) {
    if parent.is_null() || (*t).parent == parent {
        return;
    }
    leave_parent(t);
    (*t).parent = parent;
    add(parent, (*t).name, t);
    set_top(t, (*parent).top);
    join_body(t);
}

pub unsafe fn set_parent_object(t: T, object: *mut Object) {
    if object.is_null() || (*t).parent_object == object {
        return;
    }
    leave_parent(t);
    (*t).parent_object = object;
    owner::add(object, (*t).name, t);
    set_top(t, object);
    join_body(t);
}

pub unsafe fn set_parent_level(t: T) {
    if (*t).whole.seen.on_level {
        return;
    }
    leave_parent(t);
    (*t).whole.seen.on_level = true;
    set_top(t, null_mut());
    owner::add(null_mut(), (*t).name, t);
    host::tree_in(t);
    host::tree_moved(t);
    body::make(t);
    // It is lit as the player is, until it has its own light.
    let light = host::light(host::drawn(t));
    let player = creatures::player().map_or(null_mut(), |player| host::light(host::drawn_object(player)));
    if !light.is_null() && !player.is_null() {
        xr_rs_track_copy(light, player);
    }
}

unsafe fn set_top(t: T, top: *mut Object) {
    (*t).top = top;
    each(t, |child| set_top(child, top));
}

/// It takes the place of one with the same name, which is deleted.
pub unsafe fn add(t: T, name: Name, child: T) {
    remove(t, name, true);
    (*t).children.insert(name.id, (name, child));
    show::refresh(t, (*child).whole.seen.kind);
}

pub unsafe fn new(name: Text, model: Text) -> T {
    life::new(name, model)
}

pub unsafe fn new_child(t: T, name: Text, model: Text) -> T {
    let child = new(name, model);
    remove(t, host::name(name), true);
    set_parent(child, t);
    child
}

pub unsafe fn child(t: T, name: Name) -> Option<T> {
    owner::find(&raw const (*t).children, name)
}

pub unsafe fn remove(t: T, name: Name, deletes: bool) {
    let Some(child) = child(t, name) else { return };
    let kind = (*child).whole.seen.kind;
    leave_body(child);
    if deletes {
        life::delete_later(child);
    }
    (*t).children.remove(&name.id);
    show::refresh(t, kind);
}

/// It takes the place of one that has the name already.
pub unsafe fn rename(t: T, name: Name) {
    let object = (*t).parent_object;
    let parent = (*t).parent;
    if (*t).whole.seen.on_level || !object.is_null() {
        let object = if (*t).whole.seen.on_level { null_mut() } else { object };
        owner::remove(object, (*t).name, false);
        owner::rename(object, name, t);
    } else if !parent.is_null() {
        remove(parent, (*t).name, false);
        match child(parent, name) {
            None => add(parent, name, t),
            Some(other) => {
                life::delete_later(other);
                (*parent).children.insert(name.id, (name, t));
            }
        }
    }
    (*t).name = name;
}

/// Its shapes become a part of the body of the object that it hangs on, and those of its children.
pub unsafe fn join_body(t: T) {
    if (*t).top.is_null() {
        return;
    }
    if (*t).whole.seen.has_solids {
        body::join(t);
    }
    each(t, |child| join_body(child));
}

pub unsafe fn leave_body(t: T) {
    if (*t).top.is_null() {
        return;
    }
    body::leave(t);
    each(t, |child| leave_body(child));
}

pub unsafe fn use_solids(t: T, on: bool) {
    if (*t).whole.seen.has_solids == on || (*t).top.is_null() {
        return;
    }
    (*t).whole.seen.has_solids = on;
    if on {
        body::join(t);
    } else {
        body::leave(t);
    }
}

pub unsafe fn set_bone(t: T, bone: u16) {
    if (*t).whole.seen.bone == bone {
        return;
    }
    if !(*t).top.is_null() {
        leave_body(t);
        (*t).whole.seen.bone = bone;
        join_body(t);
    }
    (*t).whole.seen.bone = bone;
    show::refresh(t, (*t).whole.seen.kind);
}

/// The bone of what it hangs on
pub unsafe fn bone_of_parent(t: T, name: Text) -> u16 {
    if !(*t).parent_object.is_null() {
        return xr_rs_script_bone(host::object_script((*t).parent_object), name, (*t).whole.seen.kind == super::HUD);
    }
    if (*t).parent.is_null() {
        0
    } else {
        bones::find((*t).parent, name)
    }
}
