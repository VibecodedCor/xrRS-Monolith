//! Its body: one of its own in the level, or solids in the body of the object that it hangs on.

use super::bones::bones;
use super::family::whole_scale;
use super::host::{self, frame, Object, Shell};
use super::{place, T, WORLD};
use crate::text_and_console::settings::say;
use crate::gear::attachments::{unscaled, Solid};
use crate::graphics::hands::is_solid;
use crate::math::{Matrix, Vec3};
use crate::scripts::solid_bodies;
use crate::object::Object as Known;
use crate::physics::{hands, made};
use crate::scripts::bind::offer::{New, Pointer, Text};
use core::ffi::c_void;
use core::ptr::null_mut;

/// Makes its own body, if its model has solids. One that it has goes.
pub unsafe fn make(t: T) {
    drop_own(t);
    let model = bones(t);
    if !is_solid(model) {
        return say("[Script Attachment]: Failed to create physics shell!");
    }
    let body = made::of_bones(model, null_mut());
    (*t).body = body;
    let at = (*t).at;
    *hands::frame(body) = *at;
    hands::activate(body, at, at);
    hands::resist_air_as_usual(body);
    hands::stretch(body, &raw const (*t).whole.seen.hung.scale);
    if (*t).whole.seen.is_frozen {
        fix(body, true);
    }
    hands::ignore_level(body, (*t).whole.seen.is_frozen);
    let whom = t.cast();
    for part in parts(body) {
        for solid in solids(part) {
            hands::solid_of_attached(solid, whom);
        }
    }
}

pub unsafe fn renew(t: T) {
    if !(*t).body.is_null() {
        make(t);
    }
}

pub unsafe fn drop_own(t: T) {
    let body = (*t).body;
    if !body.is_null() {
        made::free(body);
        (*t).body = null_mut();
    }
}

unsafe fn parts(body: Shell) -> impl Iterator<Item = hands::Part> {
    (0..hands::part_count(body)).map(move |i| unsafe { hands::part(body, i) })
}

/// Those that it has now
unsafe fn solids(part: hands::Part) -> Vec<hands::Solid> {
    (0..hands::solid_count(part)).map(|i| unsafe { hands::solid(part, i) }).collect()
}

unsafe fn fix(body: Shell, on: bool) {
    for part in parts(body) {
        hands::fix(part, on);
    }
}

pub unsafe fn freeze(t: T, on: bool) {
    let body = (*t).body;
    if !body.is_null() && (*t).whole.seen.is_frozen != on {
        (*t).whole.seen.is_frozen = on;
        fix(body, on);
        hands::ignore_level(body, on);
    }
}

/// Its body goes where it is.
pub unsafe fn put(t: T) {
    let (body, at) = ((*t).body, (*t).at);
    hands::put(body, at);
    *hands::frame(body) = *at;
    hands::activate(body, at, at);
    hands::wake(body, true);
    if (*t).whole.seen.is_frozen {
        fix(body, true);
    }
    hands::place(body, at);
}

// ---- In the body of its object

/// The body of an object that can have more solids, which is then where the object is. Nothing if its model has no solids
unsafe fn room_in(t: T, o: *mut Object) -> Shell {
    if !is_solid(bones(t)) {
        return null_mut();
    }
    let body = host::object_body(o);
    // Right after it has come, its body does not know yet where it is.
    if !body.is_null() && host::known(o).spawned_at() == frame() {
        hands::shown(body, &raw mut (*host::known(o).form()).place);
    }
    body
}

/// Its solids become a part of the body of the object that it hangs on.
pub unsafe fn join(t: T) {
    let top = (*t).top;
    if (*t).whole.seen.kind != WORLD || room_in(t, top).is_null() {
        return;
    }
    place::force(t, false);
    // They would be turned wrongly if the place had the scale.
    let at = unscaled(&*(*t).at);
    let scale = whole_scale(t);
    let body = host::object_body(top);
    if !body.is_null() {
        give_solids(t, body, &at, scale);
    }
}

