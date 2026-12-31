//! What hangs on an object or in the level, and what is done with all of it.
//!
//! Each of them may run a script that takes away others or itself, so nothing here keeps a reference while one of them works.

use super::host::{self, Bones, Face, Graph, Name, Object};
use super::{family, life, place, show, HUD, T, WORLD};
use crate::graphics::hands::calculate_anew;
use crate::math::Matrix;
use crate::scripts::bind::offer::{LuaFunction, Pointer, Text};
use crate::scripts::lua::State;
use core::ffi::c_int;
use core::ops::Bound;
use core::ptr::{null, null_mut};
use std::collections::BTreeMap;

/// By the place of their names, which is the order in which the engine goes through them. `XrRsAttachments`
pub type Named = BTreeMap<usize, (Name, T)>;

/// Those of an object, or of the level for null
pub(crate) unsafe fn of(object: *mut Object) -> *mut Named {
    host::object_things(object)
}

/// The one behind that with the name `last`
pub unsafe fn next(all: *const Named, last: Option<usize>) -> Option<(Name, T)> {
    let from = last.map_or(Bound::Unbounded, Bound::Excluded);
    (*all).range((from, Bound::Unbounded)).next().map(|(_, &one)| one)
}

/// Does something with all of them, also if some come or go meanwhile.
pub unsafe fn each(all: *const Named, mut what: impl FnMut(T)) {
    let mut last = None;
    while let Some((name, t)) = next(all, last) {
        what(t);
        last = Some(name.id);
    }
}

pub unsafe fn each_of(object: *mut Object, what: impl FnMut(T)) {
    each(of(object), what);
}

/// Asks a function of a script about each that is there now, until it says to stop. It may take away any of them.
pub unsafe fn ask(all: *const Named, function: LuaFunction) {
    let names: Vec<Name> = (*all).values().map(|&(name, _)| name).collect();
    for name in names {
        if find(all, name).is_some_and(|t| function.ask((Text(name.text), Pointer(t)))) {
            return;
        }
    }
}

pub unsafe fn find(all: *const Named, name: Name) -> Option<T> {
    (*all).get(&name.id).map(|&(_, t)| t)
}

/// It takes the place of one with the same name, which is deleted.
pub unsafe fn add(object: *mut Object, name: Name, t: T) {
    let all = of(object);
    remove(object, name, true);
    if (*all).is_empty() && !object.is_null() {
        host::object_follows(object, true);
    }
    (*all).insert(name.id, (name, t));
    refresh(object, (*t).whole.seen.kind);
}

pub unsafe fn remove(object: *mut Object, name: Name, deletes: bool) {
    let all = of(object);
    let Some(t) = find(all, name) else { return };
    let kind = (*t).whole.seen.kind;
    family::leave_body(t);
    if deletes {
        life::delete_later(t);
    }
    (*all).remove(&name.id);
    if (*all).is_empty() && !object.is_null() {
        host::object_follows(object, false);
    }
    refresh(object, kind);
}

/// It has another name from now on, and is not known by the old one any more.
pub unsafe fn rename(object: *mut Object, name: Name, t: T) {
    let all = of(object);
    match find(all, name) {
        None => add(object, name, t),
        Some(other) => {
            life::delete_later(other);
            (*all).insert(name.id, (name, t));
        }
    }
}

/// The box of the object, or of its item in hands, takes them up.
pub unsafe fn refresh(object: *mut Object, kind: u16) {
    if object.is_null() {
        return;
    }
    let bones = match kind {
        WORLD => show::bones_of(host::object_look(object)),
        HUD => {
            super::host::item_of(object).map_or(null_mut(), |item| super::host::item_bones(item))
        }
        _ => return,
    };
    if !bones.is_null() {
        calculate_anew(bones);
    }
}

/// Deletes all of them.
pub unsafe fn clear(all: *mut Named) {
    while let Some((&id, &(_, t))) = (*all).first_key_value() {
        life::delete(t);
        (*all).remove(&id);
    }
}

// ---- by the name that a script says

/// Null if there is none with this name
pub unsafe fn named(all: *const Named, name: Text) -> *mut Face {
    if (*all).is_empty() {
        return null_mut();
    }
    find(all, host::name(name)).unwrap_or(null_mut())
}

/// Deletes it. `object` is null for the level.
pub unsafe fn remove_named(object: *mut Object, name: Text) {
    if !(*of(object)).is_empty() {
        remove(object, host::name(name), true);
    }
}

/// The same, but only if this one hangs there
pub unsafe fn remove_this(object: *mut Object, face: *mut Face) {
    if face.is_null() {
        return;
    }
    let t = face;
    if find(of(object), (*t).name) == Some(t) {
        remove(object, (*t).name, true);
    }
}

pub unsafe fn ask_script(all: *const Named, l: *mut State, function: c_int) {
    ask(all, LuaFunction { l, at: function });
}

/// A frame. Those of an object whose model somebody else shows are placed there.
pub unsafe fn update(object: *mut Object, frame: u32) {
    each_of(object, |t| {
        show::update(t, frame);
        if object.is_null() {
            place::update(t, null_mut(), null());
        } else if (*t).whole.seen.kind == WORLD && (*host::object_shown_by(object)).is_null() {
            place::update(t, show::bones_of(host::object_look(object)), &raw const (*host::known(object).form()).place);
        }
    });
}

/// Together with their object
pub unsafe fn draw(object: *mut Object, g: *mut Graph) {
    each_of(object, |t| {
        if (*t).whole.seen.kind == WORLD {
            let at: Matrix = host::known(object).place();
            show::draw(t, show::bones_of(host::object_look(object)), &at, g);
        }
    });
}

/// Makes room for those of a kind in the box and the ball of the model `b`, if its bones have put these anew.
pub unsafe fn grow(all: *const Named, b: Bones, kind: u16) {
    if crate::graphics::hands::is_range_new(b) {
        show::grow(all, b, kind);
    }
}

/// Their object has a body from now on, or none.
pub unsafe fn join(all: *const Named, joins: bool) {
    each(all, |t| if joins { family::join_body(t) } else { family::leave_body(t) });
}

const _: () = assert!(size_of::<Named>() == 24);
