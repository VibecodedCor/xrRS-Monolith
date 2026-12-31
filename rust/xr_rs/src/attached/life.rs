//! From the first moment of something attached to its last, and what the engine finds it by.

use super::host::{self, Name};
use super::{body, bones, doors, family, shape, show, Thing, T};
use crate::collide_form::xr_rs_form_free;
use crate::creatures;
use crate::graphics::hands;
use crate::graphics::light_track::xr_rs_track_free;
use crate::graphics::scene::Scene;
use crate::math::Matrix;
use crate::object::Form;
use crate::scripts::bind::offer::Text;
use crate::shader_bus_ffi::{self as bus, xr_rs_sb_forget};
use crate::{level_space, spatial};
use core::ptr::{null, null_mut};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// It belongs to nobody yet, and is not in the tree of the level.
pub unsafe fn new(name: Text, model: Text) -> T {
    let tree = spatial::new_thing(doors::RENDERABLE, level_space::of_objects(), null_mut());
    let t = Box::into_raw(Box::new(Thing {
        _functions: 0,
        tree,
        form: Form { place: Matrix::IDENTITY, visual: null_mut(), light: null_mut(), may_have_light: 1, bus_mask: 0, bus_values: null_mut() },
        solid: null_mut(),
        whole: crate::gear::attachment::Whole::new(),
        at: null_mut(),
        name: host::name(name),
        model: host::name(Text(c"".as_ptr())),
        object: null_mut(),
        item: null_mut(),
        top: null_mut(),
        body: null_mut(),
        light: null_mut(),
        parent: null_mut(),
        parent_object: null_mut(),
        children: BTreeMap::new(),
        follows: BTreeMap::new(),
        gone: Vec::new(),
        lost: Vec::new(),
        motion: host::name(Text(c"idle".as_ptr())),
        solids: Vec::new(),
        window: None,
        screen: Name::NONE,
        userdata: None,
        on_touch: None,
        on_end: None,
    }));
    (*t).at = &raw mut (*t).form.place;
    (*host::tree(t)).shows(t.cast(), null());
    show::load(t, model, false);
    show::play(t, Text(c"idle".as_ptr()), false, 1.0);
    (*t).solid = shape::new(t);
    (*host::tree(t)).shows(t.cast(), (&raw const (*t).solid).cast());
    t
}

/// Those that are to be deleted before the next picture
static GOING: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn going() -> MutexGuard<'static, Vec<usize>> {
    GOING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `DestroyDeferred`: nobody finds it any more, but the picture that is being drawn may still have its model. Whoever it hung on has let
/// go of it.
pub unsafe fn delete_later(t: T) {
    host::tree_out(t);
    ((*t).parent, (*t).parent_object, (*t).whole.seen.on_level) = (null_mut(), null_mut(), false);
    let mut going = going();
    if !going.contains(&(t as usize)) {
        going.push(t as usize);
    }
}

/// `DestroyPending`: while nothing is drawn. What goes with one of them may let others go.
pub(crate) unsafe fn delete_going() {
    loop {
        let all = core::mem::take(&mut *going());
        if all.is_empty() {
            return;
        }
        all.into_iter().for_each(|t| delete(t as T));
    }
}

/// It leaves the world, and then all things that hang on it.
pub unsafe fn delete(t: T) {
    body::drop_own(t);
    host::tree_out(t);
    show::stop_standing(t);
    (*host::tree(t)).shows(t.cast(), null());
    xr_rs_form_free(core::mem::replace(&mut (*t).solid, null_mut()));
    host::drop_model(t);
    while let Some((_, (_, child))) = (*t).children.pop_first() {
        delete(child);
    }
    bones::free_all(t);
    xr_rs_track_free((*t).form.light.cast());
    xr_rs_sb_forget(bus::game(), t.cast());
    (*host::tree(t)).shows(null_mut(), null());
    drop(Box::from_raw(t));
}

/// In whose place it is drawn: the `IRenderable` of an object or of another one. Null for its own
pub unsafe fn drawn_with(t: T) -> *mut host::Drawn {
    match family::drawn_with(t) {
        None => null_mut(),
        Some(Ok(object)) => host::drawn_object(host::known(object).root()),
        Some(Err(top)) => host::drawn(top),
    }
}
pub unsafe fn draw_here(t: T, scene: *mut Scene) {
    let at = *(*t).at;
    show::draw_at(t, &at, scene);
}

/// What hangs on the camera of the player is drawn. `camera`: where that is
pub(crate) unsafe fn draw_on_camera(scene: *mut Scene, camera: &Matrix) {
    /// `ShaderBus::hud_cam`
    const TAG: u32 = 0x100;
    let Some(player) = creatures::player() else { return };
    let all = super::owner::of(player.address().cast());
    if (*all).is_empty() {
        return;
    }
    (*scene).set_of_hands(true);
    (*scene).set_on_camera(true);
    crate::graphics::scene::draws_as(scene, player);
    (*scene).tag = TAG;
    super::owner::each(all, |t| {
        if (*t).whole.seen.kind == super::CAMERA {
            super::place::update(t, null_mut(), camera);
            draw_here(t, scene);
        }
    });
    (*scene).set_on_camera(false);
    (*scene).set_of_hands(false);
}

/// The bones of an item in the hands have moved: its box and its ball get large enough for what hangs on it. In the world:
/// `make_room` of [`crate::game_object::life`]
pub unsafe extern "C-unwind" fn room_in_hands(bones: *const crate::graphics::skeleton::body::Body) {
    use crate::engine_settings::flags::rsDBGDrawVisBoxes;
    use crate::graphics::settings::psDeviceFlags2;
    use crate::items::hand_calls::Hand;
    const BROWN: u32 = 0xff64_6400;
    let bones = bones.cast_mut();
    let item = hands::watcher(bones);
    if item.is_null() {
        return;
    }
    let item = Hand::new(item.cast());
    super::owner::grow(super::owner::of(item.address().cast()), bones, super::HUD);
    if psDeviceFlags2.get() & rsDBGDrawVisBoxes != 0 {
        let look = hands::look(bones);
        let middle = Matrix { c: (*hands::ball(look)).p, ..Matrix::IDENTITY };
        let size = &*hands::range(look);
        crate::debug_shapes::cube(&(*item.on_screen()).place.mul_43(&middle), (size.max - size.min) * 0.5, BROWN, true);
    }
}