/// They are made as a body of their own, and go from there.
unsafe fn give_solids(t: T, body: Shell, at: &Matrix, scale: Vec3) {
    let made = made::of_bones(bones(t), null_mut());
    *hands::frame(made) = *at;
    hands::activate_here(made, true, false);
    hands::resist_air_as_usual(made);
    let to = hands::part_above(body, (*t).whole.seen.bone);
    if !to.is_null() {
        let bone = hands::bone_of(to);
        for part in parts(made) {
            let all = solids(part);
            (*t).solids.extend(&all);
            let mass_center = *hands::own_center(part);
            for solid in all {
                resize(solid, scale, (*t).whole.seen.hung.scale, mass_center);
                hands::take_solid(part, solid);
                hands::give_solid(to, solid, bone);
            }
        }
    }
    made::free(made);
    if !to.is_null() {
        hands::wake(body, true);
    }
}

unsafe fn resize(solid: hands::Solid, scale: Vec3, own_scale: Vec3, mass_center: Vec3) {
    let mut size = Vec3::ZERO;
    let kind = hands::solid_kind(solid);
    if kind != 0 {
        hands::solid_size(solid, &mut size);
    }
    // Of a ball and a cylinder these are the radius and the height.
    let center = *hands::solid_center(solid);
    let mut new = Solid { kind, scale, own_scale, center, mass_center, size, radius: size.x, height: size.y, place: Vec3::ZERO };
    new.decide();
    if kind != 0 {
        hands::set_solid_size(solid, &if kind == crate::gear::attachments::BOX { new.size } else { Vec3::new(new.radius, new.height, 0.0) });
    }
    hands::put_solid(solid, &new.place);
}

pub unsafe fn leave(t: T) {
    if (*t).whole.seen.kind != WORLD || (*t).solids.is_empty() {
        return;
    }
    let body = host::object_body((*t).top);
    if body.is_null() {
        return;
    }
    let from = hands::part_above(body, (*t).whole.seen.bone);
    let solids = core::mem::take(&mut (*t).solids);
    if from.is_null() {
        return;
    }
    for solid in solids {
        hands::take_solid(from, solid);
        made::free_solid(solid);
    }
}

/// Its bones have changed, and with them its solids.
pub unsafe fn renew_all(t: T) {
    renew(t);
    if !(*t).top.is_null() && (*t).whole.seen.has_solids {
        leave(t);
        join(t);
    }
}

/// For scripts
pub unsafe fn script(t: T) -> *mut solid_bodies::Shell {
    solid_bodies::of_shell((*t).body)
}

/// `ObjectContactCallback`: its body touches something, and a script says whether it collides.
pub unsafe extern "C-unwind" fn touched(hits: *mut bool, is_first: bool, touch: *mut hands::Contact, of_first: *mut c_void, of_second: *mut c_void) {
    let t: T = hands::hangs(touch, !is_first).cast();
    // It may set another one.
    let Some(function) = t.as_ref().and_then(|t| t.on_touch.clone()) else { return };
    let mut side = hands::Toucher { holder: null_mut(), was_at: Vec3::ZERO, is_pushed: false };
    let other = if hands::toucher(touch, is_first, &mut side) { Known::of_holder(side.holder) } else { None };
    let other = other.map_or(Pointer(null_mut()), |other| other.for_scripts());
    let material = if is_first { of_second } else { of_first };
    let (mut normal, mut velocity) = (Vec3::ZERO, Vec3::ZERO);
    hands::touch_normal(touch, &mut normal);
    hands::speed((*t).body, &mut velocity);
    let normal = if is_first { normal } else { normal.neg() };
    let place = New((*(*t).at).c);
    *hits = function.ask((
        Pointer(t),
        place,
        New(velocity),
        other,
        Text(hands::material_name(material)),
        hands::is_passable(material),
        New(normal),
    ));
}
