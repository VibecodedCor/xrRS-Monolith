//! What the renderer still asks of classes that are C++: the game around a picture, and the things in it. `src/xrEngine/xr_rs_picture.cpp`
//! has a function `xr_cpp_picture_...` for each. Keep in step. Any of them may throw.

use crate::engine_cpp::imports;
use crate::engine_device::device::{device, DEVICE};
use crate::environment::Environment;
use crate::graphics::fog::host::Bodies;
use crate::graphics::light_track::{xr_rs_light_of, Track};
use crate::graphics::scene::Scene;
use crate::graphics::values::{Actor, Scripts};
use crate::math::{Matrix, Vec3};
use crate::object as known;
use crate::persistent;
use crate::spatial::{xr_rs_space_sector, Thing};
use crate::things::xr_rs_players;
use core::ffi::{c_char, c_void};
use core::mem::MaybeUninit;
use core::ptr::null_mut;
use core::sync::atomic::Ordering::Relaxed;

/// Of the game that runs. All of it stays as long as that.
pub(in crate::graphics) struct Game {
    /// Null before there is one
    pub weather: *const Environment,
    pub scripts: *const *mut Scripts,
    pub player: *const Actor,
    pub pda: *const [f32; 3],
    /// Everything is brighter with it: for night vision
    pub light_scale: *const f32,
}
/// What stays where it is
pub(in crate::graphics) struct Places {
    pub from_view: *const Matrix,
    pub from_project: *const Matrix,
    /// The camera of the scope is known.
    pub scope_is_ready: *const bool,
}
// SAFETY: they stay, and only the main thread writes what they point to.
unsafe impl Send for Places {}
unsafe impl Sync for Places {}

use crate::drawn::PLACE;
pub(crate) use crate::drawn::{of as drawn_object, Drawn};
pub(in crate::graphics) use crate::drawn::object;
/// `CObject`
type Object = *mut c_void;
/// `ISpatial`
type Place = *mut u8;

pub(in crate::graphics) fn the() -> &'static Places {
    static ALL: Places = {
        let device = &raw const DEVICE;
        // SAFETY: only addresses
        unsafe { Places { from_view: &raw const (*device).back.view, from_project: &raw const (*device).back.project, scope_is_ready: &raw const (*device).second.knows_camera } }
    };
    &ALL
}
/// This picture is for the scope.
pub(in crate::graphics) fn is_for_scope() -> bool {
    // SAFETY: the main thread draws, and only it writes there.
    unsafe { (*device()).second.is_drawn_in((*device()).data.frame) }
}
/// The game that runs
pub(in crate::graphics) fn now() -> Option<Game> {
    let (weather, scripts, player, pda, light_scale) = persistent::for_pictures()?;
    Some(Game { weather, scripts, player, pda, light_scale })
}

// ---- things. SAFETY of all: who has an address of one knows that it exists. ----

pub(in crate::graphics) use known::form_of as form;
pub(in crate::graphics) unsafe fn place(thing: Drawn) -> Place {
    thing.byte_add(PLACE).cast::<Place>().read()
}
/// Null if it shows nothing
pub(in crate::graphics) unsafe fn drawn(place: Place) -> Drawn {
    (*place.cast::<Thing>()).drawn()
}
/// Whose eyes the camera is in. Null if there is nobody, or if that one goes
pub(in crate::graphics) fn viewer() -> Drawn {
    let who = crate::the_level::is_there().then(|| known::Object::new(xr_rs_players[1].load(Relaxed))).flatten();
    who.filter(|who| !who.goes()).map_or(null_mut(), drawn_object)
}
/// `spatial_updatesector`: it learns in which room it is. For stalkers and mutants, whose place is at their feet, that is where they are higher up.
pub(in crate::graphics) unsafe fn find_room(place: Place) {
    let thing = place.cast::<Thing>();
    let mut at = (*thing).ball();
    if known::Object::new((*thing).object()).is_some_and(|object| object.is(known::Kind::CustomMonster)) {
        at.p.y += at.r * 0.5;
    }
    xr_rs_space_sector(thing, &at.p);
}
/// How it is lit. Null if it is not to know
pub(crate) unsafe fn light(thing: Drawn) -> *mut Track {
    xr_rs_light_of(form(thing).cast())
}
