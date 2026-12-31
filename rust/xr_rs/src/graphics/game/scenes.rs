//! What a picture shows, and the maps of lights ([`Scene`]): the lists there are, and what they ask of the things in the game.

use super::face::{self, form, place, Drawn};
use super::screen::Shared;
use crate::area;
use crate::engine_device::data;
use crate::frustum::Frustum;
use crate::graphics::light_track::{xr_rs_track_update, Track};
use crate::graphics::scene::{xr_rs_scene_add, xr_rs_scene_add_screen, xr_rs_scene_new, xr_rs_scene_object, Finder, Holder, Scene};
use crate::interface::overlay::{xr_rs_overlay_draw_hands, xr_rs_overlay_is_there};
use crate::math::Matrix;
use crate::object::Object;
use crate::shader_bus_ffi::{self as bus, xr_rs_sb_mask_holders};
use crate::graphics::hands;
use crate::spatial::{self, Thing};
use crate::things::be_crow;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

/// `STYPE_*`
const RENDERABLE: u32 = 1;
const LIGHT: u32 = 1 << 1;
const SHADOW: u32 = 1 << 9;
const PARTICLE: u32 = 1 << 10;
/// `VQ_HOM`, `VQ_SSA` and `VQ_FADE`: openings are not looked through that are hidden or small, and small ones are drawn over.
const PICTURE: u32 = 7;

unsafe extern "C-unwind" fn layer_root(object: *mut c_void) -> bool {
    let frame = &*bus::xr_rs_sb_frame(bus::game());
    frame.layer_roots.iter().any(|&root| root as usize == object as usize)
}
unsafe extern "C-unwind" fn in_view(scene: *mut Scene, kinds: u32, view: &Frustum, count: &mut u32) -> *const *mut u8 {
    let found = Scene::found(scene);
    found.clear();
    if let Some(things) = area::things() {
        things.in_frustum(kinds, view, found);
    }
    *count = found.len() as u32;
    found.as_ptr().cast()
}
unsafe extern "C-unwind" fn update_sector(place: *mut u8) {
    face::find_room(place);
}
unsafe extern "C-unwind" fn on_layer(place: *mut u8, layer: u32) -> bool {
    let thing = face::drawn(place);
    !thing.is_null() && ((*form(thing)).bus_mask & layer != 0 || layer_root(thing))
}
/// `eIgnoreOptimization`
unsafe extern "C-unwind" fn always(place: *mut u8) -> bool {
    let drawn = face::drawn(place);
    if drawn.is_null() {
        return false;
    }
    let look: *const crate::graphics::model::Visual = (*form(drawn)).visual.cast();
    !look.is_null() && (*look).is_always_drawn()
}
/// Of a thing that may be drawn soon. It learns in which room it is, for who draws it.
pub(crate) unsafe fn bones_of(thing: &spatial::Shared) -> Option<hands::Bones> {
    const SHOWN: u32 = 1 | 1 << 9; // or only its shadow
    const NO_BODY: u32 = 1 << 1 | 1 << 10; // lamps and particles
    let place = thing.address().cast();
    face::find_room(place);
    let kind = thing.body().kind;
    if kind & NO_BODY != 0 || kind & SHOWN == 0 {
        return None;
    }
    let drawn = face::drawn(place);
    if drawn.is_null() {
        return None;
    }
    let look: hands::Look = (*form(drawn)).visual.cast();
    (!look.is_null()).then(|| hands::bones(look)).filter(|bones| !bones.is_null())
}
/// The light on the one whose eyes the camera is in, and on another one with each picture
unsafe extern "C-unwind" fn track(places: *const *mut u8, count: u32) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let update = |thing: Drawn| {
        if !thing.is_null() {
            let light: *mut Track = face::light(thing);
            if !light.is_null() {
                xr_rs_track_update(light, thing);
            }
        }
    };
    update(face::viewer());
    let next = NEXT.fetch_add(1, Relaxed).wrapping_add(1);
    if count != 0 {
        update(face::drawn(*places.add((next % count) as usize)));
    }
}
unsafe extern "C-unwind" fn show(scene: *mut Scene, place: *mut u8, ignore: *mut c_void, live: u32) -> bool {
    const NORMAL: usize = 3;
    let thing = face::drawn(place);
    if thing.is_null() || (Object::new(ignore).is_some_and(|object| face::drawn_object(object) == thing)) {
        return false;
    }
    let is_particle = (*place.cast::<Thing>()).body().kind & PARTICLE != 0;
    let known = &*form(thing);
    let is_tinted = || (*bus::xr_rs_sb_frame(bus::game())).tint.as_ref().is_some_and(|lane| lane.bound_forced);
    let binds = (*scene).mask[NORMAL] && (!is_particle || !known.bus_values.is_null() || known.bus_mask & live != 0 || is_tinted());
    if binds {
        set_object(scene, thing);
    }
    crate::drawn::show(thing, scene);
    if binds {
        set_object(scene, null_mut());
    }
    true
}
/// Things of the game that have one of these tags, are in the level by themselves and show something
unsafe extern "C-unwind" fn holders(bits: u32, count: &mut u32) -> *const Holder {
    static ALL: super::Stays<Vec<Holder>> = super::Stays::new(Vec::new());
    unsafe extern "C" fn take(to: *mut c_void, thing: crate::shader_bus_state::Object) {
        (*to.cast::<Vec<Drawn>>()).push(thing as usize as Drawn);
    }
    let mut with: Vec<Drawn> = vec![];
    xr_rs_sb_mask_holders(bus::game(), (&raw mut with).cast(), take);
    let all = &mut *ALL.at();
    all.clear();
    for thing in with {
        let known = form(thing);
        let Some(object) = ((*known).bus_mask & bits != 0).then(|| face::object(thing)).flatten() else { continue };
        let at = place(thing);
        let is_there = !at.is_null() && (*at.cast::<Thing>()).is_listed();
        if is_there && object.parent().is_none() && !(*known).visual.is_null() {
            all.push(Holder { object: thing, spatial: at, visual: (*known).visual.cast(), place: &raw const (*known).place, tag: (*known).bus_mask });
        }
    }
    *count = all.len() as u32;
    all.as_ptr()
}
unsafe extern "C-unwind" fn crow(thing: *mut c_void) {
    if let Some(object) = face::object(thing) {
        be_crow(object);
    }
}

