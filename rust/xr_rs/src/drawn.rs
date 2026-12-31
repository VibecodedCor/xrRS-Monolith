//! What can be drawn, an `IRenderable`: an object of the game, particles, or something that hangs on somebody. What the renderer asks of one
//! while it makes a picture. Each of the three does it in its own way.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::attached::{self, life as hung};
use crate::graphics::hands as models;
use crate::graphics::scene::{xr_rs_scene_add, Scene};
use crate::math::Vec3;
use crate::object::{form_of, Object};
use crate::spatial::Thing;
use crate::whole::{Deed, What};
use core::ffi::c_void;
use core::ptr::null_mut;

/// The address of its `IRenderable`
pub(crate) type Drawn = *mut c_void;

/// `u16(-1)`: it belongs to no object.
const NOBODY: u32 = 0xffff;
/// Where its place in the level is in an `IRenderable`, as `src/xrEngine/xr_rs_things.cpp` checks
pub(crate) const PLACE: usize = 8;

enum Is {
    Object(Object),
    Particles,
    Hung(attached::T),
}

/// The object that this is. None for particles, and for what hangs on somebody
///
/// # Safety
/// It is there.
pub(crate) unsafe fn object(it: Drawn) -> Option<Object> {
    Object::new((*it.byte_add(PLACE).cast::<*mut Thing>().read()).object())
}

unsafe fn known(it: Drawn) -> Is {
    if let Some(object) = object(it) {
        return Is::Object(object);
    }
    // Only particles never get light of their own.
    if (*form_of(it)).may_have_light == 0 { Is::Particles } else { Is::Hung(it.cast()) }
}

/// How hot, how transparent and how glowing
pub(crate) unsafe fn looks(it: Drawn) -> Vec3 {
    object(it).map_or(Vec3::ZERO, |object| object.looks())
}
/// Throws shadows, or gets them
pub(crate) unsafe fn has_shadows(it: Drawn) -> bool {
    object(it).is_some_and(Object::has_shadows)
}
/// The number of the object that it is a part of, 65535 for none
pub(crate) unsafe fn number(it: Drawn) -> u32 {
    match known(it) {
        Is::Object(object) => object.id().into(),
        Is::Particles => NOBODY,
        // whose picture had it last
        Is::Hung(thing) => (*thing).whole.seen.owner.into(),
    }
}
/// `renderable_Root`: with whom it is drawn. Null: by itself
pub(crate) unsafe fn root(it: Drawn) -> Drawn {
    match known(it) {
        Is::Object(object) => object.parent().map_or(null_mut(), |_| of(object.root())),
        Is::Particles => null_mut(),
        Is::Hung(thing) => hung::drawn_with(thing).cast(),
    }
}
/// `renderable_Render`
pub(crate) unsafe fn show(it: Drawn, scene: *mut Scene) {
    match known(it) {
        Is::Object(object) => show_object(object, scene),
        Is::Particles => {
            let form = form_of(it);
            let look = (*form).visual;
            if !look.is_null() {
                xr_rs_scene_add(scene, look.cast(), &raw const (*form).place);
                models::seen_in(look.cast(), (*crate::engine_device::data()).frame);
            }
        }
        Is::Hung(thing) => hung::draw_here(thing, scene),
    }
}
pub(crate) unsafe fn show_object(it: Object, scene: *mut Scene) {
    it.is_told(Deed::of(What::Drawn, 0, scene));
}
/// `renderable_RenderUI`: it draws what is on its own screen.
pub(crate) unsafe fn show_screens(it: Drawn) {
    if let Is::Hung(thing) = known(it) {
        attached::show::draw_screens(thing);
    }
}
/// The `IRenderable` of an object
pub(crate) fn of(object: Object) -> Drawn {
    object.form().wrapping_byte_sub(crate::object::FORM_OF_DRAWN).cast()
}