fn finder() -> &'static Finder {
    static ALL: OnceLock<Shared<Finder>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let d = data();
        // SAFETY: only addresses
        unsafe {
            Shared(Finder {
                spatial_at: crate::spatial::BODY as u32,
                sector_number_at: 0,
                numbers: &raw const (*d).numbers,
                frame: &raw const (*d).frame,
                width: &raw const (*d).size[0],
                height: &raw const (*d).size[1],
                layer_root,
                spatials: in_view,
                update_sector,
                on_layer,
                always,
                track,
                show,
                holders,
                crow,
            })
        }
    });
    &all.0
}

/// Whose parts are added from now on, or nobody's
pub(in crate::graphics) unsafe fn set_object(scene: *mut Scene, thing: Drawn) {
    if thing.is_null() {
        xr_rs_scene_object(scene, thing, 0, false);
    } else {
        xr_rs_scene_object(scene, thing, (*form(thing)).bus_mask, face::object(thing).is_none());
    }
}

/// `mask`: by `fl_*`
fn new(options: u32, kinds: u32, mask: [bool; 7]) -> Box<Scene> {
    let mut all = [false; 8];
    all[..7].copy_from_slice(&mask);
    Box::new(Scene {
        object: null_mut(),
        is_icon: false,
        keep_place: false,
        fov: 0.0,
        mask: all,
        tag: 0,
        options,
        kinds,
        mask_on: false,
        mask_only: false,
        found_beside: false,
        for_shadow_map: false,
        // Without a drawer it is drawn as the renderer does.
        own: xr_rs_scene_new(finder(), core::ptr::null()),
    })
}
/// The shadow map of a lamp
pub(super) fn of_lamp() -> Box<Scene> {
    new(0, RENDERABLE | SHADOW, [true, false, false, false, true, false, false])
}

/// Those that are there for the whole game
pub(in crate::graphics) struct Scenes {
    /// What the camera sees
    pub picture: *mut Scene,
    /// What the maps of the sun show, and that of the rain
    pub sun: [*mut Scene; 3],
    pub rain: *mut Scene,
    /// The icons of the inventory
    pub icons: *mut Scene,
}
pub(in crate::graphics) fn all() -> &'static Scenes {
    static ALL: OnceLock<Shared<Scenes>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let keep = |scene| Box::into_raw(scene);
        Shared(Scenes {
            picture: keep(new(PICTURE, RENDERABLE | PARTICLE | LIGHT, [true, true, true, true, false, false, false])),
            sun: core::array::from_fn(|_| keep(of_lamp())),
            rain: keep(new(0, RENDERABLE, [true, false, false, false, true, false, false])),
            icons: keep(new(0, 0, [true, true, false, true, false, false, false])),
        })
    });
    &all.0
}
/// What the player has in the hands adds what it shows.
pub(in crate::graphics) unsafe fn find_hands() {
    if xr_rs_overlay_is_there() {
        let scene = all().picture;
        xr_rs_overlay_draw_hands(scene.cast());
        set_object(scene, null_mut());
    }
}

for_cpp! {
    "?set_Object@IDSGraphManager@@QEAAXPEAVIRenderable@@@Z" fn object(scene: *mut Scene, thing: Drawn) { set_object(scene, thing); }
    "?add_Dynamic@IDSGraphManager@@QEAAXPEAVIRenderVisual@@PEBU?$_matrix@M@@@Z" fn add(scene: *mut Scene, model: *mut c_void, place: *const Matrix) {
        xr_rs_scene_add(scene, model.cast(), place);
    }
}
const _: () = assert!(offset_of!(Scene, own) == 40);
